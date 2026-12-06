//! Agents end to end with a scripted provider: recursion, isolation, real concurrency, how
//! agents report to the turn that started them, and provider failures. Scripts prove Foyer's
//! own behavior, not a model's.

use serde_json::Value;

use super::TreeLimits;
use super::tests_support::*;
use crate::harness::provider::{Cancel, ErrorKind};
use crate::harness::scripted::{Reply, answer, failure, tools};
use crate::harness::turn_loop::Limits;
use crate::work::turn::{AgentRun, CallState};
use crate::work::turn_event::Outcome;

pub(super) fn kinds(t: &Tree) -> Vec<String> {
    t.lines()
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v["type"].as_str().map(str::to_string))
        .collect()
}

fn agent(t: &Tree, n: u32) -> AgentRun {
    t.turn()
        .agents
        .iter()
        .find(|a| a.agent == n)
        .cloned()
        .unwrap()
}

fn outcome(t: &Tree) -> Outcome {
    t.ended.as_ref().unwrap().outcome
}

fn end_of(t: &Tree, n: u32) -> (Outcome, String, String) {
    let e = agent(t, n).end.expect("the agent ended");
    (e.outcome, e.reason, e.result)
}

#[test]
fn agents_answer_their_parent_each_in_its_own_empty_context() {
    let brain = brain_alpha_beta();
    let t = run_tree(
        "agents-basic",
        brain.clone(),
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Completed);
    assert!(
        t.turn()
            .calls
            .iter()
            .all(|c| matches!(c.state, CallState::Done { ok: true, .. }))
    );
    let awaited = t.turn().calls[2].result.clone().unwrap();
    assert!(
        awaited.contains("a1 completed") && awaited.contains("found:alpha"),
        "{awaited}"
    );
    assert!(
        t.turn().calls[3]
            .result
            .clone()
            .unwrap()
            .contains("found:beta")
    );

    assert_eq!(t.turn().agents.len(), 2);
    for (n, task) in [(1, "alpha"), (2, "beta")] {
        let a = agent(&t, n);
        assert_eq!(
            (a.parent, a.depth, a.call, a.task.as_str()),
            (0, 1, n, task)
        );
        let (outcome, _, result) = end_of(&t, n);
        assert_eq!(
            (outcome, result),
            (Outcome::Completed, format!("found:{task}"))
        );
    }
    // Isolation: an agent sees its task and nothing of the conversation that started it.
    let children: Vec<_> = brain.requests().into_iter().filter(is_child).collect();
    assert_eq!(children.len(), 2);
    for request in children {
        assert_eq!(request.messages.len(), 1);
        assert!(
            !request.messages[0]
                .to_string()
                .contains("investigate the project")
        );
    }
}

fn brain_alpha_beta() -> std::sync::Arc<Brain> {
    Brain::new(|r| {
        if is_child(r) {
            return answer(&format!("found:{}", task(r)));
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "alpha"), spawn("s2", "beta")]),
            1 => tools("", &[await_a("w1", "a1"), await_a("w2", "a2")]),
            _ => answer("done"),
        }
    })
}

#[test]
fn an_agent_starts_agents_of_its_own_and_every_start_is_recorded_before_its_end() {
    let brain = Brain::new(|r| match (is_child(r), task(r).as_str(), round(r)) {
        (false, _, 0) => tools_using(&[spawn("s1", "mid")], 50),
        (false, _, 1) => tools_using(&[await_a("w1", "a1")], 50),
        (false, _, _) => answer_using("done", 50),
        (true, "mid", 0) => tools_using(&[spawn("m1", "leaf")], 50),
        (true, "mid", 1) => tools_using(&[await_a("m2", "a2")], 50),
        (true, "mid", _) if results(r).contains("found-leaf") => answer_using("mid:leaf-ok", 50),
        (true, "mid", _) => answer_using("mid:leaf-missing", 50),
        _ => answer_using("found-leaf", 50),
    });
    let t = run_tree(
        "agents-nested",
        brain,
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Completed);
    let leaf = agent(&t, 2);
    assert_eq!(
        (leaf.parent, leaf.depth, leaf.call),
        (1, 2, 1),
        "provenance names the spawner"
    );
    assert_eq!(end_of(&t, 1).2, "mid:leaf-ok");
    assert_eq!(end_of(&t, 2).2, "found-leaf");

    let order: Vec<String> = t
        .lines()
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["type"].as_str().is_some_and(|k| k.starts_with("agent.")))
        .map(|v| format!("{}:{}", v["type"].as_str().unwrap(), v["agent"]))
        .collect();
    let at = |what: &str| order.iter().position(|e| e == what).unwrap();
    assert!(at("agent.spawned:1") < at("agent.spawned:2"), "{order:?}");
    assert!(at("agent.spawned:2") < at("agent.ended:2"));
    assert!(at("agent.spawned:1") < at("agent.ended:1"));
}

#[test]
fn agents_run_side_by_side_not_one_after_another() {
    let brain = Brain::gated(3, |r| {
        if is_child(r) {
            return answer(&format!("found:{}", task(r)));
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "x"), spawn("s2", "y"), spawn("s3", "z")]),
            1 => tools(
                "",
                &[
                    await_a("w1", "a1"),
                    await_a("w2", "a2"),
                    await_a("w3", "a3"),
                ],
            ),
            _ => answer("done"),
        }
    });
    let t = run_tree(
        "agents-parallel",
        brain.clone(),
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Completed);
    // The turn's own next request may overlap them, so this is a floor, not an exact count.
    assert!(brain.peak() >= 3, "all three were in the provider at once");
    assert!((1..=3).all(|n| end_of(&t, n).0 == Outcome::Completed));
}

#[test]
fn a_start_beyond_the_concurrency_limit_is_refused_not_queued() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return Reply::Hang(Vec::new());
        }
        match round(r) {
            0 => tools(
                "",
                &[spawn("s1", "h1"), spawn("s2", "h2"), spawn("s3", "h3")],
            ),
            1 => tools(
                "",
                &[
                    cancel_a("c1", "a1"),
                    cancel_a("c2", "a2"),
                    await_a("w1", "a1"),
                    await_a("w2", "a2"),
                ],
            ),
            _ => answer("done"),
        }
    });
    let limits = TreeLimits {
        max_concurrency: 2,
        ..TreeLimits::default()
    };
    let t = run_tree(
        "agents-concurrency",
        brain,
        limits,
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(
        outcome(&t),
        Outcome::Completed,
        "nothing waited for a slot, so nothing deadlocked"
    );
    let third = &t.turn().calls[2];
    assert!(matches!(third.state, CallState::Done { ok: false, .. }));
    let why = third.result.clone().unwrap();
    assert!(
        why.contains("Not started") && why.contains("already running"),
        "{why}"
    );
    assert_eq!(
        t.turn().agents.len(),
        2,
        "the refused start left no agent behind"
    );
    assert_eq!(end_of(&t, 1).0, Outcome::Cancelled);
    assert_eq!(end_of(&t, 2).0, Outcome::Cancelled);
}

#[test]
fn a_provider_failure_ends_that_agent_alone_and_its_parent_reads_why() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return failure(ErrorKind::Server, "boom", "");
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "doomed")]),
            1 => tools("", &[await_a("w1", "a1")]),
            _ => answer("I could not get that answer."),
        }
    });
    let t = run_tree(
        "agents-failure",
        brain,
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Completed, "the parent carries on");
    let (how, reason, _) = end_of(&t, 1);
    assert_eq!(how, Outcome::Failed);
    assert!(reason.contains("boom"), "{reason}");
    let told = t.turn().calls[1].result.clone().unwrap();
    assert!(
        told.contains("a1 failed") && told.contains("boom"),
        "{told}"
    );
}

#[test]
fn when_the_turns_own_request_fails_its_running_agents_are_stopped_and_recorded() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return Reply::Hang(Vec::new());
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "stuck")]),
            _ => failure(ErrorKind::Server, "down", ""),
        }
    });
    let t = run_tree(
        "agents-root-fails",
        brain,
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Failed);
    assert_eq!(
        end_of(&t, 1).0,
        Outcome::Cancelled,
        "no agent outlives its turn"
    );
    let kinds = kinds(&t);
    let ended = kinds.iter().position(|k| k == "agent.ended").unwrap();
    assert!(ended < kinds.iter().position(|k| k == "turn.ended").unwrap());
}
