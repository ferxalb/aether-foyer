//! One-shot entrances for surfaces that appear rarely or occasionally (empty
//! state, a newly added row). Never for keyboard-driven or high-frequency
//! surfaces. GPUI skips to the end state when the system asks for reduced motion.
use gpui_kit::{Animation, AnimationExt as _, IntoElement as _, Styled, ease_out_quint, px};
use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};

thread_local! {
    /// When each entrance first rendered. Element state is lost whenever the tree
    /// is re-parented (e.g. the sidebar collapsing), which would replay the motion;
    /// remembering the start here makes each entrance play once per real event.
    static STARTED: RefCell<HashMap<(&'static str, usize), Instant>> = RefCell::default();
}

/// True only while the entrance for `key` is still within its first `ms`.
/// Skipped in tests so wall-clock entrance animations never shift bounds or
/// remount child subtrees mid-click under CI load.
fn live(key: (&'static str, usize), ms: u64) -> bool {
    if cfg!(test) {
        return false;
    }
    STARTED.with(|s| {
        let at = *s.borrow_mut().entry(key).or_insert_with(Instant::now);
        at.elapsed() < Duration::from_millis(ms)
    })
}

/// Call when the surface goes away for real, so the next appearance animates.
pub fn forget(name: &'static str) {
    STARTED.with(|s| s.borrow_mut().retain(|(n, _), _| *n != name));
}

const RISE_MS: u64 = 200;
const RISE_PX: f32 = 6.;
const FADE_MS: u64 = 140;

/// Fade plus a short rise. `delay_ms` staggers siblings (use 0, 40, 80).
pub fn enter_up<E: Styled + gpui_kit::IntoElement + 'static>(
    el: E,
    key: (&'static str, usize),
    delay_ms: u64,
) -> gpui_kit::AnyElement {
    if !live(key, RISE_MS + delay_ms + 60) {
        return el.into_any_element();
    }
    let id = gpui_kit::ElementId::from(key);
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
    .into_any_element()
}

/// Opacity-only entrance for list rows: no travel, so the list never shifts.
pub fn fade_in<E: Styled + gpui_kit::IntoElement + 'static>(
    el: E,
    key: (&'static str, usize),
) -> gpui_kit::AnyElement {
    if !live(key, FADE_MS + 60) {
        return el.into_any_element();
    }
    el.with_animation(
        gpui_kit::ElementId::from(key),
        Animation::new(Duration::from_millis(FADE_MS)).with_easing(ease_out_quint()),
        |el, t| el.opacity(t),
    )
    .into_any_element()
}
