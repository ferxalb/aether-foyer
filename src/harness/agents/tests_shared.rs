//! Shared evidence, and usage counted once, for trees of agents with a scripted provider. Scripts
//! prove Foyer's own behavior, not a model's.

use serde_json::json;

use super::TreeLimits;
use super::tests_support::*;
use crate::harness::provider::Cancel;
use crate::harness::scripted::{answer, tools};
use crate::harness::testkit::{Answer, ScriptedUser};
use crate::harness::turn_loop::Limits;
use crate::work::turn_event::Outcome;

fn run(name: &str, brain: std::sync::Arc<Brain>) -> Tree {
    run_tree(
        name,
        brain,
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    )
}

fn completed(t: &Tree) {
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Completed);
}

#[test]
fn evidence_names_its_author_verifies_quotes_and_goes_stale_when_the_code_changes() {
    let post = |id: &'static str, quote: &str| {
        call(
            id,
            "agent_evidence",
            json!({"action": "post", "path": "lib/math.sh", "start": 2, "end": 2,
                "claim": "add() subtracts", "quote": quote}),
        )
    };
    let list = |id| call(id, "agent_evidence", json!({"action": "list"}));
    let brain = Brain::new(move |r| {
        if is_child(r) {
            return match round(r) {
                0 => tools(
                    "",
                    &[post("p1", "$1 - $2"), post("p2", "nowhere in the file")],
                ),
                _ => answer("posted"),
            };
        }
        match round(r) {
            0 => tools(
                "",
                &[spawn("s1", "inspect"), await_a("w1", "a1"), list("l1")],
            ),
            1 => tools(
                "",
                &[
                    call(
                        "e1",
                        "edit_file",
                        json!({"path": "lib/math.sh", "old_text": "$1 - $2", "new_text": "$1 + $2"}),
                    ),
                    list("l2"),
                ],
            ),
            _ => answer("done"),
        }
    });
    let t = run_tree_as(
        "coord-evidence",
        brain,
        TreeLimits::default(),
        Limits::default(),
        ScriptedUser::new(vec![Answer::Allow]),
        &Cancel::default(),
    );
    completed(&t);
    let before = read_by_root(&t, 3);
    assert!(
        before.contains("e1 · by a1 · lib/math.sh:2-2 · quote verified · current"),
        "{before}"
    );
    assert!(
        !before.contains("e2"),
        "a quote that is not in the lines posts nothing: {before}"
    );
    assert!(before.contains("claim: \"add() subtracts\""));
    let after = read_by_root(&t, 5);
    assert!(after.contains("STALE: the cited lines changed"), "{after}");
}

#[test]
fn usage_is_counted_once_per_agent_however_deep_the_tree() {
    let brain = Brain::new(|r| match (is_child(r), task(r).as_str(), round(r)) {
        (false, _, 0) => tools_using(&[spawn("s1", "mid")], 50),
        (false, _, 1) => tools_using(&[await_a("w1", "a1")], 50),
        (false, _, 2) => tools_using(&[spawn("s2", "side"), await_a("w2", "a3")], 50),
        (false, _, _) => answer_using("done", 50),
        (true, "mid", 0) => tools_using(&[spawn("m1", "leaf")], 50),
        (true, "mid", 1) => tools_using(&[await_a("m2", "a2")], 50),
        (true, "mid", _) => answer_using("mid", 50),
        (true, other, _) => answer_using(other, 50),
    });
    let t = run("coord-usage", brain.clone());
    completed(&t);
    let sent = brain.requests().len() as u32;
    let turn = t.turn();
    let agents_requests: u32 = turn
        .agents
        .iter()
        .filter_map(|a| a.end.as_ref())
        .map(|e| e.requests)
        .sum();
    let agents_calls: u32 = turn
        .agents
        .iter()
        .filter_map(|a| a.end.as_ref())
        .map(|e| e.calls)
        .sum();
    let agents_tokens: u64 = turn
        .agents
        .iter()
        .filter_map(|a| a.end.as_ref())
        .map(|e| e.output_tokens)
        .sum();
    assert_eq!(t.totals.requests, sent, "every request counted, none twice");
    assert_eq!(
        t.totals.requests,
        turn.requests.len() as u32 + agents_requests
    );
    assert_eq!(t.totals.calls, turn.calls.len() as u32 + agents_calls);
    assert_eq!(
        t.totals.output,
        Some(50 * u64::from(sent)),
        "what providers reported"
    );
    assert_eq!(t.totals.charged_output, 50 * u64::from(sent));
    assert_eq!(
        t.totals.charged_output,
        50 * turn.requests.len() as u64 + agents_tokens
    );
    assert_eq!(t.totals.input, None, "unreported stays unreported");
}

#[test]
fn a_turn_without_agents_has_no_coordination_tools_and_refuses_them() {
    use crate::harness::agents::visible;
    use crate::harness::tools::{self, coord};
    assert_eq!(
        visible(None).iter().map(|s| s.name).collect::<Vec<_>>(),
        tools::specs().iter().map(|s| s.name).collect::<Vec<_>>()
    );
    for name in coord::NAMES {
        assert!(!visible(None).iter().any(|s| s.name == name));
    }
    let call = tools::parse("agent_inbox", &json!({})).unwrap();
    let why = crate::harness::agents::permits(None, "agent_inbox", &call).unwrap_err();
    assert!(why.contains("not enabled"), "{why}");
}
