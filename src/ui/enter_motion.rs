//! One-shot entrances for surfaces that appear rarely or occasionally (empty
//! state, a newly added row). Never for keyboard-driven or high-frequency
//! surfaces. GPUI skips to the end state when the system asks for reduced motion.
use gpui_kit::{Animation, AnimationExt as _, Styled, ease_out_quint, px};
use std::time::Duration;

const RISE_MS: u64 = 200;
const RISE_PX: f32 = 6.;
const FADE_MS: u64 = 140;

/// Fade plus a short rise. `delay_ms` staggers siblings (use 0, 40, 80).
pub fn enter_up<E: Styled + gpui_kit::IntoElement + 'static>(
    el: E,
    id: impl Into<gpui_kit::ElementId>,
    delay_ms: u64,
) -> impl gpui_kit::IntoElement {
    let total = (RISE_MS + delay_ms) as f32;
    let ease = ease_out_quint();
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(RISE_MS + delay_ms)),
        move |el, t| {
            let local = ((t * total - delay_ms as f32) / RISE_MS as f32).clamp(0., 1.);
            let e = ease(local);
            el.opacity(e).top(px((1. - e) * RISE_PX))
        },
    )
}

/// Opacity-only entrance for list rows: no travel, so the list never shifts.
pub fn fade_in<E: Styled + gpui_kit::IntoElement + 'static>(
    el: E,
    id: impl Into<gpui_kit::ElementId>,
) -> impl gpui_kit::IntoElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(FADE_MS)).with_easing(ease_out_quint()),
        |el, t| el.opacity(t),
    )
}
