//! The terminal core, free of GPUI: a real system PTY (`portable-pty`) feeding the
//! `alacritty_terminal` VT state machine. Foyer owns no escape-sequence parser; this module
//! only wires bytes in, bytes out, resize and process lifecycle.
//!
//! Threads: one reader per session (PTY -> VT grid), one writer (bounded input queue, see
//! `writer`) and one waiter (child exit status). The reader and waiter wake the UI through an
//! `async_channel`, so an idle session costs nothing: there are no timers and no polling.
//!
//! Layout: this file holds the types and `Core`'s methods; `spawn` starts a session, `reader`
//! is the output path, `writer` the input path, `search` Find, `commands` what to run.

use std::{
    io::Read,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::Dimensions,
    term::Config as TermConfig,
    vte::ansi::{Processor, Rgb},
};
use async_channel::{Receiver, Sender};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

#[path = "terminal/metrics.rs"]
mod metrics;
#[path = "terminal/reader.rs"]
mod reader;
#[path = "terminal/spawn.rs"]
mod spawn;
#[path = "terminal/writer.rs"]
mod writer;
pub use reader::Proxy;
use writer::Writer;

pub const SCROLLBACK: usize = 10_000;

/// One occurrence of a search query in the grid or its scrollback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    /// Grid line: 0 is the top of the live screen, history is negative.
    pub line: i32,
    pub col: usize,
    /// Width in cells.
    pub cells: usize,
}

/// Matches found at most; a query this common is not a search any more.
pub const MAX_MATCHES: usize = 5_000;

/// What to run and where.
#[derive(Clone, Debug)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    pub code: u32,
}

/// Events for the UI. `Wakeup` is coalesced: at most one is outstanding until the view
/// paints (see [`Core::take_dirty`]).
#[derive(Clone)]
pub enum Msg {
    Wakeup,
    /// `None` resets to the default title.
    Title(Option<String>),
    Bell,
    ClipboardStore(String),
    ColorRequest(usize, Arc<dyn Fn(Rgb) -> String + Send + Sync>),
    SizeRequest(Arc<dyn Fn(WindowSize) -> String + Send + Sync>),
    Exited(Exit),
}

struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// One running process behind one VT grid.
pub struct Core {
    term: Arc<Mutex<Term<Proxy>>>,
    writer: Writer,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    dirty: Arc<AtomicBool>,
    /// A bell is pending for the UI; re-armed with `dirty` (see [`Proxy`]).
    bell: Arc<AtomicBool>,
    exit: Arc<Mutex<Option<Exit>>>,
    /// (cols, rows, cell width px, cell height px)
    size: Mutex<(u16, u16, u16, u16)>,
    pub pid: Option<u32>,
    metrics: Option<Arc<Mutex<metrics::Metrics>>>,
}

impl Core {
    /// Runs `f` with the VT state locked. Keep it short: the reader thread waits on it.
    pub fn with_term<R>(&self, f: impl FnOnce(&mut Term<Proxy>) -> R) -> R {
        f(&mut lock(&self.term))
    }

    /// Queues input for the child without ever blocking. `false` means the bytes were dropped
    /// because the child is not reading and the bounded queue is full (see `writer`).
    pub fn write(&self, bytes: &[u8]) -> bool {
        let ok = self.writer.send(bytes);
        if !ok {
            eprintln!("foyer: dropped {} input bytes: the program is not reading its input", bytes.len());
        }
        ok
    }

    /// Input accepted but not yet delivered to the child.
    #[cfg(test)]
    pub fn pending_input(&self) -> usize {
        self.writer.pending()
    }

    pub fn exit(&self) -> Option<Exit> {
        *lock(&self.exit)
    }

    /// Clears the "output pending" flag. The view calls this when it paints, which re-arms
    /// the next wakeup; a session that is not painted therefore never wakes the UI again.
    pub fn take_dirty(&self) {
        self.dirty.store(false, Ordering::Release);
        self.bell.store(false, Ordering::Release);
    }

    pub fn size(&self) -> (u16, u16, u16, u16) {
        *lock(&self.size)
    }

    /// Applies a new grid size to the PTY (SIGWINCH for the child) and the VT state.
    pub fn resize(&self, cols: u16, rows: u16, cell_w: u16, cell_h: u16) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        {
            let mut s = lock(&self.size);
            if *s == (cols, rows, cell_w, cell_h) {
                return;
            }
            *s = (cols, rows, cell_w, cell_h);
        }
        lock(&self.master)
            .resize(PtySize {
                rows,
                cols,
                pixel_width: cols.saturating_mul(cell_w),
                pixel_height: rows.saturating_mul(cell_h),
            })
            .ok();
        self.with_term(|t| {
            t.resize(Size {
                cols: cols as usize,
                rows: rows as usize,
            })
        });
    }

    /// Asks the process to hang up (SIGHUP). Idempotent.
    pub fn kill(&self) {
        if self.exit().is_none() {
            lock(&self.killer).kill().ok();
        }
    }

    /// Everything on the grid and in scrollback as plain text.
    #[cfg(test)]
    pub fn text(&self) -> String {
        use alacritty_terminal::index::{Column, Point};
        self.with_term(|t| {
            let start = Point::new(t.topmost_line(), Column(0));
            let end = Point::new(t.bottommost_line(), t.last_column());
            t.bounds_to_string(start, end)
        })
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.kill();
        self.writer.close();
    }
}

#[path = "terminal/commands.rs"]
mod commands;
#[path = "terminal/search.rs"]
mod search;
pub use commands::*;
#[cfg(test)]
#[path = "terminal/tests.rs"]
mod tests;
