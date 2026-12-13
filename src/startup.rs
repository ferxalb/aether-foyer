//! Opt-in launch timeline. With `AETHER_TIMING=1`, [`mark`] prints the time since `main`
//! started; otherwise it is one cached boolean check. No threads, no timers.

use std::sync::OnceLock;
use std::time::Instant;

pub static START: OnceLock<Instant> = OnceLock::new();

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("AETHER_TIMING").is_some())
}

/// Records the start of the run (call once, first thing in `main`).
pub fn begin() {
    START.get_or_init(Instant::now);
}

pub fn mark(label: &str) {
    if !enabled() {
        return;
    }
    if let Some(start) = START.get() {
        eprintln!(
            "startup {:>8.2} ms  {label}",
            start.elapsed().as_secs_f64() * 1e3
        );
    }
}
