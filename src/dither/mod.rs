//! Ambient dither: a Bayer-dithered light field drawn behind quiet surfaces. The patterns and
//! the two-pass method come from the dither component of the web dashboard; this is a CPU port
//! (no GPUI, no shaders) that renders a still picture once per size and colour, which the UI
//! paints as a single image. Nothing animates, so an idle window costs nothing.
//!
//! Preferences are process-wide, like the sandbox switches: the settings page and the work
//! surface both read them, and the configuration file persists them (`dither`, `dither_pattern`).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

mod bayer;
mod field;
mod noise;
mod raster;
#[cfg(test)]
mod tests;

pub use raster::render;

/// A built-in light pattern: dots in one colour over whatever is behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Horizon,
    Glow,
    Aurora,
    Waves,
    Clouds,
}

impl Pattern {
    pub const ALL: [Pattern; 5] = [
        Pattern::Horizon,
        Pattern::Glow,
        Pattern::Aurora,
        Pattern::Waves,
        Pattern::Clouds,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Pattern::Horizon => "horizon",
            Pattern::Glow => "glow",
            Pattern::Aurora => "aurora",
            Pattern::Waves => "waves",
            Pattern::Clouds => "clouds",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Pattern::Horizon => "Horizon",
            Pattern::Glow => "Glow",
            Pattern::Aurora => "Aurora",
            Pattern::Waves => "Waves",
            Pattern::Clouds => "Clouds",
        }
    }

    pub fn from_key(key: &str) -> Option<Pattern> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    fn index(self) -> u8 {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0) as u8
    }
}

/// What one picture needs. Sizes are device pixels; `scale` is device pixels per CSS pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub pattern: Pattern,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    /// Device pixels per dot.
    pub dot: u32,
    /// Bayer matrix size: 2, 4 or 8.
    pub matrix: u32,
    pub intensity: f32,
    /// Opacity of the brightest dot, 0 to 1. The effect is a texture, so this stays low.
    pub strength: f32,
    /// 0 to 1: how much the picture is weighted towards the bottom edge, so the top (where the
    /// text usually is) stays quiet. 0 leaves it even.
    pub bias: f32,
    pub rgb: [u8; 3],
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static PATTERN: AtomicU8 = AtomicU8::new(0);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Serialises the tests that change this process-wide switch: tests run in parallel in one
/// process, so without it one test's setting leaks into another's.
#[cfg(test)]
pub fn switch_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn pattern() -> Pattern {
    Pattern::ALL[usize::from(PATTERN.load(Ordering::Relaxed)) % Pattern::ALL.len()]
}

pub fn set_pattern(pattern: Pattern) {
    PATTERN.store(pattern.index(), Ordering::Relaxed);
}

/// Applies the saved preferences; an unknown pattern key keeps the current one.
pub fn apply(enabled: bool, pattern_key: &str) {
    set_enabled(enabled);
    if let Some(pattern) = Pattern::from_key(pattern_key) {
        set_pattern(pattern);
    }
}
