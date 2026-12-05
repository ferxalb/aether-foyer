//! Context projection at growing history sizes (cut 005.3.4), from the harness's own
//! `context_window.rs` and `footprint.rs`, so it runs on macOS, Windows and Linux.
//!
//! For 10 to 800 earlier turns of three message shapes (plain, Anthropic thinking with
//! signatures and redacted blocks, OpenAI encrypted reasoning) it times the window selection
//! the way `context::messages` drives it (the request's window and then the window of every
//! kept request, which decides which thinking blocks are replayed) and reports the projection
//! bytes and the opaque payload's estimate contribution. Provider request bytes need the
//! provider adapters and are reported by the evaluator (`--agent-eval --perf-samples`), not
//! here. Peak RSS is the benchmark process's own, where the system exposes it to the process
//! (`rss.rs`); `scripts/perf/accounting.sh` adds macOS's.

use std::time::Instant;

use serde_json::{Value, json};

use crate::context_window::{Sizes, Window};
use crate::footprint::footprint;
use crate::report::nearest_rank;

const FIXED: u64 = 6_000;
const BUDGET: u64 = 128_000;
const REQUESTS: u32 = 3;

#[derive(Clone, Copy)]
enum Shape {
    Plain,
    Anthropic,
    OpenAi,
}

impl Shape {
    const ALL: [Self; 3] = [Self::Plain, Self::Anthropic, Self::OpenAi];

    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Anthropic => "anthropic_thinking",
            Self::OpenAi => "openai_reasoning",
        }
    }
}

/// The estimate the harness uses for a message: bytes of its JSON plus one, over three.
fn tokens(value: &Value) -> u64 {
    (serde_json::to_string(value).map_or(0, |s| s.len() + 1)).div_ceil(3) as u64
}

/// One turn: the user message, then `REQUESTS` assistant messages each followed by a result.
fn turn(i: usize, shape: Shape) -> (Vec<Value>, Sizes) {
    let mut messages = vec![json!({"role": "user", "content": [
        {"type": "text", "text": format!("task {i}: {}", "explain the module. ".repeat(8))}]})];
    let mut sizes = Sizes {
        opening: tokens(&messages[0]),
        requests: Vec::new(),
    };
    for r in 1..=REQUESTS {
        let mut content = vec![json!({"type": "text", "text": "Reading the file. ".repeat(12)})];
        match shape {
            Shape::Plain => {}
            Shape::Anthropic => {
                content.insert(0, json!({"type": "thinking", "thinking": "plan ".repeat(40), "signature": "S".repeat(1_200)}));
                content.insert(
                    1,
                    json!({"type": "redacted_thinking", "data": "R".repeat(2_000)}),
                );
            }
            Shape::OpenAi => content.insert(
                0,
                json!({"type": "openai_reasoning",
                "item": {"id": "rs_1", "summary": [], "encrypted_content": "E".repeat(3_000)}}),
            ),
        }
        content.push(json!({"type": "tool_use", "id": format!("t{i}-{r}"), "name": "read_file", "input": {"path": "src/lib.rs"}}));
        let assistant = json!({"role": "assistant", "content": content});
        let result = json!({"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": format!("t{i}-{r}"), "content": "x".repeat(400), "is_error": false}]});
        sizes
            .requests
            .push((r, tokens(&assistant) + tokens(&result)));
        messages.extend([assistant, result]);
    }
    (messages, sizes)
}

/// The window work of one projection: where it starts, then which requests keep thinking.
fn select(window: &Window, n: usize) -> (usize, usize) {
    let skip = window.skip(n - 1, None).expect("every turn fits alone");
    let mut kept_thinking = 0;
    for k in skip..n {
        for request in 1..=REQUESTS {
            kept_thinking += usize::from(window.skip(k, Some(request)) == Some(skip));
        }
    }
    (skip, kept_thinking)
}

fn row(turns: usize, shape: Shape, budget: u64, name: &str, samples: usize) -> Value {
    let built: Vec<(Vec<Value>, Sizes)> = (0..turns).map(|i| turn(i, shape)).collect();
    let sizes: Vec<Sizes> = built.iter().map(|(_, s)| s.clone()).collect();
    let window = Window::new(&sizes, FIXED, budget);
    select(&window, turns);
    let times: Vec<f64> = (0..samples)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(select(&window, turns));
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    let (skip, kept_thinking) = select(&window, turns);
    let kept: Vec<Value> = built[skip..]
        .iter()
        .flat_map(|(m, _)| m.iter().cloned())
        .collect();
    let f = footprint(&kept);
    json!({"turns": turns, "shape": shape.name(), "budget": name, "turns_left_out": skip,
        "requests_replaying_thinking": kept_thinking,
        "selection_p50_ms": nearest_rank(&times, 50), "selection_p95_ms": nearest_rank(&times, 95),
        "projection_bytes": f.projection_bytes, "opaque_bytes": f.opaque_bytes,
        "opaque_estimate_contribution_tokens": f.opaque_estimate_contribution(),
        "estimate_tokens": FIXED + kept.iter().map(tokens).sum::<u64>()})
}

pub fn run_all(samples: usize, revision: &str) -> Value {
    let mut rows = Vec::new();
    for turns in [10, 50, 200, 800] {
        for shape in Shape::ALL {
            for (name, budget) in [("budgeted", BUDGET), ("unbounded", u64::MAX / 2)] {
                rows.push(row(turns, shape, budget, name, samples));
            }
        }
    }
    json!({"revision": revision, "samples": samples, "rows": rows,
        "note": "projection_bytes are the selected messages only, not provider request bytes",
        "peak_rss": crate::rss::report()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_nothing_exceeds_leaves_nothing_out_and_a_tight_one_leaves_old_turns_out() {
        let all = row(50, Shape::Anthropic, u64::MAX / 2, "unbounded", 1);
        assert_eq!(all["turns_left_out"], 0);
        let tight = row(200, Shape::Anthropic, BUDGET, "budgeted", 1);
        assert!(tight["turns_left_out"].as_u64().unwrap() > 0, "{tight}");
        assert!(tight["opaque_bytes"].as_u64().unwrap() > 0);
        assert_eq!(row(10, Shape::Plain, BUDGET, "b", 1)["opaque_bytes"], 0);
    }
}
