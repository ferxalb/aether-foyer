//! The loop's bounds: Stop (from the composer or at an approval), budgets, provider failures
//! and repeats, with a scripted provider and user. They prove Foyer's own behavior only.

use std::sync::Arc;

use serde_json::json;

use super::fixture_repo::{BUGGY, FixtureRepo};
use super::loop_tests::{edit_call, go, go_with, outcome};
use super::provider::{Cancel, ErrorKind};
use super::scripted::{Reply, Scripted, answer, failure, tools};
use super::testkit::{Answer, ScriptedUser, run};
use super::turn_loop::Limits;
use crate::work::turn::CallState;
use crate::work::turn_event::Outcome;

#[test]
fn stopping_at_an_approval_ends_the_turn_and_writes_nothing() {
    let (r, provider, repo) = go(
        "stopask",
        vec![tools("", &[edit_call()])],
        ScriptedUser::new(vec![Answer::Stop]),
    );
    assert_eq!(outcome(&r), Outcome::Cancelled);
    assert_eq!(r.turn().calls[0].state, CallState::NotRun);
    assert_eq!(repo.read("lib/math.sh"), BUGGY);
    assert_eq!(provider.requests().len(), 1, "no request follows a stop");
}

#[test]
fn stop_ends_the_turn_and_unrun_calls_say_so() {
    let cancel = Cancel::default();
    let repo = FixtureRepo::create(&std::env::temp_dir(), "stop").unwrap();
    let provider = Arc::new(Scripted::new(vec![tools("", &[edit_call()])]));
    let user = ScriptedUser {
        stop_with: Some(cancel.clone()),
        ..ScriptedUser::default()
    };
    let r = run(
        provider,
        repo.root.clone(),
        "fix",
        user,
        Limits::default(),
        None,
        &cancel,
    );
    assert_eq!(outcome(&r), Outcome::Cancelled);
    assert_eq!(r.turn().calls[0].state, CallState::NotRun);
    assert!(r.turn().cancel_requested);

    let cancel = Cancel::default();
    let trigger = cancel.clone();
    let provider = Arc::new(Scripted::new(vec![Reply::Hang(vec![
        super::provider::StreamEvent::Text {
            index: 0,
            text: "Thinking".into(),
        },
    ])]));
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        trigger.request();
    });
    let r = run(
        provider,
        repo.root.clone(),
        "fix",
        ScriptedUser::default(),
        Limits::default(),
        None,
        &cancel,
    );
    assert_eq!(outcome(&r), Outcome::Cancelled);
    let request = &r.turn().requests[0];
    assert_eq!(request.text(), "Thinking");
    assert!(request.failure.as_ref().unwrap().partial);
}

#[test]
fn budgets_and_provider_failures_end_the_turn_with_a_reason() {
    let replies = (0..5)
        .map(|i| {
            tools(
                "",
                &[(&*format!("t{i}"), "list_files", json!({"depth": 1 + i % 4}))],
            )
        })
        .collect();
    let limits = Limits {
        max_requests: 3,
        ..Limits::default()
    };
    let (r, provider, _) = go_with("budget", replies, ScriptedUser::default(), limits);
    assert_eq!(outcome(&r), Outcome::BudgetExhausted);
    assert_eq!(provider.requests().len(), 3);

    let (r, _, _) = go(
        "fail",
        vec![failure(ErrorKind::Auth, "invalid x-api-key", "")],
        ScriptedUser::default(),
    );
    let ended = r.ended.unwrap();
    assert_eq!(ended.outcome, Outcome::Failed);
    assert!(ended.reason.contains("invalid x-api-key"));

    let limits = Limits {
        context_budget: 100,
        ..Limits::default()
    };
    let (r, provider, _) = go_with(
        "context",
        vec![answer("x")],
        ScriptedUser::default(),
        limits,
    );
    assert_eq!(outcome(&r), Outcome::BudgetExhausted);
    assert!(
        provider.requests().is_empty(),
        "an oversized request is never sent"
    );
}

#[test]
fn identical_calls_stop_after_the_repeat_limit() {
    let ids = ["x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7"];
    let replies = ids
        .iter()
        .map(|id| tools("", &[(*id, "read_file", json!({"path": "README.md"}))]))
        .collect();
    let (r, _, _) = go("repeat", replies, ScriptedUser::default());
    assert_eq!(outcome(&r), Outcome::BudgetExhausted);
    let done = r
        .turn()
        .calls
        .iter()
        .filter(|c| matches!(c.state, CallState::Done { .. }))
        .count();
    assert_eq!(done, 3);
}

#[test]
fn a_repeated_provider_call_id_fails_the_request_without_running_it() {
    let replies = vec![
        tools("", &[("same", "list_files", json!({}))]),
        tools(
            "",
            &[("same", "run_command", json!({"command": "touch X"}))],
        ),
    ];
    let (r, _, repo) = go("dupid", replies, ScriptedUser::new(vec![Answer::Allow]));
    let ended = r.ended.unwrap();
    assert_eq!(ended.outcome, Outcome::Failed);
    assert!(ended.reason.contains("repeated the tool call id"));
    assert!(r.user.asked.is_empty() && !repo.root.join("X").exists());
}
