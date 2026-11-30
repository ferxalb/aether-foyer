//! The terminal core, free of GPUI: a real system PTY (`portable-pty`) feeding the
//! `alacritty_terminal` VT state machine. Foyer owns no escape-sequence parser; this module
//! only wires bytes in, bytes out, resize and process lifecycle.
//!
//! Threads: one reader per session (PTY -> VT grid) and one waiter (child exit status).
//! Both wake the UI through an `async_channel`, so an idle session costs nothing: there are
//! no timers and no polling anywhere.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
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

        {
            let (term, tx, dirty) = (term.clone(), tx.clone(), dirty.clone());
            std::thread::Builder::new()
                .name("foyer-pty-read".into())
                .spawn(move || read_loop(reader, term, tx, dirty))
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

    /// Finds `query` in scrollback and on screen, oldest first. Lower-case queries ignore case;
    /// a query with a capital letter is exact. Matches never span a wrapped line.
    pub fn search(&self, query: &str) -> Vec<Match> {
        use alacritty_terminal::{
            index::{Column, Line},
            term::cell::Flags,
        };
        if query.is_empty() {
            return Vec::new();
        }
        let exact = query.chars().any(char::is_uppercase);
        let fold = |c: char| {
            if exact {
                c
            } else {
                c.to_lowercase().next().unwrap_or(c)
            }
        };
        let needle: Vec<char> = query.chars().map(fold).collect();
        self.with_term(|t| {
            let mut out = Vec::new();
            let columns = t.columns();
            let (mut chars, mut at): (Vec<char>, Vec<(usize, usize)>) = (Vec::new(), Vec::new());
            for line in t.topmost_line().0..=t.bottommost_line().0 {
                chars.clear();
                at.clear();
                let row = &t.grid()[Line(line)];
                // Blank tails cannot start a match; keep `needle.len()` of them for queries
                // that end in spaces. Most history rows are mostly blank.
                let used = (0..columns)
                    .rev()
                    .find(|&c| !matches!(row[Column(c)].c, ' ' | '\0'))
                    .map_or(0, |c| c + 1);
                for col in 0..(used + needle.len()).min(columns) {
                    let cell = &row[Column(col)];
                    if cell
                        .flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                    {
                        continue;
                    }
                    let c = if cell.c == '\0' { ' ' } else { cell.c };
                    chars.push(fold(c));
                    at.push((
                        col,
                        if cell.flags.contains(Flags::WIDE_CHAR) {
                            2
                        } else {
                            1
                        },
                    ));
                }
                if chars.len() < needle.len() {
                    continue;
                }
                let mut i = 0;
                while i + needle.len() <= chars.len() {
                    if chars[i..i + needle.len()] == needle[..] {
                        let (start, _) = at[i];
                        let (last, width) = at[i + needle.len() - 1];
                        out.push(Match {
                            line,
                            col: start,
                            cells: last + width - start,
                        });
                        if out.len() >= MAX_MATCHES {
                            return out;
                        }
                        i += needle.len();
                    } else {
                        i += 1;
                    }
                }
            }
            out
        })
    }

    /// Scrolls the view so grid `line` is visible, centered when it has to move.
    pub fn reveal(&self, line: i32) {
        use alacritty_terminal::grid::Scroll;
        self.with_term(|t| {
            let rows = t.screen_lines() as i32;
            let offset = t.grid().display_offset() as i32;
            let shown = line + offset;
            if (0..rows).contains(&shown) {
                return;
            }
            let history = t.history_size() as i32;
            let want = (rows / 2 - line).clamp(0, history);
            t.scroll_display(Scroll::Delta(want - offset));
        });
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
) {
    let mut parser: Processor = Processor::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                parser.advance(&mut *lock(&term), &buf[..n]);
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

// ---- what to run ---------------------------------------------------------

/// The user's login shell, falling back to the platform default.
pub fn default_shell() -> PathBuf {
    std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.exists())
        .unwrap_or_else(|| {
            PathBuf::from(if cfg!(target_os = "macos") {
                "/bin/zsh"
            } else {
                "/bin/sh"
            })
        })
}

fn posix_like(shell: &Path) -> bool {
    matches!(
        shell.file_name().and_then(|n| n.to_str()),
        Some("zsh" | "bash" | "sh" | "dash" | "ksh")
    )
}

/// Program and arguments for an interactive login shell.
pub fn shell_command(shell: &Path) -> (PathBuf, Vec<String>) {
    (shell.to_path_buf(), vec!["-l".into()])
}

/// Program and arguments to run an agent CLI unmodified, `exec`'d by the user's login shell
/// so it sees the same `PATH`, node version managers and credentials helpers as it would in
/// a normal terminal (apps started from Finder get a bare environment). The binary replaces
/// the shell, so it owns the PTY directly. Shells with other syntax run the binary directly.
pub fn agent_command(shell: &Path, exe: &Path, args: &[String]) -> (PathBuf, Vec<String>) {
    if !posix_like(shell) {
        return (exe.to_path_buf(), args.to_vec());
    }
    let mut a: Vec<String> = ["-l", "-i", "-c", r#"exec "$0" "$@""#]
        .into_iter()
        .map(String::from)
        .collect();
    a.push(exe.to_string_lossy().into_owned());
    a.extend(args.iter().cloned());
    (shell.to_path_buf(), a)
}

/// Program and arguments to run a user-written command line through the login shell. The
/// line is the shell's to interpret (pipes, `&&`, quoting); nothing is rewritten or added.
pub fn custom_command(shell: &Path, line: &str) -> (PathBuf, Vec<String>) {
    let args = ["-l", "-i", "-c", line]
        .into_iter()
        .map(String::from)
        .collect();
    (shell.to_path_buf(), args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn spec(program: &str, args: &[&str]) -> SpawnSpec {
        SpawnSpec {
            program: program.into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            cols: 80,
            rows: 24,
        }
    }

    fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
        let start = Instant::now();
        while !f() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "timed out waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn output_reaches_the_grid_and_exit_status_is_reported() {
        let (core, rx) = Core::spawn(&spec(
            "/bin/sh",
            &["-c", "printf 'foyer-%s\\r\\n' ok; exit 7"],
        ))
        .unwrap();
        wait_until("exit", || core.exit().is_some());
        assert_eq!(core.exit(), Some(Exit { code: 7 }));
        wait_until("output", || core.text().contains("foyer-ok"));
        let mut saw_exit = false;
        while let Ok(m) = rx.try_recv() {
            saw_exit |= matches!(m, Msg::Exited(Exit { code: 7 }));
        }
        assert!(saw_exit);
    }

    #[test]
    fn input_round_trips_through_a_real_pty_and_resize_reaches_the_child() {
        let (core, _rx) = Core::spawn(&spec("/bin/sh", &[])).unwrap();
        core.write(b"echo typed-$((6*7))\r");
        wait_until("echo", || core.text().contains("typed-42"));
        core.resize(100, 30, 8, 16);
        core.write(b"stty size\r");
        wait_until("stty", || core.text().contains("30 100"));
        core.write(b"exit 3\r");
        wait_until("exit", || core.exit().is_some());
        assert_eq!(core.exit(), Some(Exit { code: 3 }));
    }

    #[test]
    fn terminal_queries_are_answered_and_titles_are_reported() {
        // Device status report: the engine must answer on the PTY; `od` shows the bytes it received.
        let (core, rx) = Core::spawn(&spec(
            "/bin/sh",
            &[
                "-c",
                "stty -icanon -echo; printf '\\033]2;my-title\\007\\033[6n'; head -c 6 | od -c",
            ],
        ))
        .unwrap();
        wait_until("title", || {
            let mut found = false;
            while let Ok(m) = rx.try_recv() {
                found |= matches!(m, Msg::Title(Some(t)) if t == "my-title");
            }
            found
        });
        wait_until("cursor position report", || core.text().contains("033"));
        wait_until("exit", || core.exit().is_some());
    }

    #[test]
    fn wakeups_are_coalesced_until_the_view_paints() {
        let (core, rx) = Core::spawn(&spec(
            "/bin/sh",
            &["-c", "for i in 1 2 3 4 5; do echo line$i; sleep 0.05; done"],
        ))
        .unwrap();
        wait_until("exit", || core.exit().is_some());
        wait_until("output", || core.text().contains("line5"));
        let wakeups = std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|m| matches!(m, Msg::Wakeup))
            .count();
        assert_eq!(
            wakeups, 1,
            "no repaint happened, so only the first wakeup is sent"
        );
        core.take_dirty();
    }

    #[test]
    fn search_covers_scrollback_with_smart_case_and_reveals_old_lines() {
        let script = "for i in $(seq 1 80); do echo \"row $i Needle\"; done; echo done-marker";
        let (core, _rx) = Core::spawn(&SpawnSpec {
            rows: 10,
            cols: 40,
            ..spec("/bin/sh", &["-c", script])
        })
        .unwrap();
        wait_until("output", || core.text().contains("done-marker"));
        assert_eq!(core.search("needle").len(), 80, "lower case ignores case");
        assert_eq!(core.search("Needle").len(), 80);
        assert!(core.search("NEEDLE").is_empty(), "a capital makes it exact");
        assert!(core.search("").is_empty());
        let all = core.search("row 1 ");
        assert_eq!(all.len(), 1);
        assert!(all[0].line < 0, "row 1 is in the scrollback");
        assert_eq!(all[0].cells, 6);
        core.reveal(all[0].line);
        let shown = core.with_term(|t| all[0].line + t.grid().display_offset() as i32);
        assert!((0..10).contains(&shown));
    }

    #[test]
    fn dropping_a_session_hangs_up_its_process() {
        let (core, rx) = Core::spawn(&spec("/bin/sh", &["-c", "sleep 60"])).unwrap();
        let pid = core.pid.expect("pid");
        drop(core);
        wait_until("process to exit", || {
            // `kill -0` fails once the process is gone and reaped.
            !std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .status()
                .unwrap()
                .success()
        });
        while rx.try_recv().is_ok() {}
    }

    #[test]
    fn failing_to_start_is_an_error_not_a_dead_tab() {
        assert!(Core::spawn(&spec("/definitely/not/here", &[])).is_err());
    }

    #[test]
    fn agents_exec_through_a_login_shell_but_stay_unmodified() {
        let (p, a) = agent_command(
            Path::new("/bin/zsh"),
            Path::new("/x/claude"),
            &["--settings".into(), "f".into()],
        );
        assert_eq!(p, Path::new("/bin/zsh"));
        assert_eq!(
            a,
            [
                "-l",
                "-i",
                "-c",
                r#"exec "$0" "$@""#,
                "/x/claude",
                "--settings",
                "f"
            ]
        );
        let (p, a) = agent_command(Path::new("/usr/bin/fish"), Path::new("/x/codex"), &[]);
        assert_eq!((p.as_path(), a.len()), (Path::new("/x/codex"), 0));
        assert_eq!(shell_command(Path::new("/bin/zsh")).1, ["-l"]);
    }

    #[test]
    fn the_exec_wrapper_passes_arguments_with_spaces_through() {
        let (p, a) = agent_command(
            Path::new("/bin/sh"),
            Path::new("/bin/echo"),
            &["a b".into(), "$HOME".into()],
        );
        let (core, _rx) = Core::spawn(&SpawnSpec {
            program: p,
            args: a,
            ..spec("", &[])
        })
        .unwrap();
        wait_until("exit", || core.exit().is_some());
        wait_until("echo", || core.text().contains("a b $HOME"));
    }
}
