//! Cut 005.3.4: how long the context projection takes as a history grows, what it holds
//! (wire bytes, opaque replay payload) and, for live runs, how the estimate compares with
//! what the provider reported. The projection is Foyer's own code, so its latency and size
//! are measured exactly; the estimate's error needs a provider's count, so it is only
//! reported from `--live` runs and for the opaque part as an upper bound on overcounting.

use std::time::Instant;

use serde_json::{Value, json};

use super::perf::ms;
use crate::harness::accounting::{Family, compare, footprint};
use crate::harness::context;
use crate::work::turn::{Request, Turn};
use crate::work::turn_event::{Outcome, Usage};

const BUDGET: u64 = 128_000;
const FIXED: u64 = 6_000;

/// A finished turn: `requests` model responses, each with a text block, a call and its result,
/// and (when `opaque`) a thinking block with a signature and a redacted block like the
/// providers send back.
fn history_turn(i: usize, requests: u32, opaque: bool) -> Turn {
    let mut turn = Turn::new(
        format!("task {i}: {}", "explain the module. ".repeat(8)),
        "anthropic".into(),
        "m".into(),
    );
    for r in 1..=requests {
        let mut content = vec![json!({"type": "text", "text": "Reading the file. ".repeat(12)})];
        if opaque {
            content.insert(0, json!({"type": "thinking", "thinking": "plan ".repeat(40), "signature": "S".repeat(1_200)}));
            content.insert(
                1,
                json!({"type": "redacted_thinking", "data": "R".repeat(2_000)}),
            );
        }
        content.push(json!({"type": "tool_use", "id": format!("t{i}-{r}"), "name": "read_file", "input": {"path": "src/lib.rs"}}));
        turn.requests.push(Request {
            request: r,
            started_ms: 0,
            ended_ms: Some(1),
            estimate: 0,
            items: Vec::new(),
            stop: Some("tool_use".into()),
            usage: Usage::default(),
            message: Some(json!({"role": "assistant", "content": content})),
            failure: None,
        });
    }
    turn.outcome = Some((Outcome::Completed, String::new()));
    turn
}

fn history(turns: usize, opaque: bool) -> Vec<Turn> {
    (0..turns).map(|i| history_turn(i, 3, opaque)).collect()
}

fn project(turns: &[Turn], budget: u64) -> (f64, Value) {
    let (current, earlier) = turns.split_last().expect("a history");
    let earlier: Vec<&Turn> = earlier.iter().collect();
    let start = Instant::now();
    let projected = context::messages(&earlier, current, FIXED, budget);
    let elapsed = ms(start);
    match projected {
        Ok((messages, estimate)) => {
            let f = footprint(&messages);
            let overcount = context::estimate(f.opaque_bytes);
            (
                elapsed,
                json!({"estimate_tokens": estimate, "wire_bytes": f.wire_bytes,
                "opaque_bytes": f.opaque_bytes, "blocks": f.blocks,
                "opaque_overcount_upper_bound_tokens": overcount}),
            )
        }
        Err(reason) => (elapsed, json!({"error": reason})),
    }
}

/// Projection of 10 to 800 earlier turns, with and without opaque blocks, under the default
/// budget (older turns are left out) and a budget nothing exceeds.
pub(super) fn growth() -> Value {
    let mut rows = Vec::new();
    for turns in [10, 50, 200, 800] {
        for opaque in [false, true] {
            let all = history(turns, opaque);
            for (name, budget) in [("budgeted", BUDGET), ("unbounded", u64::MAX / 2)] {
                project(&all, budget); // warmup
                let samples: Vec<f64> = (0..5).map(|_| project(&all, budget).0).collect();
                let detail = project(&all, budget).1;
                rows.push(json!({"turns": turns, "opaque": opaque, "budget": name,
                    "projection": super::perf::distribution(samples), "detail": detail}));
            }
        }
    }
    json!(rows)
}

/// One timing for the per-sample summary: 200 turns with opaque blocks, budgeted.
pub(super) fn headline() -> Value {
    let all = history(200, true);
    project(&all, BUDGET);
    let (projection_ms, detail) = project(&all, BUDGET);
    json!({"projection_ms": projection_ms, "turns": 200, "detail": detail})
}

/// Each request's estimate beside the provider's reported prompt (live runs only).
pub(super) fn requests(turn: &Turn) -> Value {
    let family = Family::of(&turn.provider);
    let rows: Vec<Value> = turn
        .requests
        .iter()
        .map(|r| {
            let accuracy = family.and_then(|f| compare(f, r.estimate, &r.usage));
            json!({"request": r.request, "estimated": r.estimate,
            "reported": accuracy.map(|a| a.reported),
            "delta": accuracy.map(|a| a.delta()),
            "ratio": accuracy.and_then(|a| a.ratio()),
            "reported_is_lower_bound": accuracy.map(|a| a.reported_is_lower_bound)})
        })
        .collect();
    json!(rows)
}
