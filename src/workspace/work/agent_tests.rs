//! Agent turns through the real UI: typing in the composer, Enter, and clicking Allow once,
//! Decline and Stop on their real bounds. The provider is scripted (no network, no key); these
//! prove Foyer's handling, not a live model's behavior.

use std::sync::Arc;

use serde_json::json;

use super::super::test_support::*;
use super::super::*;
use super::tests::{click, with_session, work};
use crate::harness::fixture_repo::{BUGGY, FIXED, FixtureRepo};
use crate::harness::provider::StreamEvent;
use crate::harness::scripted::{Reply, Scripted, answer, tools};
use crate::work::turn::{CallState, TurnState};
use gpui_kit::{TestAppContext, VisualTestContext};

pub(super) fn setup<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    replies: Vec<Reply>,
) -> (Entity<Workspace>, &'a mut VisualTestContext, FixtureRepo) {
    let repo = FixtureRepo::create(&std::env::temp_dir(), name).unwrap();
    let config = Config {
        projects: vec![("calc".into(), Some(repo.root.clone()))],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    let provider = Arc::new(Scripted::new(replies));
    work(&view, cx).update(cx, |w, _| w.use_fixture_provider(provider, "Fixture"));
    draw(cx);
    draw(cx);
    (view, cx, repo)
}

/// Waits until the session's first turn has ended.
pub(super) fn wait_ended(view: &Entity<Workspace>, cx: &mut VisualTestContext) {
    wait_for(cx, "the turn to end", |cx| {
        matches!(turn_state(view, cx), Some(TurnState::Ended(_)))
    });
    draw(cx);
}

fn turn_state(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<TurnState> {
    with_session(view, cx, |s| {
        s.steps().iter().find_map(|st| st.turn()).map(|t| t.state())
    })
}

fn edit() -> Reply {
    tools(
        "I'll fix it.",
        &[(
            "e1",
            "edit_file",
            json!({"path": "lib/math.sh", "old_text": "$1 - $2", "new_text": "$1 + $2"}),
        )],
    )
}

#[gpui_kit::test]
fn allowing_by_click_applies_the_change_and_enter_never_approves(cx: &mut TestAppContext) {
    let (view, cx, repo) = setup(cx, "ui-allow", vec![edit(), answer("Fixed.")]);
    cx.simulate_input("fix add");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "the approval request", |cx| {
        turn_state(&view, cx) == Some(TurnState::AwaitingApproval)
    });
    draw(cx);
    cx.simulate_input("and more");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(
        turn_state(&view, cx),
        Some(TurnState::AwaitingApproval),
        "Enter does not approve"
    );
    let text = work(&view, cx).read_with(cx, |w, cx| w.composer.read(cx).value().to_string());
    assert_eq!(text, "and more", "the text waits in the composer");
    assert_eq!(repo.read("lib/math.sh"), BUGGY);
    click(cx, "work-allow-1");
    wait_for(cx, "the turn to finish", |cx| {
        matches!(turn_state(&view, cx), Some(TurnState::Ended(_)))
    });
    assert_eq!(repo.read("lib/math.sh"), FIXED);
    let done = with_session(&view, cx, |s| {
        s.steps().iter().find_map(|st| st.turn()).unwrap().calls[0]
            .state
            .clone()
    });
    assert!(matches!(done, CallState::Done { ok: true, .. }));
    repo.remove();
}

#[gpui_kit::test]
fn declining_by_click_changes_nothing(cx: &mut TestAppContext) {
    let (view, cx, repo) = setup(cx, "ui-decline", vec![edit(), answer("Okay, leaving it.")]);
    cx.simulate_input("fix add");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "the approval request", |cx| {
        turn_state(&view, cx) == Some(TurnState::AwaitingApproval)
    });
    draw(cx);
    click(cx, "work-decline-1");
    wait_for(cx, "the turn to finish", |cx| {
        matches!(turn_state(&view, cx), Some(TurnState::Ended(_)))
    });
    assert_eq!(repo.read("lib/math.sh"), BUGGY);
    repo.remove();
}

#[gpui_kit::test]
fn stop_by_click_ends_a_streaming_turn(cx: &mut TestAppContext) {
    let hang = Reply::Hang(vec![StreamEvent::Text {
        index: 0,
        text: "Thinking about it".into(),
    }]);
    let (view, cx, repo) = setup(cx, "ui-stop", vec![hang]);
    cx.simulate_input("explain");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "streaming", |cx| {
        turn_state(&view, cx) == Some(TurnState::Streaming)
    });
    draw(cx);
    click(cx, "work-submit");
    wait_for(cx, "the stop", |cx| {
        turn_state(&view, cx)
            == Some(TurnState::Ended(
                crate::work::turn_event::Outcome::Cancelled,
            ))
    });
    let running = work(&view, cx).read_with(cx, |w, _| w.running_count());
    assert_eq!(running, 0);
    repo.remove();
}
