//! The journal of agents: stable provenance, replay, compatibility with sessions that never ran
//! agents, and recovery after a stop at any record (nothing restarts, nothing is invented).

use serde_json::Value;

use super::TreeLimits;
use super::tests_support::*;
use crate::harness::provider::Cancel;
use crate::harness::scripted::answer;
use crate::harness::testkit::project;
use crate::harness::turn_loop::Limits;
use crate::work::codec::{Decoded, decode, encode};
use crate::work::event::Interruption;
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn_event::Outcome;

fn run_nested(name: &str) -> Tree {
    let brain = Brain::new(|r| match (is_child(r), task(r).as_str(), round(r)) {
        // The leaf is a2 because the turn waits for a1 before it starts a3.
        (false, _, 0) => tools_using(&[spawn("s1", "mid")], 50),
        (false, _, 1) => tools_using(&[await_a("w1", "a1")], 50),
        (false, _, 2) => tools_using(&[spawn("s2", "side"), await_a("w2", "a3")], 50),
        (false, _, _) => answer_using("done", 50),
        (true, "mid", 0) => tools_using(&[spawn("m1", "leaf")], 50),
        (true, "mid", 1) => tools_using(&[await_a("m2", "a2")], 50),
        (true, "mid", _) => answer_using("mid", 50),
        (true, other, _) => answer_using(other, 50),
    });
    run_tree(
        name,
        brain,
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    )
}

fn restore(lines: &[String], t: &Tree) -> WorkSession {
    let mut s = WorkSession::new(SessionId(1), project(&t.repo.root), 0);
    for line in lines {
        let Decoded::Event { at, event } = decode(line) else {
            panic!("not an event: {line}")
        };
        s.replay(at, event).unwrap();
    }
    s
}

#[test]
fn every_line_is_a_known_version_1_record_that_reads_back_unchanged() {
    let t = run_nested("recover-codec");
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Completed);
    let lines = t.lines();
    let header: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(header["v"], 1, "no new contract version");
    let mut agent_lines = 0;
    for line in &lines[1..] {
        let Decoded::Event { at, event } = decode(line) else {
            panic!("unreadable: {line}")
        };
        let again = encode(&event, at);
        assert_eq!(again, serde_json::from_str::<Value>(line).unwrap());
        agent_lines += usize::from(event.kind().starts_with("agent."));
    }
    assert_eq!(
        agent_lines, 6,
        "three agents, each recorded as started and as ended"
    );
}

#[test]
fn provenance_survives_replay_and_names_who_started_what() {
    let t = run_nested("recover-provenance");
    let replayed = restore(&t.lines()[1..], &t);
    let turn = replayed.steps().iter().find_map(|s| s.turn()).unwrap();
    assert_eq!(turn.agents, t.turn().agents);
    let parents: Vec<(u32, u32, u32)> = turn
        .agents
        .iter()
        .map(|a| (a.agent, a.parent, a.depth))
        .collect();
    assert_eq!(parents, [(1, 0, 1), (2, 1, 2), (3, 0, 1)]);
    let tasks: Vec<&str> = turn.agents.iter().map(|a| a.task.as_str()).collect();
    assert_eq!(tasks, ["mid", "leaf", "side"]);
}

#[test]
fn a_session_that_never_ran_agents_records_none() {
    let brain = Brain::new(|_| answer("hello"));
    let t = run_tree(
        "recover-plain",
        brain,
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    );
    assert!(t.turn().agents.is_empty());
    assert!(!t.lines().iter().any(|l| l.contains("\"type\":\"agent.")));
}

#[test]
fn a_stop_after_any_record_recovers_every_agent_as_interrupted_and_restarts_nothing() {
    let t = run_nested("recover-cut");
    let lines = t.lines();
    for cut in 2..=lines.len() {
        let mut s = restore(&lines[1..cut], &t);
        let before = s
            .steps()
            .iter()
            .find_map(|st| st.turn())
            .map(|tn| (tn.requests.len(), tn.calls.len(), tn.agents.len()));
        let open: Vec<u32> = s
            .steps()
            .iter()
            .find_map(|st| st.turn())
            .map(|tn| {
                tn.agents
                    .iter()
                    .filter(|a| a.running())
                    .map(|a| a.agent)
                    .collect()
            })
            .unwrap_or_default();
        s.interrupt_running(0, Interruption::Unobserved);
        let turn = s.steps().iter().find_map(|st| st.turn()).unwrap();
        assert!(!turn.is_open(), "cut {cut}");
        assert!(turn.agents.iter().all(|a| !a.running()), "cut {cut}");
        for agent in open {
            let end = turn
                .agents
                .iter()
                .find(|a| a.agent == agent)
                .unwrap()
                .end
                .as_ref()
                .unwrap();
            assert_eq!(
                end.outcome,
                Outcome::Interrupted,
                "cut {cut}, agent {agent}"
            );
        }
        // Nothing ran again and no user turn appeared: the same requests, calls and agents.
        assert_eq!(s.steps().len(), 1);
        let after = (turn.requests.len(), turn.calls.len(), turn.agents.len());
        assert_eq!(Some(after), before, "cut {cut}");
    }
}
