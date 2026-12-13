//! The steps before a turn is stopped for size: the provider's reported size, then elision.

use serde_json::{Value, json};

use super::super::super::context::{Projector, estimate};
use super::{ELIDE_BLOCK, KEEP};
use crate::work::turn::{CallState, Request, ToolCall, Turn};
use crate::work::turn_event::{Authority, Outcome, Usage};

const RESULT: usize = 3_000;

/// A turn of `requests` answered requests, each reading a file of `RESULT` bytes. The last
/// one recorded `estimate` and, if given, the prompt the provider reported for it.
fn turn(requests: u32, reported: Option<(u64, u64)>) -> Turn {
    let mut t = Turn::new("release".into(), "openai".into(), "gpt-6-luna".into());
    for r in 1..=requests {
        let id = format!("c{r}");
        let content = json!([
            {"type": "openai_reasoning", "item": {"encrypted_content": format!("r{r}")}},
            {"type": "tool_use", "id": id, "name": "read_file", "input": {"path": "a"}},
        ]);
        let (estimate, usage) = match reported {
            Some((estimate, input)) if r == requests => (
                estimate,
                Usage {
                    input: Some(input),
                    ..Usage::default()
                },
            ),
            _ => (0, Usage::default()),
        };
        t.requests.push(Request {
            request: r,
            started_ms: 0,
            ended_ms: Some(1),
            estimate,
            items: Vec::new(),
            stop: Some("tool_use".into()),
            usage,
            message: Some(json!({"role": "assistant", "content": content})),
            failure: None,
        });
        t.calls.push(ToolCall {
            call: r,
            request: r,
            provider_id: id,
            name: "read_file".into(),
            input: json!({"path": "a"}),
            state: CallState::Done {
                authority: Authority::Policy,
                ok: true,
            },
            command: None,
            preview: None,
            result: Some(format!("{r:04}{}", "x".repeat(RESULT))),
            proposed_ms: 0,
            ended_ms: Some(1),
            surface: None,
        });
    }
    t
}

fn earlier() -> Turn {
    let mut t = turn(1, None);
    t.outcome = Some((Outcome::Completed, String::new()));
    t
}

fn text(messages: &[Value]) -> String {
    serde_json::to_string(messages).unwrap()
}

/// About 20 requests of 3 KB results: ~20k by the estimate, so a 12k budget is exceeded.
const BUDGET: u64 = 12_000;

#[test]
fn the_reported_size_lets_a_turn_go_on_that_the_estimate_alone_would_stop() {
    let old = earlier();
    // The provider counted half of what Foyer estimated.
    let current = turn(20, Some((20_000, 10_000)));
    let (messages, size) = Projector::new(&[&old]).messages(&current, 500, BUDGET).unwrap();
    assert!(size > BUDGET, "sent although the estimate ({size}) is over the budget");
    let sent = text(&messages);
    assert!(sent.contains("1 earlier turn(s) of this session are not included"));
    assert!(!sent.contains("left out to keep the turn"), "nothing was elided");
    assert_eq!(sent.matches("\"tool_use\"").count(), 20, "every call is still there");
}

#[test]
fn without_a_report_the_oldest_results_are_elided_in_blocks_and_the_last_kept() {
    let current = turn(20, None);
    let mut projector = Projector::new(&[]);
    let (messages, size) = projector.messages(&current, 500, BUDGET).unwrap();
    assert!(size <= BUDGET);
    let sent = text(&messages);
    let elided = sent.matches("left out to keep the turn").count();
    assert_eq!(elided % ELIDE_BLOCK as usize, 0, "whole blocks: {elided}");
    for r in 20 - KEEP as u32 + 1..=20 {
        assert!(sent.contains(&format!("{r:04}xxx")), "request {r} kept whole");
    }
    assert!(!sent.contains("0001xxx"), "the oldest result is elided");
    // The same turn projects to the same bytes: the prefix is stable between requests.
    let (again, _) = Projector::new(&[]).messages(&current, 500, BUDGET).unwrap();
    assert_eq!(messages, again);
    assert_eq!(size, 500 + estimate(text(&messages).len()));
}

#[test]
fn a_turn_that_fits_no_way_still_stops() {
    let current = turn(3, None);
    let err = Projector::new(&[]).messages(&current, 500, 2_000).unwrap_err();
    assert!(err.contains("more than the budget"), "{err}");
}
