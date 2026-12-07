//! The window's title bar, as the platform draws it.
//!
//! On macOS the window keeps AppKit's own title bar: the window controls stay
//! where the system puts them, so the corner radius (which Apple sizes around
//! those controls on a window without a toolbar) and the controls' spacing
//! follow the running macOS version. The app's headers are then measured from
//! that title bar instead of fixed pixel values. Elsewhere, and in test
//! windows, the previous fixed metrics apply.

use gpui_kit::{Pixels, TitlebarOptions, Window, px};

use crate::ui::title_bar::{TITLE_BAR_HEIGHT, traffic_light_inset};

/// Space between the last window control and the header's first item, the
/// same 12 px the header uses as its plain left padding.
const CONTROLS_GAP: f32 = 12.;
/// Never shorter than the 28 px icon buttons the headers hold.
const MIN_HEIGHT: f32 = 28.;

/// A transparent title bar whose window controls AppKit places itself.
/// `traffic_light_position: None` is what keeps GPUI from moving them.
pub fn titlebar_options() -> TitlebarOptions {
    TitlebarOptions {
        title: None,
        appears_transparent: true,
        traffic_light_position: None,
    }
}

/// Height of a header that sits in the title bar band, so its items share
/// the window controls' center line.
pub fn header_height(window: &Window) -> Pixels {
    match native_titlebar::titlebar(window) {
        Some(bar) => px(bar.height.max(MIN_HEIGHT)),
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
