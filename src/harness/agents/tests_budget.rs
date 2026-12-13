//! Shared budgets, resource exhaustion, cancellation and deadlines across a tree.

use std::time::{Duration, Instant};

use serde_json::json;

use super::TreeLimits;
use super::tests_support::*;
use crate::harness::provider::Cancel;
use crate::harness::scripted::{Reply, answer, tools};
use crate::harness::turn_loop::Limits;
use crate::work::turn::CallState;
use crate::work::turn_event::Outcome;

fn outcome(t: &Tree) -> Outcome {
    t.ended.as_ref().unwrap().outcome
}

fn end(t: &Tree, n: u32) -> crate::work::turn::AgentEnd {
    t.turn()
        .agents
        .iter()
        .find(|a| a.agent == n)
        .and_then(|a| a.end.clone())
        .expect("the agent ended")
}

/// A response asking for one read that differs on every round (so no call is a repeat).
fn read_on(round: usize) -> Reply {
    let id = format!("r{round}");
    let input = json!({"path": ".", "depth": 1 + (round % 4)});
    tools("", &[(id.as_str(), "list_files", input)])
}

#[test]
fn the_number_of_agents_started_is_limited() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return answer("ok");
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "one"), spawn("s2", "two")]),
            1 => tools("", &[await_a("w1", "a1")]),
            _ => answer("done"),
        }
    });
    let limits = TreeLimits {
        max_spawns: 1,
        ..TreeLimits::default()
    };
    let t = run_tree(
        "budget-spawns",
        brain,
        limits,
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Completed);
    assert_eq!(t.turn().agents.len(), 1);
    let refused = t.turn().calls[1].result.clone().unwrap();
    assert!(
        refused.contains("Not started") && refused.contains("limit of 1 agents"),
        "{refused}"
    );
}

#[test]
fn depth_is_limited_in_the_schemas_and_again_when_the_call_is_made() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return match round(r) {
                0 => tools("", &[spawn("x1", "grandchild")]),
                _ if results(r).contains("depth limit") => answer("refused"),
                _ => answer("allowed"),
            };
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "child")]),
            1 => tools("", &[await_a("w1", "a1")]),
            _ => answer("done"),
        }
    });
    let limits = TreeLimits {
        max_depth: 1,
        ..TreeLimits::default()
    };
    let t = run_tree(
        "budget-depth",
        brain.clone(),
        limits,
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(end(&t, 1).result, "refused");
    assert_eq!(t.turn().agents.len(), 1, "no grandchild exists");
    let child = brain.requests().into_iter().find(is_child).unwrap();
    // The tools that start and manage agents are not offered at the depth limit; the
    // coordination tools (messages, tasks, evidence, proposals) are, at every depth.
    let delegation = ["spawn_agent", "agent_status", "await_agent", "cancel_agent"];
    assert!(
        child.tools.iter().all(|s| !delegation.contains(&s.name)),
        "not even offered"
    );
}

#[test]
fn an_agent_stops_at_its_slice_of_requests_and_the_tree_never_exceeds_its_pool() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return read_on(round(r));
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "loop"), await_a("w1", "a1")]),
            _ => answer("done"),
        }
    });
    let limits = TreeLimits {
        max_requests: 6,
        child_requests: 2,
        ..TreeLimits::default()
    };
    let t = run_tree(
        "budget-requests",
        brain.clone(),
        limits,
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Completed);
    let child = end(&t, 1);
    assert_eq!(
        (child.outcome, child.requests),
        (Outcome::BudgetExhausted, 2)
    );
    let all = brain.requests().len();
    assert!(all <= 6, "{all} requests were sent against a pool of 6");
}

#[test]
fn the_turns_own_requests_come_from_the_same_pool() {
    let brain = Brain::new(|r| read_on(round(r)));
    let limits = TreeLimits {
        max_requests: 2,
        ..TreeLimits::default()
    };
    let t = run_tree(
        "budget-root",
        brain.clone(),
        limits,
        Limits::default(),
        &Cancel::default(),
    );
    let ended = t.ended.as_ref().unwrap();
    assert_eq!(ended.outcome, Outcome::BudgetExhausted);
    assert!(
        ended.reason.contains("model-request budget"),
        "{}",
        ended.reason
    );
    assert_eq!(brain.requests().len(), 2, "no third request was ever sent");
}

#[test]
fn tool_calls_past_the_tree_budget_are_refused_and_end_the_turn() {
    let reads: Vec<(String, serde_json::Value)> = (1..=4)
        .map(|d| (format!("c{d}"), json!({"path": ".", "depth": d})))
        .chain([("c5".to_string(), json!({"path": "lib", "depth": 1}))])
        .collect();
    let brain = Brain::new(move |_| {
        let calls: Vec<(&str, &str, serde_json::Value)> = reads
            .iter()
            .map(|(id, input)| (id.as_str(), "list_files", input.clone()))
            .collect();
        tools("", &calls)
    });
    let limits = TreeLimits {
        max_calls: 3,
        ..TreeLimits::default()
    };
    let t = run_tree(
        "budget-calls",
        brain,
        limits,
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::BudgetExhausted);
    let states: Vec<bool> = t
        .turn()
        .calls
        .iter()
        .map(|c| matches!(c.state, CallState::Done { .. }))
        .collect();
    assert_eq!(states, [true, true, true, false, false]);
    assert!(matches!(&t.turn().calls[4].state, CallState::Rejected(why) if why.contains("budget")));
}

#[test]
fn output_tokens_are_reserved_before_a_request_and_unused_ones_return_to_the_parent() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return answer_using("ok", 50);
        }
        match round(r) {
            0 => tools_using(&[spawn("s1", "t"), await_a("w1", "a1")], 100),
            _ => answer_using("done", 10),
        }
    });
    let limits = TreeLimits {
        max_output_tokens: 3000,
        ..TreeLimits::default()
    };
    let t = run_tree(
        "budget-tokens",
        brain.clone(),
        limits,
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Completed);
    let sent = |child: bool| -> Vec<u32> {
        brain
            .requests()
            .iter()
            .filter(|r| is_child(r) == child)
            .map(|r| r.max_tokens)
            .collect()
    };
    // The turn reserves its pool (3000), uses 100, so 2900 remain; the agent's slice leaves the
    // 1024 the turn keeps, so 1876; it uses 50 and returns 1826; the turn then holds 2850.
    assert_eq!(sent(true), [1876]);
    assert_eq!(sent(false), [3000, 2850]);
    assert_eq!(end(&t, 1).output_tokens, 50);
}

#[test]
fn a_response_that_reports_no_tokens_is_charged_in_full() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return answer("ok");
        }
        match round(r) {
            0 => tools_using(&[spawn("s1", "t"), await_a("w1", "a1")], 100),
            _ => answer("done"),
        }
    });
    let limits = TreeLimits {
        max_output_tokens: 3000,
        ..TreeLimits::default()
    };
    let t = run_tree(
        "budget-unreported",
        brain,
        limits,
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(
        end(&t, 1).output_tokens,
        3000 - 100 - 1024,
        "its whole reservation, not zero"
    );
}

#[test]
fn cancelling_an_agent_stops_the_agents_it_started() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return match (task(r).as_str(), round(r)) {
                ("mid", 0) => tools("", &[spawn("m1", "leaf")]),
                ("mid", _) => tools("", &[await_a("m2", "a2")]),
                _ => Reply::Hang(Vec::new()),
            };
        }
        match round(r) {
            // Wait a second so that the agent has started its own.
            0 => tools("", &[spawn("s1", "mid")]),
            1 => tools(
                "",
                &[(
                    "w0",
                    "await_agent",
                    json!({"agent": "a1", "timeout_secs": 1}),
                )],
            ),
            2 => tools("", &[cancel_a("c1", "a1")]),
            3 => tools("", &[await_a("w1", "a1")]),
            _ => answer("done"),
        }
    });
    let t = run_tree(
        "budget-cancel-tree",
        brain,
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Completed);
    assert_eq!(end(&t, 1).outcome, Outcome::Cancelled);
    assert_eq!(
        end(&t, 2).outcome,
        Outcome::Cancelled,
        "the grandchild stopped with its parent"
    );
}

#[test]
fn stopping_the_turn_stops_every_agent_and_returns_promptly() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return Reply::Hang(Vec::new());
        }
        tools("", &[spawn("s1", "stuck"), await_a("w1", "a1")])
    });
    let cancel = Cancel::default();
    let later = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        later.request();
    });
    let started = Instant::now();
    let t = run_tree(
        "budget-user-stop",
        brain,
        TreeLimits::default(),
        Limits::default(),
        &cancel,
    );
    assert_eq!(outcome(&t), Outcome::Cancelled);
    assert_eq!(end(&t, 1).outcome, Outcome::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn the_turns_deadline_is_every_agents_deadline() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return Reply::Hang(Vec::new());
        }
        tools("", &[spawn("s1", "stuck"), await_a("w1", "a1")])
    });
    let clock = Cancel::manual();
    let advance = clock.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        advance.advance(Duration::from_secs(11));
    });
    let limits = Limits {
        wall_clock: Duration::from_secs(10),
        ..Limits::default()
    };
    let t = run_tree(
        "budget-deadline",
        brain,
        TreeLimits::default(),
        limits,
        &clock,
    );
    assert_eq!(outcome(&t), Outcome::BudgetExhausted);
    assert_eq!(end(&t, 1).outcome, Outcome::BudgetExhausted);
    assert!(!clock.requested(), "the user did not stop anything");
}

#[test]
fn watching_a_running_agent_is_bounded_even_when_the_input_is_varied() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return Reply::Hang(Vec::new());
        }
        let status =
            |id: &'static str, agent: &str| (id, "agent_status", json!({ "agent": agent }));
        match round(r) {
            0 => tools("", &[spawn("s1", "stuck")]),
            // Three spellings of the same question: no identical repeat, but one poll budget.
            1 => tools(
                "",
                &[status("p1", "a1"), status("p2", "1"), status("p3", " a1")],
            ),
            2 => tools("", &[cancel_a("c1", "a1"), await_a("w1", "a1")]),
            _ => answer("done"),
        }
    });
    let limits = TreeLimits {
        max_polls: 2,
        ..TreeLimits::default()
    };
    let t = run_tree(
        "budget-polls",
        brain,
        limits,
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(outcome(&t), Outcome::Completed);
    let calls = &t.turn().calls;
    assert!(matches!(calls[1].state, CallState::Done { ok: true, .. }));
    assert!(matches!(calls[2].state, CallState::Done { ok: true, .. }));
    let third = &calls[3];
    assert!(
        matches!(third.state, CallState::Done { ok: false, .. }),
        "{:?}",
        third.state
    );
    assert!(third.result.clone().unwrap().contains("used up"));
    // Collecting an agent that has ended is not polling.
    assert!(matches!(calls[5].state, CallState::Done { ok: true, .. }));
}
