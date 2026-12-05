//! The updater through the real paths: the About page's button, the palette and the sidebar
//! entry. No network is ever touched: a test run is never an installed bundle, so the updater
//! reports it cannot update before it would ask anything.

use super::test_support::*;
use super::update_state::Status;
use super::*;
use crate::update::{manifest::Release, version::Version};
use gpui_kit::{TestAppContext, VisualTestContext};

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Default::default());
    draw(cx);
}

fn config_path(name: &str) -> PathBuf {
    std::env::temp_dir()
        .join(format!("foyer-update-ui-{}-{name}", std::process::id()))
        .join("config")
}

fn status(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Status {
    view.read_with(cx, |t, _| t.updates.status.clone())
}

fn release() -> Release {
    Release {
        version: Version::parse("99.0.0").unwrap(),
        notes: "Notes".into(),
        pub_date: None,
        url: "https://example.com/a.tar.gz".into(),
        signature: "S".into(),
    }
}

#[gpui_kit::test]
fn about_offers_a_check_and_reports_why_a_build_cannot_update(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, seeded(), Some(config_path("about")));
    view.update(cx, |t, cx| {
        t.settings = Some(Section::About);
        cx.notify();
    });
    draw(cx);
    assert_eq!(status(&view, cx), Status::Idle, "a build that cannot update stays silent at startup");
    click(cx, "update-check");
    assert!(
        matches!(status(&view, cx), Status::Unsupported(reason) if !reason.is_empty()),
        "the click explains instead of doing nothing"
    );
}

#[gpui_kit::test]
fn the_palette_command_opens_about_and_checks(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, seeded(), Some(config_path("palette")));
    view.update_in(cx, |t, window, cx| t.run_command("check-updates", window, cx));
    assert!(view.read_with(cx, |t, _| matches!(t.settings, Some(Section::About))));
    assert!(matches!(status(&view, cx), Status::Unsupported(_)));
}

#[gpui_kit::test]
fn demo_and_test_runs_without_a_config_folder_show_no_updater(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, seeded(), None);
    view.update(cx, |t, cx| {
        t.settings = Some(Section::About);
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("update-check").is_none());
    view.update_in(cx, |t, window, cx| t.run_command("check-updates", window, cx));
    assert_eq!(status(&view, cx), Status::Idle);
}

#[gpui_kit::test]
fn a_pending_update_shows_in_the_sidebar_and_opens_about(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, seeded(), Some(config_path("sidebar")));
    draw(cx);
    assert!(cx.debug_bounds("open-update").is_none(), "nothing pending, nothing shown");
    view.update(cx, |t, cx| {
        t.updates.status = Status::Available(release());
        cx.notify();
    });
    draw(cx);
    click(cx, "open-update");
    assert!(view.read_with(cx, |t, _| matches!(t.settings, Some(Section::About))));
    draw(cx);
    assert!(cx.debug_bounds("update-install").is_some(), "About offers the install");
}

#[gpui_kit::test]
fn update_choices_are_saved_with_the_config(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, seeded(), Some(config_path("saved")));
    let defaults = view.read_with(cx, |t, _| t.snapshot());
    assert!(defaults.update_check && !defaults.update_rc);
    view.update(cx, |t, _| {
        t.updates.auto = false;
        t.updates.rc = true;
    });
    let saved = view.read_with(cx, |t, _| t.snapshot());
    assert!(!saved.update_check && saved.update_rc);
}
