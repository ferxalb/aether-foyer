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

#[gpui_kit::test]
fn pending_approval_surfaces_in_workspace_attention_and_approves_by_shortcut(
    cx: &mut TestAppContext,
) {
    let (view, cx, repo) = setup(cx, "ui-shortcut-allow", vec![edit(), answer("Fixed.")]);
    cx.simulate_input("fix add");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "the approval request", |cx| {
        turn_state(&view, cx) == Some(TurnState::AwaitingApproval)
    });
    draw(cx);
    // The pending approval must appear in Workspace attention and the project badge count.
    view.read_with(cx, |t, _| {
        let project = t.projects[0].id;
        assert_eq!(t.project_attention(project), 1);
        assert!(t.attention.iter().any(|a| a.work_session.is_some()));
    });
    let approve = if cfg!(target_os = "macos") {
        "cmd-shift-y"
    } else {
        "ctrl-shift-y"
    };
    cx.simulate_keystrokes(approve);
    wait_for(cx, "the turn to finish", |cx| {
        matches!(turn_state(&view, cx), Some(TurnState::Ended(_)))
    });
    draw(cx);
    assert_eq!(repo.read("lib/math.sh"), FIXED);
    view.read_with(cx, |t, _| {
        assert_eq!(t.project_attention(t.projects[0].id), 0);
    });
    repo.remove();
}

#[gpui_kit::test]
fn instruction_submitted_while_streaming_queues_and_runs_after_turn_finishes(
    cx: &mut TestAppContext,
) {
    // `paced` ends with the completion event; without it the first turn would fail and,
    // by design, drop the queued instruction.
    let slow = crate::harness::scripted::paced(
        "First answer.",
        6,
        std::time::Duration::from_millis(200),
    );
    let (view, cx, repo) = setup(cx, "ui-queue", vec![slow, answer("Second answer.")]);
    cx.simulate_input("first prompt");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "first turn active", |cx| {
        matches!(
            turn_state(&view, cx),
            Some(TurnState::Requesting | TurnState::Streaming)
        )
    });
    // Submit a follow-up while the first turn is still running: it queues and clears the composer.
    cx.simulate_input("second prompt");
    cx.simulate_keystrokes("enter");
    draw(cx);
    let composer_text = work(&view, cx).read_with(cx, |w, cx| w.composer.read(cx).value().to_string());
    assert_eq!(composer_text, "", "composer clears once instruction is queued");
    // Wait until both turns have been recorded and finished.
    wait_for(cx, "queued turn to finish", |cx| {
        with_session(&view, cx, |s| {
            let turns: Vec<_> = s.steps().iter().filter_map(|st| st.turn()).collect();
            turns.len() == 2
                && turns.iter().all(|t| {
                    matches!(
                        t.state(),
                        TurnState::Ended(crate::work::turn_event::Outcome::Completed)
                    )
                })
        })
    });
    let prompts: Vec<String> = with_session(&view, cx, |s| {
        s.steps()
            .iter()
            .filter_map(|st| st.turn().map(|t| t.text.clone()))
            .collect()
    });
    assert_eq!(prompts, vec!["first prompt", "second prompt"]);
    repo.remove();
}

#[gpui_kit::test]
fn restricted_turn_ignores_saved_auto_instructions_and_git(cx: &mut TestAppContext) {
    let git = tools("", &[("g1", "git_status", json!({}))]);
    let (view, cx, repo) = setup(cx, "ui-restricted", vec![git, edit(), answer("Done.")]);
    std::fs::write(repo.root.join("AGENTS.md"), "fixture instructions").unwrap();
    crate::harness::auto::set_enabled(true);
    cx.simulate_input("fix add");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "restricted approval", |cx| {
        turn_state(&view, cx) == Some(TurnState::AwaitingApproval)
    });
    draw(cx);
    with_session(&view, cx, |s| {
        let turn = s.steps().iter().find_map(|st| st.turn()).unwrap();
        assert!(turn.attachments.is_empty());
        assert!(matches!(&turn.calls[0].state, CallState::Rejected(reason) if reason.contains("trust")));
    });
    assert_eq!(repo.read("lib/math.sh"), BUGGY);
    click(cx, "work-decline-2");
    wait_ended(&view, cx);
    repo.remove();
}

#[gpui_kit::test]
fn trusting_loads_instructions_and_revocation_hides_auto(cx: &mut TestAppContext) {
    let (view, cx, repo) = setup(cx, "ui-trust", vec![answer("Done.")]);
    std::fs::write(repo.root.join("AGENTS.md"), "fixture instructions").unwrap();
    cx.simulate_input("read instructions");
    click(cx, "work-trust");
    click(cx, "work-trust-confirm");
    click(cx, "work-submit");
    wait_ended(&view, cx);
    with_session(&view, cx, |s| {
        let turn = s.steps().iter().find_map(|st| st.turn()).unwrap();
        assert!(turn.attachments.iter().any(|a| a.text == "fixture instructions"));
    });
    click(cx, "work-trust");
    assert!(cx.debug_bounds("work-approvals").is_none());
    repo.remove();
}
