//! The window's title bar, as the platform draws it.
//!
//! On macOS the window keeps AppKit's own transparent title bar (no
//! `NSToolbar`, so the corner radius is the system's for a window without
//! one). The header band is 44 px tall and the window controls are centered
//! in it; the header's left inset is read back from AppKit's real zoom button
//! frame instead of assumed. Elsewhere, and in test windows, fixed metrics
//! apply.

use gpui_kit::{Pixels, TitlebarOptions, Window, point, px};

use crate::ui::title_bar::{TITLE_BAR_HEIGHT, traffic_light_inset};

/// Space between the last window control and the header's first item, the
/// same 12 px the header uses as its plain left padding.
const CONTROLS_GAP: f32 = 12.;
/// Never shorter than the 28 px icon buttons the headers hold.
const MIN_HEIGHT: f32 = 28.;
/// Native-toolbar-like band height: the pill and icon buttons float with air
/// above and below instead of touching the top edge and the rounded corner.
const BAND_HEIGHT: f32 = 44.;
/// Window controls' top-left corner inside that band, centering the 14 px
/// buttons vertically (macOS only; elsewhere GPUI ignores it).
const CONTROLS_ORIGIN: (f32, f32) = (14., 15.);

/// A transparent title bar with the window controls centered in the header band.
pub fn titlebar_options() -> TitlebarOptions {
    TitlebarOptions {
        title: None,
        appears_transparent: true,
        traffic_light_position: cfg!(target_os = "macos")
            .then(|| point(px(CONTROLS_ORIGIN.0), px(CONTROLS_ORIGIN.1))),
    }
}

/// Height of a header that sits in the title bar band, so its items share
/// the window controls' center line.
pub fn header_height(window: &Window) -> Pixels {
    match native_titlebar::titlebar(window) {
        Some(bar) => px(bar.height.max(MIN_HEIGHT).max(BAND_HEIGHT)),
        // No native title bar to match (Windows, Linux, full screen, tests).
        None => TITLE_BAR_HEIGHT + px(6.),
    }
}

/// Left inset that keeps a header's content clear of the window controls.
pub fn controls_inset(window: &Window) -> Pixels {
    match native_titlebar::titlebar(window) {
        Some(bar) => px(bar.controls_end + CONTROLS_GAP),
        None => traffic_light_inset(window),
    }
}
