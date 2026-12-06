//! The work surface through the user's paths: typing in the composer and pressing Enter, the
//! real key bindings, and mouse clicks on the rendered buttons. Commands are real processes
//! run by `/bin/sh`; nothing is mocked.

use super::super::test_support::*;
use super::super::*;
use super::{Inspect, WorkSurface};
use crate::work::session::StepState;
use crate::work::{SessionStatus, WorkSession};
use gpui_kit::{TestAppContext, VisualTestContext};

pub(super) const MODE_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-/"
} else {
    "ctrl-/"
};
pub(super) const VIEW_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-j"
} else {
    "ctrl-shift-j"
};

pub(super) fn work_project<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext, PathBuf) {
    let dir = tmp(name);
    let config = Config {
        projects: vec![("p".into(), Some(dir.clone()))],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    draw(cx);
    draw(cx);
    (view, cx, dir)
}

pub(super) fn work(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<WorkSurface> {
    view.read_with(cx, |t, _| t.work.clone())
}

pub(super) fn with_session<R>(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&WorkSession) -> R,
) -> R {
    let work = work(view, cx);
    work.read_with(cx, |w, _| {
        let project = w.context.as_ref().unwrap().id;
        f(w.current(project).expect("a session exists"))
    })
}

pub(super) fn state(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    step: u32,
) -> Option<StepState> {
    with_session(view, cx, |s| s.step(step).map(|s| s.state.clone()))
}

pub(super) fn submit(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.simulate_keystrokes("enter");
    draw(cx);
}

pub(super) fn wait_state(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    step: u32,
    done: fn(&StepState) -> bool,
) {
    wait_for(cx, "step state", |cx| {
        state(view, cx, step).is_some_and(|s| done(&s))
    });
    draw(cx);
}

pub(super) fn click(cx: &mut VisualTestContext, selector: &str) {
    let bounds = cx
        .debug_bounds(Box::leak(selector.to_string().into_boxed_str()))
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Default::default());
    draw(cx);
}

/// Opens the session header's overflow menu by clicking it, then clicks its row `index`.
pub(super) fn click_session_menu(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    index: usize,
) {
    click(cx, "work-session-menu");
    draw(cx);
    let menu = work(view, cx).read_with(cx, |w, _| w.session_menu.state.clone());
    let row = menu.read_with(cx, |m, _| m.row_bounds(0, index));
    cx.simulate_mouse_move(row.center(), None, Default::default());
    draw(cx);
    cx.simulate_click(row.center(), Default::default());
    draw(cx);
}

pub(super) fn composer_focused(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let work = work(view, cx);
    cx.update(|window, cx| {
        let composer = work.read(cx).composer.clone();
        composer.read(cx).focus_handle(cx).is_focused(window)
    })
}

#[gpui_kit::test]
fn typed_commands_report_real_output_success_and_failure(cx: &mut TestAppContext) {
    let (view, cx, dir) = work_project(cx, "work-run");
    assert!(
        view.read_with(cx, |t, cx| t.work_visible(cx)),
        "work is the default view"
    );
    assert!(composer_focused(&view, cx), "the composer has the keyboard");
    submit(cx, "pwd; echo oops >&2");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    let text = with_session(&view, cx, |s| s.step(1).unwrap().output.text());
    let real = std::fs::canonicalize(&dir).unwrap();
    assert!(
        text.contains(&real.display().to_string()) || text.contains(&dir.display().to_string()),
        "{text}"
    );
    assert!(text.lines().any(|l| l == "oops"), "stderr kept: {text}");
    submit(cx, "exit 3");
    wait_state(&view, cx, 2, |s| *s == StepState::Failed { code: 3 });
    assert_eq!(
        with_session(&view, cx, WorkSession::status),
        SessionStatus::Failed
    );
    let id = with_session(&view, cx, |s| s.id.0);
    assert!(
        cx.debug_bounds(Box::leak(format!("work-session-row-{id}").into_boxed_str()))
            .is_some(),
        "listed in the sidebar"
    );
}

#[gpui_kit::test]
fn cancel_button_ends_the_process_and_only_then_reports_cancelled(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "work-cancel");
    submit(cx, "echo up; sleep 30");
    wait_for(cx, "output", |cx| {
        with_session(&view, cx, |s| s.step(1).unwrap().output.text() == "up")
    });
    draw(cx);
    let pid = with_session(&view, cx, |s| s.step(1).unwrap().pid.unwrap());
    click(cx, "work-cancel-1");
    let requested = with_session(&view, cx, |s| s.step(1).unwrap().cancel_requested);
    assert!(requested, "the click requested cancellation");
    wait_state(&view, cx, 1, |s| *s == StepState::Cancelled);
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .unwrap();
    assert!(
        !alive.success(),
        "the process group is gone once Cancelled is shown"
    );
    assert!(
        cx.debug_bounds("work-cancel-1").is_none(),
        "no cancel button on a finished step"
    );
}

#[gpui_kit::test]
fn instructions_are_recorded_never_executed_unless_the_user_runs_them(cx: &mut TestAppContext) {
    let (view, cx, dir) = work_project(cx, "work-instruct");
    let marker = dir.join("ran");
    cx.simulate_keystrokes(MODE_KEY);
    submit(cx, &format!("touch {}", marker.display()));
    assert_eq!(state(&view, cx, 1), Some(StepState::NotSent));
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!marker.exists(), "an instruction never reaches a shell");
    click(cx, "work-as-command-1");
    wait_state(&view, cx, 2, |s| *s == StepState::Succeeded);
    assert!(marker.exists(), "the explicit action ran it");
    // `$ ` in Instruct mode is the visible escape to a command.
    submit(cx, "$ echo escaped");
    wait_state(&view, cx, 3, |s| *s == StepState::Succeeded);
}

#[gpui_kit::test]
fn terminals_stay_one_shortcut_away_with_focus_following(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "work-terminals");
    cx.simulate_keystrokes(VIEW_KEY);
    draw(cx);
    assert!(
        !view.read_with(cx, |t, cx| t.work_visible(cx)),
        "terminals view (launcher)"
    );
    cx.simulate_keystrokes(tab_keys!().0);
    draw(cx);
    draw(cx);
    let terminal = view
        .read_with(cx, |t, cx| t.visible_terminal(cx))
        .expect("terminal on screen");
    assert!(cx.update(|window, cx| terminal.read(cx).focus_handle(cx).is_focused(window)));
    cx.simulate_keystrokes(VIEW_KEY);
    draw(cx);
    draw(cx);
    assert!(view.read_with(cx, |t, cx| t.work_visible(cx)));
    assert!(
        composer_focused(&view, cx),
        "back on the work surface, the composer has the keyboard"
    );
    assert_eq!(
        view.read_with(cx, |t, _| t.terminals.len()),
        1,
        "switching never closes terminals"
    );
    // The header switch is a real control too.
    let bounds = cx.debug_bounds("project-view-switch").expect("view switch");
    let right = gpui_kit::point(bounds.right() - bounds.size.width / 4., bounds.center().y);
    cx.simulate_click(right, Default::default());
    draw(cx);
    assert!(
        !view.read_with(cx, |t, cx| t.work_visible(cx)),
        "clicked Terminals"
    );
}

#[gpui_kit::test]
fn a_finished_command_reruns_in_a_real_terminal_on_request(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "work-in-terminal");
    submit(cx, "echo again");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    click(cx, "work-in-terminal-1");
    draw(cx);
    let command = view.read_with(cx, |t, _| {
        t.terminals.first().map(|s| s.command.to_string())
    });
    assert_eq!(command.as_deref(), Some("echo again"));
    assert!(
        !view.read_with(cx, |t, cx| t.work_visible(cx)),
        "the terminal is shown"
    );
}

#[gpui_kit::test]
fn inspector_opens_from_a_step_and_escape_closes_it(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "work-inspect");
    submit(cx, "seq 1 50");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    click(cx, "work-inspect-1");
    let work = work(&view, cx);
    assert!(matches!(
        work.read_with(cx, |w, _| w.inspecting),
        Some(Inspect::Output(_, 1))
    ));
    let lines = with_session(&view, cx, |s| s.step(1).unwrap().output.len());
    assert_eq!(
        lines, 50,
        "the inspector shows all kept lines, not the preview"
    );
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(work.read_with(cx, |w, _| w.inspecting.is_none()));
}

#[gpui_kit::test]
fn a_missing_folder_is_a_failed_start_not_a_silent_no_op(cx: &mut TestAppContext) {
    let (view, cx, dir) = work_project(cx, "work-missing");
    std::fs::remove_dir_all(&dir).unwrap();
    submit(cx, "echo hi");
    match state(&view, cx, 1) {
        Some(StepState::NotStarted { error }) => {
            assert!(error.contains("Folder not found"), "{error}")
        }
        other => panic!("expected NotStarted, got {other:?}"),
    }
}

#[gpui_kit::test]
fn new_session_shortcut_starts_a_fresh_session_and_the_sidebar_returns_to_the_old_one(
    cx: &mut TestAppContext,
) {
    let (view, cx, _) = work_project(cx, "work-sessions");
    submit(cx, "echo first");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    let first = with_session(&view, cx, |s| s.id);
    let new_key = if cfg!(target_os = "macos") {
        "cmd-shift-n"
    } else {
        "ctrl-shift-n"
    };
    cx.simulate_keystrokes(new_key);
    draw(cx);
    assert_ne!(with_session(&view, cx, |s| s.id), first);
    assert!(with_session(&view, cx, |s| s.steps().is_empty()));
    click(cx, &format!("work-session-row-{}", first.0));
    assert_eq!(with_session(&view, cx, |s| s.id), first);
}

#[gpui_kit::test]
fn the_keyboard_stays_with_the_composer_after_clicks_and_settings(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "work-focus");
    submit(cx, "echo one");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    // A click on the log itself (not a control) must not hand focus to the window root.
    let log = cx.debug_bounds("work-log").expect("log on screen");
    cx.simulate_click(
        gpui_kit::point(log.center().x, log.top() + gpui_kit::px(4.)),
        Default::default(),
    );
    draw(cx);
    assert!(
        composer_focused(&view, cx),
        "clicking the log keeps the composer focused"
    );
    // Settings hide the composer; Escape brings the keyboard back to it.
    cx.simulate_keystrokes(concat!(m!(), ","));
    draw(cx);
    assert!(
        !composer_focused(&view, cx),
        "a hidden composer does not keep the keyboard"
    );
    cx.simulate_keystrokes("escape");
    draw(cx);
    draw(cx);
    assert!(view.read_with(cx, |t, _| t.settings.is_none()));
    assert!(
        composer_focused(&view, cx),
        "leaving settings returns to the composer"
    );
    submit(cx, "echo two");
    wait_state(&view, cx, 2, |s| *s == StepState::Succeeded);
}

#[gpui_kit::test]
fn the_composer_model_menu_changes_reasoning_effort(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "work-model-effort");
    let work = work(&view, cx);
    cx.update(|_, cx| {
        work.update(cx, |work, cx| {
            work.provider.switch_kind(super::provider_kind::ProviderKind::OpenAi);
            work.provider.base_url = "http://localhost:11434/v1".into();
            work.provider.model = "gpt-6-luna".into();
            work.provider.effort = Some("medium".into());
            cx.notify();
        });
    });
    cx.simulate_keystrokes(MODE_KEY);
    draw(cx);
    click(cx, "work-model-menu");
    cx.simulate_keystrokes("right down enter");
    draw(cx);
    work.read_with(cx, |work, _| {
        assert_eq!(work.provider.model, "gpt-6-luna");
        assert_eq!(work.provider.effort.as_deref(), Some("minimal"));
    });
}

#[gpui_kit::test]
fn agents_settings_add_models_to_the_selected_compatible_endpoint(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "agent-model-settings");
    let work = work(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.settings = Some(Section::Agents);
            cx.notify();
        });
        work.update(cx, |work, cx| {
            work.provider_inputs.endpoint.update(cx, |input, cx| {
                input.set_value("http://localhost:11434/v1/responses", window, cx);
            });
        });
    });
    draw(cx);
    click(cx, "provider-apply-endpoint");
    for model in ["qwen3:8b", "llama3.2"] {
        cx.update(|window, cx| {
            let field = work.read(cx).provider_inputs.model.clone();
            field.update(cx, |input, cx| input.set_value(model, window, cx));
        });
        draw(cx);
        click(cx, "provider-add-model");
    }
    work.read_with(cx, |work, cx| {
        assert_eq!(work.provider.models(), vec!["qwen3:8b", "llama3.2"]);
        assert_eq!(work.provider.model, "llama3.2");
        assert!(work.provider_inputs.model.read(cx).value().is_empty());
        assert_eq!(work.provider.effective_api(), crate::harness::openai::Api::Responses);
    });
}

#[gpui_kit::test]
fn agent_provider_picker_selects_built_in_openai_after_a_custom_endpoint(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "builtin-agent-provider");
    let work = work(&view, cx);
    cx.update(|window, cx| {
        work.update(cx, |work, cx| {
            work.apply_endpoint("http://localhost:11434/v1", window, cx);
            work.apply_model("llama3.2", window, cx);
        });
    });
    cx.simulate_keystrokes(MODE_KEY);
    draw(cx);
    click(cx, "agent-provider-picker");
    click(cx, "agent-provider-OpenAI");
    work.read_with(cx, |work, _| {
        assert!(!work.provider.uses_compatible_endpoint());
        assert!(work.provider.models().contains(&"gpt-6-luna"));
        assert!(!work.provider.models().contains(&"llama3.2"));
        assert_eq!(
            work.provider.compatible_endpoints(),
            vec!["http://localhost:11434/v1"],
        );
    });
}
