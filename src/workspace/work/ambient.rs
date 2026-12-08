//! The ambient dither behind an empty session (Settings › Appearance): a fine, faint texture
//! over the whole work surface, so the page feels lit without competing with the text on it.
//!
//! The picture is a still PNG rendered on the background executor once per window size
//! (rounded up to 128 px), pattern and theme, at one image pixel per logical pixel and painted
//! 1:1, never scaled, so the dots stay crisp. It is anchored to the bottom-left of the surface,
//! so the pattern's horizon sits on the composer. No timers, no per-frame work, and a session
//! with steps never shows it.

use std::sync::Arc;

use gpui_kit::{
    AnyElement, Background, Context, Div, Image, ImageFormat, IntoElement as _, ObjectFit,
    ParentElement as _, Rgba, Styled as _, StyledImage as _, Window, div, img, linear_color_stop,
    linear_gradient, px,
};

use super::WorkSurface;
use crate::dither::{self, Params};
use crate::ui::theme::UiTheme;

/// Sizes are rounded up to this, so dragging a window edge renders a few pictures, not one per
/// pixel.
const STEP: f32 = 128.;
const MAX_WIDTH: f32 = 2560.;
const MAX_HEIGHT: f32 = 1600.;
/// One dot per image pixel: a fine grain rather than a coarse mosaic.
const DOT: u32 = 1;
const INTENSITY: f32 = 0.55;
/// Opacity of the brightest dot. Dots are tinted with the theme's ink and stay well below the
/// muted text color, so a label over the brightest area is still easy to read.
const STRENGTH_ON_DARK: f32 = 0.26;
const STRENGTH_ON_LIGHT: f32 = 0.18;

/// How far the page color fades in over the top and side edges, in logical pixels.
const FADE_TOP: f32 = 240.;
const FADE_SIDE: f32 = 200.;

/// A strip that is the page color at its edge and clear by the far side; `angle` is the CSS
/// direction of the fade (180 downwards, 90 to the right, 270 to the left).
fn fade(strip: Div, angle: f32, page: Rgba) -> Div {
    let gradient: Background = linear_gradient(
        angle,
        linear_color_stop(page, 0.),
        linear_color_stop(page.opacity(0.), 1.),
    );
    strip.absolute().bg(gradient)
}

#[derive(Default)]
pub(super) struct Ambient {
    /// The picture on screen and what it was made from.
    shown: Option<(Params, Arc<Image>)>,
    /// What is rendering now; a repeated request is ignored until it lands.
    pending: Option<Params>,
}

fn bucket(css: f32, max: f32) -> f32 {
    ((css / STEP).ceil() * STEP).clamp(STEP, max)
}

/// What the picture should be for this window and theme.
fn wanted(theme: &UiTheme, window: &Window) -> Params {
    let size = window.viewport_size();
    let ink = theme.colors.primary;
    let byte = |c: f32| (c.clamp(0., 1.) * 255.).round() as u8;
    // Light ink means a dark theme.
    let dark = 0.299 * ink.r + 0.587 * ink.g + 0.114 * ink.b > 0.5;
    Params {
        pattern: dither::pattern(),
        width: bucket(f32::from(size.width), MAX_WIDTH) as u32,
        height: bucket(f32::from(size.height), MAX_HEIGHT) as u32,
        scale: 1.,
        dot: DOT,
        matrix: 8,
        intensity: INTENSITY,
        strength: if dark {
            STRENGTH_ON_DARK
        } else {
            STRENGTH_ON_LIGHT
        },
        rgb: [byte(ink.r), byte(ink.g), byte(ink.b)],
    }
}

impl WorkSurface {
    /// The dither layer for an empty session, or `None` while it is off or still rendering. It
    /// fills the (positioned) work surface and is the first child, so everything draws over it.
    pub(super) fn ambient_layer(
        &mut self,
        theme: &UiTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !dither::enabled() {
            // Free the picture while the setting is off.
            self.ambient = Ambient::default();
            return None;
        }
        let want = wanted(theme, window);
        let current = self.ambient.shown.as_ref().is_some_and(|(p, _)| *p == want);
        if !current && self.ambient.pending.as_ref() != Some(&want) {
            self.ambient.pending = Some(want.clone());
            self.render_ambient(want, cx);
        }
        let (params, image) = self.ambient.shown.as_ref()?;
        // `None` paints the picture at its own size from its origin, which is the point: one
        // image pixel per logical pixel. The layer clips what the pane does not need.
        let picture = img(image.clone())
            .absolute()
            .left_0()
            .bottom_0()
            .w(px(params.width as f32))
            .h(px(params.height as f32))
            .object_fit(ObjectFit::None);
        // The picture is cropped to the pane, so its own edges would show as hard lines. The
        // page background fades in over the top and the sides instead; the bottom is the
        // window's own edge.
        let page = theme.colors.background;
        Some(
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .child(picture)
                .child(fade(
                    div().top_0().left_0().right_0().h(px(FADE_TOP)),
                    180.,
                    page,
                ))
                .child(fade(
                    div().top_0().bottom_0().left_0().w(px(FADE_SIDE)),
                    90.,
                    page,
                ))
                .child(fade(
                    div().top_0().bottom_0().right_0().w(px(FADE_SIDE)),
                    270.,
                    page,
                ))
                .into_any_element(),
        )
    }

    fn render_ambient(&mut self, want: Params, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let params = want.clone();
            let png = cx
                .background_executor()
                .spawn(async move { dither::render_png(&params) })
                .await;
            this.update(cx, move |this, cx| {
                // A newer request (resize, pattern change) replaced this one: drop it.
                if this.ambient.pending.as_ref() == Some(&want) {
                    this.ambient.pending = None;
                    let image = Arc::new(Image::from_bytes(ImageFormat::Png, png));
                    this.ambient.shown = Some((want, image));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
impl Ambient {
    pub(super) fn is_ready(&self) -> bool {
        self.shown.is_some()
    }
}
