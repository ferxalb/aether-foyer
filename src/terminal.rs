//! The terminal core, free of GPUI: a real system PTY (`portable-pty`) feeding the
//! `alacritty_terminal` VT state machine. Foyer owns no escape-sequence parser; this module
//! only wires bytes in, bytes out, resize and process lifecycle.
//!
//! Threads: one reader per session (PTY -> VT grid) and one waiter (child exit status).
//! Both wake the UI through an `async_channel`, so an idle session costs nothing: there are
//! no timers and no polling anywhere.

use std::{
    io::{Read, Write},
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

/// Bytes for the child. Sending never blocks: a dedicated thread owns the PTY writer, so a
/// stalled child (full input buffer) can freeze neither the UI nor the reader thread that
/// answers its terminal queries.
type SharedWriter = Sender<Vec<u8>>;

/// Receives what the VT engine wants to tell the host. Answers to terminal queries
/// (device attributes, cursor position, ...) go straight back into the PTY.
#[derive(Clone)]
pub struct Proxy {
    tx: Sender<Msg>,
    writer: SharedWriter,
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        let msg = match event {
            Event::PtyWrite(text) => {
                write_all(&self.writer, text.as_bytes());
                return;
            }
            Event::Title(t) => Msg::Title(Some(t)),
            Event::ResetTitle => Msg::Title(None),
            Event::Bell => Msg::Bell,
            Event::ClipboardStore(_, text) => Msg::ClipboardStore(text),
            Event::ColorRequest(i, f) => Msg::ColorRequest(i, f),
            Event::TextAreaSizeRequest(f) => Msg::SizeRequest(f),
            _ => return,
        };
        self.tx.send_blocking(msg).ok();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn write_all(writer: &SharedWriter, bytes: &[u8]) {
    // A closed channel means the child is gone; the waiter thread reports that.
    writer.try_send(bytes.to_vec()).ok();
}

fn spawn_writer(mut w: Box<dyn Write + Send>) -> Result<SharedWriter, String> {
    let (tx, rx) = async_channel::unbounded::<Vec<u8>>();
    std::thread::Builder::new()
        .name("foyer-pty-write".into())
        .spawn(move || {
            while let Ok(bytes) = rx.recv_blocking() {
                if w.write_all(&bytes).and_then(|_| w.flush()).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

/// One running process behind one VT grid.
pub struct Core {
    term: Arc<Mutex<Term<Proxy>>>,
    writer: SharedWriter,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    dirty: Arc<AtomicBool>,
    exit: Arc<Mutex<Option<Exit>>>,
    /// (cols, rows, cell width px, cell height px)
    size: Mutex<(u16, u16, u16, u16)>,
    pub pid: Option<u32>,
    metrics: Option<Arc<Mutex<metrics::Metrics>>>,
}

impl Core {
    pub fn spawn(spec: &SpawnSpec) -> Result<(Arc<Core>, Receiver<Msg>), String> {
        let (cols, rows) = (spec.cols.max(2), spec.rows.max(1));
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("could not open a terminal device: {e}"))?;

        let mut cmd = CommandBuilder::new(&spec.program);
        cmd.args(&spec.args);
        cmd.cwd(&spec.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "AETHER Foyer");
        cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        if std::env::var_os("LANG").is_none() && std::env::var_os("LC_ALL").is_none() {
            // Apps started from Finder carry no locale; without one most CLIs fall back to ASCII.
            cmd.env("LANG", "en_US.UTF-8");
        }
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }

        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("could not start {}: {e}", spec.program.display()))?;
        // The child holds the only slave end now; dropping ours lets EOF reach the reader.
        drop(pair.slave);
        let killer = child.clone_killer();
        let pid = child.process_id();
        let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer: SharedWriter =
            spawn_writer(pair.master.take_writer().map_err(|e| e.to_string())?)?;

        let (tx, rx) = async_channel::unbounded();
        let proxy = Proxy {
            tx: tx.clone(),
            writer: writer.clone(),
        };
        let config = TermConfig {
            scrolling_history: SCROLLBACK,
            ..TermConfig::default()
        };
        let term = Arc::new(Mutex::new(Term::new(
            config,
            &Size {
                cols: cols as usize,
                rows: rows as usize,
            },
            proxy,
        )));
        let dirty = Arc::new(AtomicBool::new(false));
        let exit = Arc::new(Mutex::new(None));

        let metrics = std::env::var_os("AETHER_TERMINAL_TIMING")
            .map(|_| Arc::new(Mutex::new(metrics::Metrics::default())));
        {
            let metrics = metrics.clone();
            let (term, tx, dirty) = (term.clone(), tx.clone(), dirty.clone());
            std::thread::Builder::new()
                .name("foyer-pty-read".into())
                .spawn(move || read_loop(reader, term, tx, dirty, metrics))
                .map_err(|e| e.to_string())?;
        }
        {
            let (exit, tx) = (exit.clone(), tx);
            std::thread::Builder::new()
                .name("foyer-pty-wait".into())
                .spawn(move || {
                    let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
                    let status = Exit { code };
                    *lock(&exit) = Some(status);
                    tx.send_blocking(Msg::Exited(status)).ok();
                })
                .map_err(|e| e.to_string())?;
        }

        let core = Core {
            term,
            writer,
            master: Mutex::new(pair.master),
            killer: Mutex::new(killer),
            dirty,
            exit,
            size: Mutex::new((cols, rows, 0, 0)),
            pid,
            metrics,
        };
        Ok((Arc::new(core), rx))
    }

    /// Runs `f` with the VT state locked. Keep it short: the reader thread waits on it.
    pub fn with_term<R>(&self, f: impl FnOnce(&mut Term<Proxy>) -> R) -> R {
        f(&mut lock(&self.term))
    }

    pub fn write(&self, bytes: &[u8]) {
        write_all(&self.writer, bytes);
    }

    pub fn exit(&self) -> Option<Exit> {
        *lock(&self.exit)
    }

    /// Clears the "output pending" flag. The view calls this when it paints, which re-arms
    /// the next wakeup; a session that is not painted therefore never wakes the UI again.
    pub fn take_dirty(&self) {
        self.dirty.store(false, Ordering::Release);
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
    }
}

fn read_loop(
    mut reader: Box<dyn Read + Send>,
    term: Arc<Mutex<Term<Proxy>>>,
    tx: Sender<Msg>,
    dirty: Arc<AtomicBool>,
    metrics: Option<Arc<Mutex<metrics::Metrics>>>,
) {
    let mut parser: Processor = Processor::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                {
                    let mut term = lock(&term);
                    if let Some(metrics) = &metrics {
                        lock(metrics).output(n);
                    }
                    parser.advance(&mut *term, &buf[..n]);
                }
                if !dirty.swap(true, Ordering::AcqRel) && tx.send_blocking(Msg::Wakeup).is_err() {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // EIO is how a PTY reports that the child side closed.
            Err(_) => break,
        }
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
