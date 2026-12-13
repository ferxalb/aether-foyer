//! Starting a session: the PTY, the child process and the three threads around them
//! (reader, waiter, and the writer owned by [`Writer`]).

use super::*;

fn command(spec: &SpawnSpec) -> CommandBuilder {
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
    // A Foyer started from inside a Foyer terminal inherits the outer launch's tracking
    // variables; a session that is not tracked must not report into the outer session's log.
    for k in ["AETHER_FOYER_LAUNCH", "AETHER_FOYER_DIR"] {
        cmd.env_remove(k);
    }
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    cmd
}

fn new_term(proxy: Proxy, cols: u16, rows: u16) -> Arc<Mutex<Term<Proxy>>> {
    let config = TermConfig {
        scrolling_history: SCROLLBACK,
        kitty_keyboard: true,
        ..TermConfig::default()
    };
    let size = Size {
        cols: cols as usize,
        rows: rows as usize,
    };
    Arc::new(Mutex::new(Term::new(config, &size, proxy)))
}

/// Reports the exit status, then stops accepting input: a dead process cannot read it.
fn spawn_waiter(
    mut child: Box<dyn portable_pty::Child + Send + Sync>,
    exit: Arc<Mutex<Option<Exit>>>,
    tx: EventSender,
    writer: Writer,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("foyer-pty-wait".into())
        .spawn(move || {
            let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
            let status = Exit { code };
            *lock(&exit) = Some(status);
            writer.close();
            tx.send(Msg::Exited(status)).ok();
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

impl Core {
    pub fn spawn(spec: &SpawnSpec) -> Result<(Arc<Core>, EventReceiver), String> {
        let (cols, rows) = (spec.cols.max(2), spec.rows.max(1));
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("could not open a terminal device: {e}"))?;
        let child = pair
            .slave
            .spawn_command(command(spec))
            .map_err(|e| format!("could not start {}: {e}", spec.program.display()))?;
        // The child holds the only slave end now; dropping ours lets EOF reach the reader.
        drop(pair.slave);
        let killer = child.clone_killer();
        let pid = child.process_id();
        let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = Writer::spawn(pair.master.take_writer().map_err(|e| e.to_string())?)?;

        let (tx, rx) = events::channel();
        let proxy = Proxy {
            tx: tx.clone(),
            writer: writer.clone(),
            bell: Arc::default(),
        };
        let bell = proxy.bell.clone();
        let term = new_term(proxy, cols, rows);
        let dirty = Arc::new(AtomicBool::new(false));
        let exit = Arc::new(Mutex::new(None));
        let metrics = std::env::var_os("AETHER_TERMINAL_TIMING")
            .map(|_| Arc::new(Mutex::new(metrics::Metrics::default())));

        let (t, d, m, tx2) = (term.clone(), dirty.clone(), metrics.clone(), tx.clone());
        std::thread::Builder::new()
            .name("foyer-pty-read".into())
            .spawn(move || reader::read_loop(reader, t, tx2, d, m))
            .map_err(|e| e.to_string())?;
        spawn_waiter(child, exit.clone(), tx, writer.clone())?;

        let core = Core {
            term,
            writer,
            master: Mutex::new(pair.master),
            killer: Mutex::new(killer),
            dirty,
            bell,
            exit,
            size: Mutex::new((cols, rows, 0, 0)),
            pid,
            metrics,
        };
        Ok((Arc::new(core), rx))
    }
}
