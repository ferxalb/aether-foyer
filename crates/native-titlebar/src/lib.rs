//! Native macOS title bar geometry, read from AppKit instead of assumed.
//!
//! The app keeps the system's own title bar: no toolbar, and the window
//! controls (close, minimize, zoom) stay where AppKit puts them. Apple sizes a
//! title-bar-only window's corner radius to wrap those controls, so leaving
//! them in place is what makes the corners look native on every macOS
//! version. The app then lays its own header out from these measurements.
//!
//! This is the only place in the app that needs `unsafe`: turning the raw
//! `NSView` pointer GPUI reports into a reference. Everything else uses the
//! safe `objc2-app-kit` API.

use raw_window_handle::HasWindowHandle;

/// The title bar band of a window, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Titlebar {
    /// Height of the band AppKit reserves at the top of the window: the
    /// distance from the top edge to the top of `contentLayoutRect`.
    pub height: f32,
    /// Distance from the window's left edge to the right edge of the zoom
    /// button, the last of the window controls.
    pub controls_end: f32,
}

/// Reads the title bar of `window`. `None` off macOS, for windows without a
/// native view (tests), in full screen (the band is hidden) and when AppKit
/// reports no title bar.
pub fn titlebar(window: &impl HasWindowHandle) -> Option<Titlebar> {
    let handle = window.window_handle().ok()?;
    imp::titlebar(handle.as_raw())
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Titlebar;
    use objc2_app_kit::{NSView, NSWindowButton, NSWindowStyleMask};
    use raw_window_handle::RawWindowHandle;

    pub(super) fn titlebar(raw: RawWindowHandle) -> Option<Titlebar> {
        let RawWindowHandle::AppKit(appkit) = raw else {
            return None;
        };
        // SAFETY: GPUI's AppKit handle points to its live content `NSView`,
        // borrowed for as long as the `Window` it came from; this is called
        // from that window's render on the main thread.
        let view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
        let window = view.window()?;
        if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
            return None;
        }
        let top = window.contentView()?.bounds().size.height;
        let layout = window.contentLayoutRect();
        let height = top - (layout.origin.y + layout.size.height);
        let zoom = window.standardWindowButton(NSWindowButton::ZoomButton)?;
        let zoom_frame = zoom.convertRect_toView(zoom.bounds(), None);
        let controls_end = zoom_frame.origin.x + zoom_frame.size.width;
        (height > 0.0 && controls_end > 0.0).then_some(Titlebar {
            height: height as f32,
            controls_end: controls_end as f32,
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::Titlebar;
    use raw_window_handle::RawWindowHandle;

    pub(super) fn titlebar(_raw: RawWindowHandle) -> Option<Titlebar> {
        None
    }
}
