//! The ambient dither on a new session's empty page: it renders only while the setting is on,
//! through the real render path, and is dropped again when the setting goes off.

use super::super::test_support::draw;
use super::tests::{work, work_project};
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn the_picture_follows_the_setting(cx: &mut TestAppContext) {
    crate::dither::set_enabled(false);
    let (view, cx, _) = work_project(cx, "ambient-layer");
    let surface = work(&view, cx);
    assert!(
        !surface.read_with(cx, |w, _| w.ambient.is_ready()),
        "off draws nothing"
    );

    crate::dither::set_enabled(true);
    draw(cx);
    cx.run_until_parked();
    draw(cx);
    let ready = surface.read_with(cx, |w, _| w.ambient.is_ready());

    crate::dither::set_enabled(false);
    draw(cx);
    let freed = !surface.read_with(cx, |w, _| w.ambient.is_ready());
    assert!(ready, "the picture is rendered once the setting is on");
    assert!(freed, "turning the setting off frees the picture");
}
