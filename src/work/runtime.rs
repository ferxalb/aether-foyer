//! Runs one command line in an [`Environment`] and reports what really happened.
//!
//! Threads: one reader per output stream and one waiter. They report through a bounded
//! `async_channel`, so a command that floods output is slowed by the UI instead of growing an
//! unbounded queue (the same back-pressure a pipe gives). The waiter reports the exit only
//! after the readers drained what the process wrote, or after a short grace period when a
//! background child keeps the pipes open.
//!
//! Cancelling sends SIGTERM to the command's process group, then SIGKILL to the group if any
//! member is still alive after [`KILL_AFTER`]. Escalation follows the *group*, not the shell
//! that leads it: a shell that dies on SIGTERM while a child ignores it does not end the cancel.
//! After a cancel request the exit is reported only once the group is empty (or after a bounded
//! wait), and [`ExitFacts::forced`] records whether SIGKILL was needed. The step stays running
//! until then; a cancel request is never shown as a result.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::environment::Environment;
use super::event::{ExitFacts, Stream};
use super::process_group;

pub const KILL_AFTER: Duration = Duration::from_secs(3);
const DRAIN_GRACE: Duration = Duration::from_millis(300);
/// After a cancel, how long the waiter waits for the group to empty beyond [`KILL_AFTER`].
const GROUP_GRACE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(100);
const CHANNEL: usize = 256;
const CHUNK: usize = 16 * 1024;
const RUNNING: u8 = 0;
const CANCELLING: u8 = 1;
const EXITED: u8 = 2;
const CANCELLED_EXIT: u8 = 3;

#[derive(Debug, PartialEq)]
pub enum RunMsg {
    Output(Stream, String),
    Exited(ExitFacts),
}

struct Control {
    /// The leader's pid, which is also the group id (`process_group(0)`).
    pid: u32,
    phase: AtomicU8,
    /// SIGKILL was sent to the group after SIGTERM did not end it.
    forced: AtomicBool,
}

impl Control {
    fn phase(&self) -> u8 {
        self.phase.load(Ordering::Acquire)
    }

    fn exited(&self) -> bool {
        matches!(self.phase(), EXITED | CANCELLED_EXIT)
    }
}

/// A started command. Dropping it kills the process group if its exit was not reported yet.
pub struct Run {
    control: Arc<Control>,
}

impl Run {
    pub fn pid(&self) -> u32 {
        self.control.pid
    }

    /// Whether the exit has been reported (the run is over as far as Foyer can observe).
    pub fn exited(&self) -> bool {
        self.control.exited()
    }

    pub(crate) fn cancellation_started(&self) -> bool {
        matches!(self.control.phase(), CANCELLING | CANCELLED_EXIT)
    }

    /// Waiter and escalation workers still holding this run's control state.
    pub(crate) fn active_control_workers(&self) -> usize {
        Arc::strong_count(&self.control) - 1
    }

    /// Requests termination: SIGTERM to the group, then SIGKILL after [`KILL_AFTER`] while any
    /// member is alive. Repeated requests do nothing more.
    pub fn cancel(&self) {
        cancel_group(&self.control);
    }

    /// Watches an agent command even while its caller is blocked publishing records.
    pub(crate) fn watch_stop(&self, mut check: impl FnMut() -> Option<Duration> + Send + 'static) {
        let weak = Arc::downgrade(&self.control);
        std::thread::spawn(move || {
            loop {
                let Some(control) = weak.upgrade() else {
                    return;
                };
                if control.phase() != RUNNING {
                    return;
                }
                let Some(wait) = check() else {
                    cancel_group(&control);
                    return;
                };
                drop(control);
                std::thread::sleep(wait);
            }
        });
    }
}

fn cancel_group(control: &Arc<Control>) {
    if control
        .phase
        .compare_exchange(RUNNING, CANCELLING, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    process_group::signal(control.pid, "TERM");
    let control = control.clone();
    std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < KILL_AFTER {
            if control.exited() || !process_group::alive(control.pid) {
                return;
            }
            std::thread::sleep(POLL);
        }
        if !control.exited() && process_group::alive(control.pid) {
            control.forced.store(true, Ordering::Release);
            process_group::signal(control.pid, "KILL");
        }
    });
}

impl Drop for Run {
    fn drop(&mut self) {
        if !self.exited() {
            process_group::signal(self.control.pid, "KILL");
        }
    }
}

/// Starts `line` in `env`. `Err` means nothing was started (bad folder, missing shell).
pub fn start(
    env: &Environment,
    line: &str,
) -> Result<(Run, async_channel::Receiver<RunMsg>), String> {
    start_if(env, line, || true).map(|run| run.expect("unconditional start"))
}

pub(crate) fn start_if(
    env: &Environment,
    line: &str,
    allowed: impl FnOnce() -> bool,
) -> Result<Option<(Run, async_channel::Receiver<RunMsg>)>, String> {
    if !env.cwd().is_dir() {
        return Err(format!("Folder not found: {}", env.cwd().display()));
    }
    let mut command = env.command(line)?;
    if !allowed() {
        return Ok(None);
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let control = Arc::new(Control {
        pid: child.id(),
        phase: AtomicU8::new(RUNNING),
        forced: AtomicBool::new(false),
    });
    let (tx, rx) = async_channel::bounded(CHANNEL);
    let open = Arc::new(AtomicUsize::new(0));
    if let Some(out) = child.stdout.take() {
        spawn_reader(out, Stream::Stdout, tx.clone(), open.clone());
    }
    if let Some(err) = child.stderr.take() {
        spawn_reader(err, Stream::Stderr, tx.clone(), open.clone());
    }
    let waiter = control.clone();
    std::thread::spawn(move || {
        let status = child.wait();
        let start = Instant::now();
        while open.load(Ordering::Acquire) > 0 && start.elapsed() < DRAIN_GRACE {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut facts = exit_facts(status);
        // Claim the natural exit atomically against cancellation. Once cancellation wins,
        // the waiter must observe the whole group before it reports the exit.
        if waiter
            .phase
            .compare_exchange(RUNNING, EXITED, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            let start = Instant::now();
            while process_group::alive(waiter.pid) && start.elapsed() < KILL_AFTER + GROUP_GRACE {
                std::thread::sleep(POLL);
            }
            facts.forced = waiter.forced.load(Ordering::Acquire);
            facts.lingering = process_group::alive(waiter.pid);
            waiter.phase.store(CANCELLED_EXIT, Ordering::Release);
        }
        tx.send_blocking(RunMsg::Exited(facts)).ok();
    });
    Ok(Some((Run { control }, rx)))
}

fn spawn_reader(
    mut pipe: impl Read + Send + 'static,
    stream: Stream,
    tx: async_channel::Sender<RunMsg>,
    open: Arc<AtomicUsize>,
) {
    open.fetch_add(1, Ordering::AcqRel);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; CHUNK];
        let mut carry: Vec<u8> = Vec::new();
        loop {
            let n = match pipe.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let text = if carry.is_empty() {
                match std::str::from_utf8(&buf[..n]) {
                    Ok(valid) => valid.to_owned(),
                    Err(_) => {
                        carry.extend_from_slice(&buf[..n]);
                        take_utf8(&mut carry)
                    }
                }
            } else {
                carry.extend_from_slice(&buf[..n]);
                take_utf8(&mut carry)
            };
            if !text.is_empty() && tx.send_blocking(RunMsg::Output(stream, text)).is_err() {
                break;
            }
        }
        if !carry.is_empty() {
            tx.send_blocking(RunMsg::Output(
                stream,
                String::from_utf8_lossy(&carry).into(),
            ))
            .ok();
        }
        open.fetch_sub(1, Ordering::AcqRel);
    });
}

/// Decodes the complete UTF-8 prefix of `bytes`, leaving an incomplete trailing sequence for
/// the next read. Invalid bytes become U+FFFD.
fn take_utf8(bytes: &mut Vec<u8>) -> String {
    match String::from_utf8(std::mem::take(bytes)) {
        Ok(text) => text,
        Err(err) => {
            *bytes = err.into_bytes();
            let mut out = String::new();
            loop {
                match std::str::from_utf8(bytes) {
                    Ok(text) => {
                        out.push_str(text);
                        bytes.clear();
                        return out;
                    }
                    Err(e) => {
                        let valid = e.valid_up_to();
                        out.push_str(std::str::from_utf8(&bytes[..valid]).unwrap_or_default());
                        match e.error_len() {
                            None => {
                                bytes.drain(..valid);
                                return out;
                            }
                            Some(bad) => {
                                out.push('\u{fffd}');
                                bytes.drain(..valid + bad);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn exit_facts(status: std::io::Result<std::process::ExitStatus>) -> ExitFacts {
    let Ok(status) = status else {
        return ExitFacts::default();
    };
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    };
    #[cfg(not(unix))]
    let signal = None;
    ExitFacts {
        code: status.code(),
        signal,
        forced: false,
        lingering: false,
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
