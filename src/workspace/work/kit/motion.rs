//! The work surface's motion vocabulary: one critically damped spring (no overshoot) through
//! GPUI's own analytic spring and animation element. An animation runs once, stops requesting
//! frames when it settles, and is static under the platform's Reduced Motion setting (GPUI's
//! animation element reads `App::reduce_motion`). Only controls that appear move; streamed text,
//! output lines and history never animate.

use gpui_kit::{Animation, SpringConfig, sampled_easing};

/// Critically damped: ζ = c / (2√(km)) = 1. ω₀ = 40 rad/s: settles to within 0.001 in about 0.23 s.
const SETTLE: SpringConfig = SpringConfig::new(1600., 80., 1.);

/// A control coming into view.
pub(in super::super) fn appear() -> Animation {
    let (duration, easing) = sampled_easing(SETTLE, 0.001);
    Animation::new(duration).with_easing(easing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spring_is_critically_damped_and_brief() {
        let (_, zeta) = SETTLE.canonical();
        assert!((zeta - 1.).abs() < 1e-4);
        let (duration, easing) = sampled_easing(SETTLE, 0.001);
        assert!(duration.as_secs_f32() < 0.35, "{duration:?}");
        let samples: Vec<f32> = (0..=20).map(|i| easing(i as f32 / 20.)).collect();
        assert!(samples.windows(2).all(|w| w[1] >= w[0] - 1e-6), "no overshoot or bounce");
        assert_eq!(easing(1.), 1.);
    }
}
