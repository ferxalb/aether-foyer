//! Opt-in presentation counters (`AETHER_UI_TIMING=1`, development only). Off by default: every
//! counter is a single relaxed load of a cached flag, nothing is timed, and no timer or frame
//! request is ever created. When on, each work-surface frame prints one line to stderr with the
//! CPU time from the surface's render to its last paint callback, the rows materialized and
//! the presentation records rebuilt. That time excludes GPU submission and presentation.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

static FORCED: AtomicBool = AtomicBool::new(false);

/// What is counted. Counters are per thread: the UI thread, and in tests each test's own.
#[derive(Clone, Copy)]
pub enum Counter {
    /// Rows the list asked the surface to render (materialized elements).
    RowsRendered,
    /// Presentation rows derived again from the session (incremental invalidation work).
    RowsDerived,
    /// Session records read by the presentation (each is read once).
    RecordsRead,
    /// Markdown bytes parsed for the presentation.
    MarkdownBytes,
    SurfaceRenders,
}

thread_local! {
    static COUNTS: Cell<[u64; 5]> = const { Cell::new([0; 5]) };
    static FRAME_START: Cell<Option<Instant>> = const { Cell::new(None) };
    static FRAMES: Cell<u64> = const { Cell::new(0) };
}

pub fn on() -> bool {
    static ENV: OnceLock<bool> = OnceLock::new();
    FORCED.load(Relaxed) || *ENV.get_or_init(|| std::env::var_os("AETHER_UI_TIMING").is_some())
}

/// Counting for tests, without the environment variable.
#[cfg(test)]
pub fn force_on() {
    FORCED.store(true, Relaxed);
}

pub fn add(counter: Counter, n: u64) {
    if on() {
        COUNTS.with(|c| {
            let mut all = c.get();
            all[counter as usize] += n;
            c.set(all);
        });
    }
}

/// Reads and resets a counter.
pub fn take(counter: Counter) -> u64 {
    COUNTS.with(|c| {
        let mut all = c.get();
        let n = std::mem::take(&mut all[counter as usize]);
        c.set(all);
        n
    })
}

pub fn frame_started() {
    if on() {
        add(Counter::SurfaceRenders, 1);
        FRAME_START.with(|s| s.set(Some(Instant::now())));
    }
}

/// Called from the surface's last paint callback.
pub fn frame_painted() {
    if !on() || cfg!(test) {
        return;
    }
    let Some(start) = FRAME_START.with(|s| s.take()) else {
        return;
    };
    let n = FRAMES.with(|f| {
        f.set(f.get() + 1);
        f.get()
    });
    eprintln!(
        "ui-frame n={n} prep_us={} rows_rendered={} rows_derived={} records_read={} markdown_bytes={}",
        start.elapsed().as_micros(),
        take(Counter::RowsRendered),
        take(Counter::RowsDerived),
        take(Counter::RecordsRead),
        take(Counter::MarkdownBytes),
    );
}
