//! A long session through the real projection: 72 turns, the first one eventful (a declined
//! command, a failing test, an edit whose outcome is unknown, a user constraint), under a
//! budget that forces earlier turns out.
//!
//! The reconstructed baseline is the window alone (`Projector::window_only`): oldest turns left
//! out in blocks with a note, nothing kept from them, and no native compaction. The current
//! profile is the projection as shipped: the journal digest follows the omission note, and a
//! native provider compacts when a request's estimate passes the trigger (simulated here: the
//! response of that turn carries a `compaction` block, as the provider records it).
//!
//! Measured per profile: the estimated prompt tokens summed over one request per turn, the
//! largest request, how much of each request is byte for byte the start of the next (the
//! prefix a provider cache can reuse), how many times that prefix broke (the first message
//! changed: the window moved or a compaction took over), and how many of the four facts of the
//! first turn the model still sees in the last request. Tokens are Foyer's estimate (one per
//! three bytes), not a provider's count.

use std::time::Instant;

use serde_json::{Value, json};

use super::Profile;
use super::cycle::common_prefix;
use crate::harness::context::Projector;
use crate::harness::eval::perf::ms;
use crate::work::turn::{CallState, Request, ToolCall, Turn};
use crate::work::turn_event::{Authority, Outcome, Usage};

const MODEL: &str = "claude-opus-5-5";
const FIXED: u64 = 1_500;
const BUDGET: u64 = 8_000;
/// The estimate at which the simulated provider compacts (the real trigger is 100,000 of a
/// 150,000 budget; this keeps the same proportion in a smaller session).
const TRIGGER: u64 = 6_000;
const TURNS: usize = 72;
/// What the first turn's journal records that must stay visible: a declined command, the
/// user's constraint, a failing test and an edit whose outcome is unknown.
pub(super) const FACTS: [&str; 4] = [
    "rm -rf build",
    "never touch vendor/",
    "1 failed",
    "src/b.rs",
];

pub(super) struct Session {
    pub input_tokens: u64,
    pub peak_tokens: u64,
    pub final_bytes: usize,
    pub prefix_reuse_mean: f64,
    pub prefix_breaks: usize,
    pub facts_kept: usize,
    pub compactions: usize,
    pub projection_ms: f64,
}

impl Session {
    pub(super) fn json(&self) -> Value {
        json!({"turns": TURNS, "budget": BUDGET, "input_tokens_estimated": self.input_tokens,
            "peak_request_tokens_estimated": self.peak_tokens,
            "final_request_bytes": self.final_bytes,
            "prefix_reuse_mean": self.prefix_reuse_mean, "prefix_breaks": self.prefix_breaks,
            "facts_visible": self.facts_kept, "facts_recorded": FACTS.len(),
            "compactions": self.compactions, "projection_ms": self.projection_ms})
    }
}

fn call(name: &str, input: Value, state: CallState, result: &str, id: u32) -> ToolCall {
    ToolCall {
        call: id,
        request: 1,
        provider_id: format!("t{id}"),
        name: name.into(),
        input,
        state,
        command: None,
        preview: None,
        result: Some(result.into()),
        proposed_ms: 0,
        ended_ms: None,
        surface: None,
    }
}

/// A finished turn: one signed-thinking response of about 250 tokens.
fn turn(i: usize, text: &str, calls: Vec<ToolCall>) -> Turn {
    let mut t = Turn::new(text.into(), "anthropic".into(), MODEL.into());
    let content = json!([
        {"type": "thinking", "thinking": format!("plan {i}"), "signature": format!("sig-{i}")},
        {"type": "text", "text": format!("answer {i} {}", "y".repeat(700))},
    ]);
    t.requests.push(Request {
        request: 1,
        started_ms: 0,
        ended_ms: Some(1),
        estimate: 0,
        items: Vec::new(),
        stop: Some("end_turn".into()),
        usage: Usage::default(),
        message: Some(json!({"role": "assistant", "content": content})),
        failure: None,
    });
    t.calls = calls;
    t.outcome = Some((Outcome::Completed, String::new()));
    t
}

/// The turn every profile starts with, as the journal recorded it.
pub(super) fn first_turn() -> Turn {
    let failing = CallState::Done {
        authority: Authority::User,
        ok: false,
    };
    let calls = vec![
        call(
            "run_command",
            json!({"command": "rm -rf build"}),
            CallState::Declined,
            "",
            1,
        ),
        call(
            "run_command",
            json!({"command": "cargo test"}),
            failing,
            "running 3 tests\ntest parse::nested ... FAILED\n1 failed",
            2,
        ),
        call(
            "edit_file",
            json!({"path": "src/b.rs"}),
            CallState::Unknown("the app quit".into()),
            "",
            3,
        ),
    ];
    turn(
        0,
        "Fix the parser. You must never touch vendor/. Thanks",
        calls,
    )
}

/// The provider's compaction in this turn's response, exactly as it would be recorded.
fn compact(turn: &mut Turn, i: usize) {
    if let Some(content) = turn.requests[0]
        .message
        .as_mut()
        .and_then(|m| m["content"].as_array_mut())
    {
        content.insert(
            0,
            json!({"type": "compaction", "content": format!("SUMMARY-{i}")}),
        );
    }
}

/// The messages as one string, for byte-for-byte prefix checks.
fn flat(messages: &[Value]) -> String {
    messages.iter().map(|m| format!("{m},")).collect()
}

pub(super) fn run(profile: Profile) -> Result<Session, String> {
    let mut turns = vec![first_turn()];
    let (mut sent, mut estimates) = (Vec::new(), Vec::new());
    let (mut compactions, mut spent) = (0, 0.0);
    for i in 1..TURNS {
        let text = format!("task {i}");
        let now = Turn::new(text.clone(), "anthropic".into(), MODEL.into());
        let earlier: Vec<&Turn> = turns.iter().collect();
        let mut projector = match profile {
            Profile::Reconstructed => Projector::window_only(&earlier),
            Profile::Current => Projector::new(&earlier),
        };
        let start = Instant::now();
        let (messages, estimate) = projector.messages(&now, FIXED, BUDGET)?;
        spent += ms(start);
        sent.push(flat(&messages));
        estimates.push(estimate);
        let mut done = turn(i, &text, Vec::new());
        if profile == Profile::Current && estimate > TRIGGER {
            compact(&mut done, i);
            compactions += 1;
        }
        turns.push(done);
    }
    let reuse: Vec<f64> = sent
        .windows(2)
        .map(|w| common_prefix(&w[0], &w[1]) as f64 / w[0].len().max(1) as f64)
        .collect();
    let last = sent.last().ok_or("no request was built")?;
    Ok(Session {
        input_tokens: estimates.iter().sum(),
        peak_tokens: estimates.iter().copied().max().unwrap_or(0),
        final_bytes: last.len(),
        prefix_reuse_mean: reuse.iter().sum::<f64>() / reuse.len().max(1) as f64,
        prefix_breaks: reuse.iter().filter(|r| **r < 0.5).count(),
        facts_kept: FACTS.iter().filter(|f| last.contains(**f)).count(),
        compactions,
        projection_ms: spent,
    })
}
