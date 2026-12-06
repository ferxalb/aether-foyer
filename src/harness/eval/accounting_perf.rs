//! Cut 005.3.4: how long the context projection takes as a history grows and how big it is.
//!
//! Three sizes are reported apart and never added: `projection_bytes` (the messages Foyer
//! selected), `provider_request_bytes` (the body each adapter really builds from them, with
//! system prompt and tools, after it drops blocks of other providers) and the process's
//! `peak_rss` (whole run so far, from the operating system; absent where a process cannot
//! read it). The estimate's error needs a provider's count, so it comes only from the opt-in
//! `--live` run (`estimate_vs_reported`); offline, only the opaque estimate contribution (how
//! much of the estimate is opaque payload counted as text) is reported.

use std::time::Instant;

use serde_json::{Value, json};

use super::perf::ms;
use crate::harness::accounting::{Family, compare, footprint};
use crate::harness::anthropic::{AnthropicConfig, ApiKey};
use crate::harness::context;
use crate::harness::openai::OpenAiConfig;
use crate::harness::provider::ModelRequest;
use crate::work::turn::{Request, Turn};
use crate::work::turn_event::{Outcome, Usage};

const BUDGET: u64 = 128_000;
const FIXED: u64 = 6_000;

/// What the stored assistant messages carry besides text and calls.
#[derive(Clone, Copy)]
enum Shape {
    Plain,
    /// `thinking` with a signature and a `redacted_thinking` block.
    Anthropic,
    /// An `openai_reasoning` item with encrypted content.
    OpenAi,
}

impl Shape {
    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Anthropic => "anthropic_thinking",
            Self::OpenAi => "openai_reasoning",
        }
    }
}

/// A finished turn of `requests` responses, each with a text block and a call.
fn history_turn(i: usize, requests: u32, shape: Shape) -> Turn {
    let text = format!("task {i}: {}", "explain the module. ".repeat(8));
    let mut turn = Turn::new(text, "anthropic".into(), "m".into());
    for r in 1..=requests {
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

fn history(turns: usize, shape: Shape) -> Vec<Turn> {
    (0..turns).map(|i| history_turn(i, 3, shape)).collect()
}

/// The body each adapter builds for `messages`, in bytes.
fn provider_request_bytes(messages: Vec<Value>) -> Value {
    let request = ModelRequest {
        model: "m".into(),
        effort: None,
        system: "s".repeat(2_000),
        tools: crate::harness::tools::specs(),
        messages,
        max_tokens: 16_000,
    };
    let len = |v: Value| v.to_string().len();
    let key = || ApiKey::new("k").expect("key");
    let anthropic =
        crate::harness::anthropic::request::body(&request, &AnthropicConfig::new(key()));
    let chat = crate::harness::openai::request::body(&request, &OpenAiConfig::openai(key()));
    let responses =
        crate::harness::openai::responses::request::body(&request, &OpenAiConfig::openai(key()));
    json!({"anthropic": len(anthropic), "openai_chat": len(chat), "openai_responses": len(responses)})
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
            (
                elapsed,
                json!({"estimate_tokens": estimate, "projection_bytes": f.projection_bytes,
                "opaque_bytes": f.opaque_bytes, "blocks": f.blocks,
                "opaque_estimate_contribution_tokens": f.opaque_estimate_contribution(),
                "provider_request_bytes": provider_request_bytes(messages)}),
            )
        }
        Err(reason) => (elapsed, json!({"error": reason})),
    }
}

/// Projection of 10 to 800 earlier turns for each shape, under the default budget (older
/// turns are left out) and a budget nothing exceeds. Ends with the process's peak RSS.
pub(super) fn growth() -> Value {
    let mut rows = Vec::new();
    for turns in [10, 50, 200, 800] {
        for shape in [Shape::Plain, Shape::Anthropic, Shape::OpenAi] {
            let all = history(turns, shape);
            for (name, budget) in [("budgeted", BUDGET), ("unbounded", u64::MAX / 2)] {
                project(&all, budget); // warmup
                let samples: Vec<f64> = (0..5).map(|_| project(&all, budget).0).collect();
                let detail = project(&all, budget).1;
                rows.push(
                    json!({"turns": turns, "shape": shape.name(), "budget": name,
                    "projection": super::perf::distribution(samples), "detail": detail}),
                );
            }
        }
    }
    json!({"rows": rows, "peak_rss": super::rss::report()})
}

/// One timing for the per-sample summary: 200 turns with Anthropic thinking, budgeted.
pub(super) fn headline() -> Value {
    let all = history(200, Shape::Anthropic);
    project(&all, BUDGET);
    let (projection_ms, detail) = project(&all, BUDGET);
    json!({"projection_ms": projection_ms, "turns": 200, "detail": detail})
}

/// Each request's estimate beside the provider's reported prompt (opt-in live runs only).
pub(super) fn requests(turn: &Turn) -> Value {
    let family = Family::of(&turn.provider);
    let rows: Vec<Value> = turn
        .requests
        .iter()
        .map(|r| {
            let accuracy = family.and_then(|f| compare(f, r.estimate, &r.usage));
            json!({"request": r.request, "estimated": r.estimate,
            "reported": accuracy.map(|a| a.reported),
            "total_input": r.usage.total_input,
            "ordinary_input": r.usage.input,
            "cache_read": r.usage.cache_read,
            "cache_write": r.usage.cache_write,
            "cache_write_30m": r.usage.cache_write_30m,
            "cache_write_12h": r.usage.cache_write_12h,
            "delta": accuracy.map(|a| a.delta()),
            "ratio": accuracy.and_then(|a| a.ratio()),
            "reported_is_lower_bound": accuracy.map(|a| a.reported_is_lower_bound)})
        })
        .collect();
    json!(rows)
}
