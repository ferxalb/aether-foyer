//! First-run welcome through real clicks. A "first launch" is a config path with no file; an
//! existing user's config is loaded the way `main` does, so the lifecycle is the real one.

use super::test_support::*;
use super::*;
use crate::onboarding::Status;
use gpui_kit::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px};

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Default::default());
    draw(cx);
}

/// Rows at the end of a page can sit below the 1080 px test window (and font metrics move them
/// further on some runners); a click outside the window never reaches them. The page is scrolled
/// to its end first, as a user would with the wheel.
fn scroll_to_end(cx: &mut VisualTestContext) {
    cx.simulate_event(ScrollEvent {
        position: point(px(960.), px(540.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-5000.))),
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    draw(cx);
}

fn first_launch<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext, PathBuf) {
    let dir = tmp(name);
    let path = dir.join("config");
    let (view, cx) = open(cx, Config::load(&path), Some(path.clone()));
    draw(cx);
    (view, cx, path)
}

#[gpui_kit::test]
fn first_launch_shows_the_welcome_with_three_actions(cx: &mut TestAppContext) {
    let (view, cx, _) = first_launch(cx, "welcome-first");
    assert!(view.read_with(cx, |t, _| t.welcome_active()));
    for id in [
        "welcome-open",
        "welcome-connect",
        "welcome-explore",
        "welcome-skip",
    ] {
        assert!(cx.debug_bounds(id).is_some(), "{id} is on screen");
    }
}

#[gpui_kit::test]
fn an_existing_user_is_never_sent_through_the_welcome(cx: &mut TestAppContext) {
    let dir = tmp("welcome-existing");
    let path = dir.join("config");
    std::fs::write(&path, "appearance=dark\n").unwrap();
    let config = Config::load(&path);
    assert_eq!(config.onboarding, Status::Done);
    let (view, cx) = open(cx, config, Some(path));
    draw(cx);
    assert!(!view.read_with(cx, |t, _| t.welcome_active()));
    assert!(cx.debug_bounds("welcome-open").is_none());
}

#[gpui_kit::test]
fn skipping_is_saved_and_settings_brings_the_welcome_back(cx: &mut TestAppContext) {
    let (view, cx, _) = first_launch(cx, "welcome-skip");
    click(cx, "welcome-skip");
    view.read_with(cx, |t, _| {
        assert_eq!(t.welcome.status, Status::Skipped);
        assert!(!t.welcome_active());
        assert_eq!(
            t.snapshot().onboarding,
            Status::Skipped,
            "it is what gets saved"
        );
    });
    view.update(cx, |t, cx| {
        t.settings = Some(Section::General);
        cx.notify();
    });
    draw(cx);
    scroll_to_end(cx);
    click(cx, "show-welcome");
    assert!(view.read_with(cx, |t, _| t.welcome_active() && t.settings.is_none()));
    click(cx, "welcome-skip");
    assert!(!view.read_with(cx, |t, _| t.welcome_active()));
}

#[gpui_kit::test]
fn connecting_an_agent_opens_settings_and_keeps_onboarding_resumable(cx: &mut TestAppContext) {
    let (view, cx, _) = first_launch(cx, "welcome-connect");
    click(cx, "welcome-connect");
    view.read_with(cx, |t, _| {
        assert!(t.settings == Some(Section::Agents));
        assert_eq!(
            t.welcome.status,
            Status::Pending,
            "not finished by looking around"
        );
    });
    view.update(cx, |t, cx| {
        t.settings = None;
        cx.notify();
    });
    draw(cx);
    assert!(
        view.read_with(cx, |t, _| t.welcome_active()),
        "it resumes where it was"
    );
}

#[gpui_kit::test]
fn exploring_creates_a_real_sample_project_and_finishes_onboarding(cx: &mut TestAppContext) {
    let (view, cx, path) = first_launch(cx, "welcome-explore");
    click(cx, "welcome-explore");
    wait_for(cx, "the sample project", |cx| {
        view.read_with(cx, |t, _| t.projects.len() == 1)
    });
    draw(cx);
    view.read_with(cx, |t, _| {
        let project = &t.projects[0];
        assert_eq!(project.name.as_ref(), "Foyer sample");
        assert!(project.path.as_ref().unwrap().join("README.md").is_file());
        assert_eq!(t.welcome.status, Status::Done);
        assert!(!t.welcome_active());
    });
    assert!(
        path.parent()
            .unwrap()
            .join("sample/foyer-sample/README.md")
            .is_file()
    );
}

#[gpui_kit::test]
fn agent_detection_runs_off_the_ui_thread_and_never_replaces_known_paths(cx: &mut TestAppContext) {
    let (view, cx, _) = first_launch(cx, "welcome-detect");
    let known = PathBuf::from("/known/claude");
    view.update(cx, |t, cx| {
        t.agents.claude = Some(known.clone());
        t.detect_agents_in_background(cx);
    });
    wait_for(cx, "detection", |cx| {
        view.read_with(cx, |t, _| !t.welcome.scan.running())
    });
    assert_eq!(
        view.read_with(cx, |t, _| t.agents.claude.clone()),
        Some(known)
    );
}

#[gpui_kit::test]
fn welcome_appearance_picker_updates_theme_without_leaving_onboarding(cx: &mut TestAppContext) {
    let (view, cx, _) = first_launch(cx, "welcome-appearance");
    // The picker sits below the entries; on a short window it is scrolled into view first.
    scroll_to_end(cx);
    click(cx, "welcome-appearance-light");
    view.read_with(cx, |t, _| {
        assert_eq!(t.appearance, Appearance::Light);
        assert!(t.welcome_active());
    });
    click(cx, "welcome-appearance-dark");
    view.read_with(cx, |t, _| {
        assert_eq!(t.appearance, Appearance::Dark);
        assert!(t.welcome_active());
    });
    assert!(cx.debug_bounds("welcome-rescan").is_some());
}
