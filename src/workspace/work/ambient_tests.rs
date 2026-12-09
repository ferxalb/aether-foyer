//! The ambient dither on a new session's empty page: it renders only while the setting is on,
//! through the real render path, and is dropped again when the setting goes off.

use super::super::test_support::{draw, wait_for};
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
    // The picture is rendered on worker threads, which the test scheduler does not wait for, so
    // poll until it lands (a fixed number of parks was too few on a slow runner).
    wait_for(cx, "the ambient picture", |cx| {
        draw(cx);
        surface.read_with(cx, |w, _| w.ambient.is_ready())
    });
    let ready = surface.read_with(cx, |w, _| w.ambient.is_ready());

    crate::dither::set_enabled(false);
    draw(cx);
    let freed = !surface.read_with(cx, |w, _| w.ambient.is_ready());
    assert!(ready, "the picture is rendered once the setting is on");
    assert!(freed, "turning the setting off frees the picture");
}
