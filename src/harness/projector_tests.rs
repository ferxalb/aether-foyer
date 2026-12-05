//! The incremental projection against the one-shot one: same messages, same estimate, and the
//! earlier turns are rendered once per window position.

use serde_json::{Value, json};

use super::context::{self, Projector, estimate};
use crate::work::turn::{Request, Turn};
use crate::work::turn_event::{Outcome, Usage};

fn finished(i: usize, requests: u32) -> Turn {
    let mut turn = Turn::new(
        format!("task {i} {}", "x".repeat(60)),
        "anthropic".into(),
        "m".into(),
    );
    for r in 1..=requests {
        let content = json!([
            {"type": "thinking", "thinking": "plan", "signature": format!("sig-{i}-{r}")},
            {"type": "text", "text": "Reading. ".repeat(10)},
            {"type": "tool_use", "id": format!("t{i}-{r}"), "name": "read_file", "input": {}},
        ]);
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
    // Every other turn ended abnormally, so a notice opens the turn after it.
    let outcome = if i % 2 == 0 {
        Outcome::Completed
    } else {
        Outcome::Cancelled
    };
    turn.outcome = Some((outcome, String::new()));
    turn
}

fn history(n: usize) -> Vec<Turn> {
    (0..n).map(|i| finished(i, 2 + (i % 3) as u32)).collect()
}

fn len(messages: &[Value]) -> usize {
    serde_json::to_string(messages).unwrap().len()
}

#[test]
fn requests_of_one_turn_reuse_the_earlier_projection_and_match_the_one_shot_result() {
    let turns = history(30);
    let earlier: Vec<&Turn> = turns.iter().collect();
    // Everything fits: the window does not move, so the whole prefix must stay identical.
    let (fixed, budget) = (500, 100_000);
    let mut projector = Projector::new(&earlier);
    let mut current = Turn::new("now".into(), "anthropic".into(), "m".into());
    let mut previous: Option<Vec<Value>> = None;
    for r in 1..=6 {
        let (messages, size) = projector.messages(&current, fixed, budget).unwrap();
        let once = context::messages(&earlier, &current, fixed, budget).unwrap();
        assert_eq!((&messages, size), (&once.0, once.1), "request {r}");
        assert_eq!(
            size,
            fixed + estimate(len(&messages)),
            "estimate of request {r}"
        );
        if let Some(p) = &previous {
            // Everything but the new tail is what the last request sent, byte for byte.
            let shared = p.len() - 1;
            assert_eq!(
                messages[..shared],
                p[..shared],
                "request {r} keeps the prefix"
            );
        }
        previous = Some(messages);
        let done = finished(99, 1).requests.remove(0);
        current.requests.push(Request { request: r, ..done });
    }
    assert_eq!(
        projector.renders, 1,
        "rendered once, reused by the other requests"
    );
}

#[test]
fn the_earlier_turns_are_rendered_again_only_when_the_window_moves() {
    let turns = history(40);
    let earlier: Vec<&Turn> = turns.iter().collect();
    let mut projector = Projector::new(&earlier);
    let mut current = Turn::new("now".into(), "anthropic".into(), "m".into());
    let mut skips = Vec::new();
    for r in 1..=40 {
        let (messages, _) = projector.messages(&current, 0, 4_000).unwrap();
        skips.push(
            messages[0]["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("[Foyer: "),
        );
        let done = finished(99, 1).requests.remove(0);
        current.requests.push(Request { request: r, ..done });
    }
    let moves = skips.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(projector.renders >= 1 + moves, "a move renders again");
    assert!(
        projector.renders < 40,
        "not on every request: {}",
        projector.renders
    );
}

#[test]
fn a_new_budget_or_estimate_never_serves_a_stale_projection() {
    let turns = history(12);
    let earlier: Vec<&Turn> = turns.iter().collect();
    let current = Turn::new("now".into(), "anthropic".into(), "m".into());
    let mut projector = Projector::new(&earlier);
    for (fixed, budget) in [(0, 100_000), (0, 1_500), (200, 1_500), (0, 100_000)] {
        let got = projector.messages(&current, fixed, budget);
        assert_eq!(got, context::messages(&earlier, &current, fixed, budget));
    }
    assert!(
        projector.messages(&current, 0, 10).is_err(),
        "too small for the turn alone"
    );
    assert!(
        projector.messages(&current, 0, 100_000).is_ok(),
        "an error leaves it usable"
    );
}
