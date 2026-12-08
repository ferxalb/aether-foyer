//! The five light patterns. Each is a brightness field over the element: `u` and `v` run from
//! 0 to 1 from the bottom-left corner, the size is in CSS pixels, `t` is the clock in seconds.
//! Ported from the GLSL fields of the effect; the arithmetic is kept line for line.

use super::Pattern;
use super::noise::{fbm, ss};

/// The element's size in CSS pixels and the clock reading of the frame.
#[derive(Clone, Copy)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    pub t: f32,
}

pub fn eval(pattern: Pattern, u: f32, v: f32, f: &Frame) -> f32 {
    let (px, py) = (u * f.w, v * f.h);
    match pattern {
        Pattern::Horizon => horizon(u, px, py, f),
        Pattern::Glow => glow(px, py, f),
        Pattern::Aurora => aurora(v, px, py, f.t),
        Pattern::Waves => waves(v, u * f.w / 32., v * f.h / 32., f.t),
        Pattern::Clouds => clouds(px, py, f.t),
    }
}

/// A low sun on the bottom edge, with haze bands that drift up through it.
fn horizon(u: f32, px: f32, py: f32, f: &Frame) -> f32 {
    let t = f.t;
    let r = (f.w * 0.42).min(f.h * 0.8).max(90.);
    let dx = (px - 0.5 * f.w) / (1.25 * r);
    let dy = (py + 0.15 * r) / r;
    let wobble = fbm(dy.atan2(dx) * 1.8, t * 0.04) - 0.5;
    let rim = dx.hypot(dy) * (1. + 0.14 * wobble);
    let sun = (-3.4 * (rim - 0.42).max(0.)).exp() * 0.78;
    let h = py / r;
    let drift = (fbm(px / 320., t * 0.03) - 0.5) * 2.4;
    let band = 0.5 + 0.5 * ((1. + 7. * h).ln() * 8. - t * 0.45 + drift).sin();
    let haze = ss(0.25, 0.95, band) * (-1.9 * h).exp() * 0.5;
    let ground = (-py / 22.).exp() * 0.32;
    let sides = ss(0., 0.2, u) * ss(1., 0.8, u);
    (sun * (1. + haze) + haze * 0.35 + ground) * sides * (1. + 0.04 * (t * 0.4).sin())
}

/// A soft orb in the middle that breathes and wanders a little.
fn glow(px: f32, py: f32, f: &Frame) -> f32 {
    let t = f.t;
    let cx = 0.5 * f.w + (t * 0.21).sin() * 0.05 * f.w;
    let cy = 0.5 * f.h + (t * 0.17).cos() * 0.05 * f.h;
    let r = 0.5 * f.w.min(f.h);
    let d = (px - cx).hypot(py - cy) / r;
    let n = fbm(px / 170. + t * 0.05, py / 170. - t * 0.04);
    (-1.7 * d * d).exp() * (0.75 + 0.45 * n) + 0.12 * n * (-d).exp()
}

/// Curtains of light that hang from the top and sway.
fn aurora(v: f32, px: f32, py: f32, t: f32) -> f32 {
    let sway = fbm(px / 600., t * 0.05);
    let d = v - (0.45 + 0.35 * (sway - 0.5));
    let curtain = if d > 0. {
        (-d * 4.).exp()
    } else {
        (d * 22.).exp()
    };
    let rays = fbm(px / 70. + sway * 6., py / 900. - t * 0.08);
    let shimmer = fbm(px / 40. - t * 0.05, 3.);
    curtain * (0.25 + 0.75 * ss(0.3, 0.75, rays)) * (0.6 + 0.5 * shimmer)
}

/// Slow diagonal swells, like dunes or contour lines.
fn waves(v: f32, qx: f32, qy: f32, t: f32) -> f32 {
    let warp = fbm(qx * 0.09 + t * 0.035, qy * 0.09 + t * 0.02);
    let s = 0.5 + 0.5 * (qx * 0.9 + qy * 0.6 + warp * 5. - t * 0.4).sin();
    let crest = s * s * s * s;
    crest * (0.5 + 0.5 * v) + 0.12 * warp
}

/// Drifting clouds that fill the whole area evenly.
fn clouds(px: f32, py: f32, t: f32) -> f32 {
    let n = fbm(px / 210. + t * 0.03, py / 210. + t * 0.012);
    let m = fbm(px / 80. - t * 0.02, py / 80.);
    ss(0.28, 0.78, n) * (0.7 + 0.5 * m)
}
