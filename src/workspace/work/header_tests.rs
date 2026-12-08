//! The session header's overflow menu, through real clicks on its trigger and rows.

use super::tests::{click_session_menu, submit, wait_state, work, work_project};
use crate::work::session::StepState;
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn the_menu_copies_the_log_and_closes_a_temporary_session(cx: &mut TestAppContext) {
    let (view, cx, _dir) = work_project(cx, "work-header-menu");
    submit(cx, "echo menu");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    click_session_menu(&view, cx, 0);
    let copied = cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap_or_default();
    assert!(copied.lines().count() >= 2, "{copied}");
    assert!(copied.contains("echo menu"), "the log holds the command");

    let saved = work(&view, cx).read_with(cx, |w, _| w.storage.enabled());
    click_session_menu(&view, cx, 2);
    let count = work(&view, cx).read_with(cx, |w, _| {
        w.sessions.iter().filter(|s| !s.steps().is_empty()).count()
    });
    if saved {
        let asking = work(&view, cx).read_with(cx, |w, _| w.confirm_delete.is_some());
        assert!(asking, "a saved session asks before it is deleted");
    } else {
        assert_eq!(count, 0, "a temporary session closes at once");
    }
}

#[gpui_kit::test]
fn the_title_keeps_a_readable_width_in_a_narrow_window(cx: &mut TestAppContext) {
    let (_view, cx, _dir) = work_project(cx, "work-header-narrow");
    submit(cx, "echo a-rather-long-first-instruction-for-the-title");
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(700.)));
    super::super::test_support::draw(cx);
    let title = cx
        .debug_bounds("work-session-title")
        .expect("the title is on screen");
    assert!(
        title.size.width >= gpui_kit::px(90.),
        "title is {:?} wide",
        title.size.width
    );
}
