//! Coordination tool input: strict, bounded, and different for the turn's own agent.

use super::coord::*;
use serde_json::{Value, json};

fn op(tool: &str, input: Value) -> Result<Op, String> {
    parse(tool, &input).expect("a coordination tool")
}

#[test]
fn only_coordination_tools_parse_here_and_input_is_strict() {
    assert!(parse("read_file", &json!({})).is_none());
    assert!(op("agent_message", json!({"to": "a1", "text": "hi", "x": 1})).is_err());
    assert!(op("agent_message", json!({"to": "a1", "text": "  "})).is_err());
    let long = "x".repeat(MAX_MESSAGE_BYTES + 1);
    let err = op("agent_message", json!({"to": "a1", "text": long})).unwrap_err();
    assert!(err.contains("over 2048 bytes"), "{err}");
    assert!(op("agent_tasks", json!({"action": "steal"})).is_err());
    assert!(op("agent_tasks", json!({"action": "list", "task": "t1"})).is_err());
    assert!(op("agent_inbox", json!([])).is_err());
}

#[test]
fn evidence_ranges_and_proposals_are_validated() {
    let post = |start: u64, end: u64| {
        op(
            "agent_evidence",
            json!({"action": "post", "path": "a", "start": start, "end": end, "claim": "c"}),
        )
    };
    assert!(post(3, 5).is_ok());
    assert!(post(5, 3).is_err());
    assert!(post(0, 3).is_err());
    assert!(post(1, 1 + u64::from(MAX_CITED_LINES)).is_err());
    let create = op(
        "agent_propose",
        json!({"kind": "edit", "path": "n.txt", "old_text": "", "new_text": "x"}),
    );
    assert!(matches!(create, Ok(Op::Propose(Submit::Edit { .. }))));
    let cmd = op(
        "agent_propose",
        json!({"kind": "command", "command": "sh test.sh"}),
    );
    assert!(matches!(
        cmd,
        Ok(Op::Propose(Submit::Command {
            timeout_secs: 120,
            ..
        }))
    ));
    let apply = op(
        "agent_proposals",
        json!({"action": "apply", "proposal": "p1"}),
    )
    .unwrap();
    assert!(apply.root_only() && !apply.descendant_only());
}

#[test]
fn root_and_descendants_see_different_proposal_tools() {
    let names = |root| specs(root).iter().map(|s| s.name).collect::<Vec<_>>();
    assert!(!names(true).contains(&"agent_propose"));
    assert!(names(false).contains(&"agent_propose"));
    for n in NAMES {
        assert!(names(true).contains(&n) || names(false).contains(&n), "{n}");
    }
    let child = specs(false);
    let proposals = child.iter().find(|s| s.name == "agent_proposals").unwrap();
    assert!(!proposals.schema.to_string().contains("apply"));
}
