//! How a trigger-anchored menu panel arrives: a fade plus a short slide out of
//! the trigger. GPUI has no per-element scale transform, so this is the
//! transform-origin-at-the-trigger effect expressed as an offset toward it.
use gpui_kit::{Animation, AnimationExt as _, Styled, ease_out_quint, px};
use std::time::Duration;

/// Dropdown range from the animation guide: 150–250 ms. Tens of opens a day.
const OPEN: Duration = Duration::from_millis(160);
/// How far the panel starts from its resting place, toward the trigger.
const TRAVEL: f32 = 6.;

/// Wraps a panel so it eases in. `generation` must change on every open: a
/// finished one-shot animation keeps its state under the same id and would not
/// replay. GPUI skips to the end state when the system asks for reduced motion.
pub fn open_in<E: Styled + gpui_kit::IntoElement + 'static>(
    panel: E,
    id: impl Into<gpui_kit::ElementId>,
) -> impl gpui_kit::IntoElement {
    panel.with_animation(
        id,
        Animation::new(OPEN).with_easing(ease_out_quint()),
        |panel, t| panel.opacity(t).top(px(-(1. - t) * TRAVEL)),
    )
}
