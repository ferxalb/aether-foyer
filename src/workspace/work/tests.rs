//! The work surface through the user's paths: typing in the composer and pressing Enter, the
//! real key bindings, and mouse clicks on the rendered buttons.

use super::super::test_support::*;
use super::super::*;
use super::{Inspect, WorkSurface};
use crate::work::WorkSession;
use crate::work::session::StepState;
use gpui_kit::{TestAppContext, VisualTestContext};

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

/// Seeds a command from an older Work session without starting a process.
pub(super) fn historical_command(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    line: &str,
    output: &str,
    code: i32,
) {
    use crate::work::event::{Event, ExitFacts, Origin, Stream};
    work(view, cx).update(cx, |w, cx| {
        let context = w.context.as_ref().unwrap();
        let cwd = context.folder.as_deref().unwrap().display().to_string();
        let id = w.ensure_session(context.id).unwrap();
        let session = w.session_mut(id).unwrap();
        let step = session.next_step_id();
        let now = crate::work::now_ms();
        session
            .apply(
                now,
                Event::CommandStarted {
                    step,
                    line: line.into(),
                    cwd,
                    environment: "local".into(),
                    origin: Origin::User,
                    pid: 1,
                },
            )
            .unwrap();
        if !output.is_empty() {
            session
                .apply(
                    now,
                    Event::Output {
                        step,
                        stream: Stream::Stdout,
                        text: output.into(),
                    },
                )
                .unwrap();
        }
        session
            .apply(
                now,
                Event::CommandExited {
                    step,
                    exit: ExitFacts {
                        code: Some(code),
                        ..ExitFacts::default()
                    },
                },
            )
            .unwrap();
        w.persist(id, true);
        w.save_selection();
        cx.notify();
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
fn composer_records_shell_like_text_as_an_instruction(cx: &mut TestAppContext) {
    let (view, cx, dir) = work_project(cx, "work-instruct");
    let marker = dir.join("ran");
    let prompt = format!("$ touch {}", marker.display());
    submit(cx, &prompt);
    assert_eq!(state(&view, cx, 1), Some(StepState::NotSent));
    assert_eq!(
        with_session(&view, cx, |s| s.step(1).unwrap().text().to_owned()),
        prompt
    );
    assert!(!marker.exists());
    assert!(cx.debug_bounds("work-as-command-1").is_none());
}

#[gpui_kit::test]
fn setup_opens_agent_settings(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "work-empty");
    let row = cx.debug_bounds("work-configure-agent").expect("setup row");
    cx.simulate_click(
        gpui_kit::point(row.left() + gpui_kit::px(24.), row.center().y),
        Default::default(),
    );
    draw(cx);
    assert!(view.read_with(cx, |w, _| matches!(w.settings, Some(Section::Agents))));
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
    historical_command(&view, cx, "echo again", "again", 0);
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
    let output = (1..=50).map(|n| format!("{n}\n")).collect::<String>();
    historical_command(&view, cx, "seq 1 50", &output, 0);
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
fn new_session_shortcut_starts_a_fresh_session_and_the_sidebar_returns_to_the_old_one(
    cx: &mut TestAppContext,
) {
    let (view, cx, _) = work_project(cx, "work-sessions");
    submit(cx, "echo first");
    assert_eq!(state(&view, cx, 1), Some(StepState::NotSent));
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
    assert_eq!(state(&view, cx, 1), Some(StepState::NotSent));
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
    assert_eq!(state(&view, cx, 2), Some(StepState::NotSent));
}

#[gpui_kit::test]
fn the_composer_model_menu_changes_reasoning_effort(cx: &mut TestAppContext) {
    let (view, cx, _) = work_project(cx, "work-model-effort");
    let work = work(&view, cx);
    cx.update(|_, cx| {
        work.update(cx, |work, cx| {
            work.provider
                .switch_kind(super::provider_kind::ProviderKind::OpenAi);
            work.provider.base_url = "http://localhost:11434/v1".into();
            work.provider.model = "gpt-6-luna".into();
            work.provider.effort = Some("medium".into());
            cx.notify();
        });
    });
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
        assert_eq!(
            work.provider.effective_api(),
            crate::harness::openai::Api::Responses
        );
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
