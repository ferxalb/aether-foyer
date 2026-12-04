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
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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

#[derive(Debug, PartialEq)]
pub enum RunMsg {
    Output(Stream, String),
    Exited(ExitFacts),
}

struct Control {
    /// The leader's pid, which is also the group id (`process_group(0)`).
    pid: u32,
    /// The exit was reported; nothing of this run is watched any more.
    reported: AtomicBool,
    cancel_requested: AtomicBool,
    /// SIGKILL was sent to the group after SIGTERM did not end it.
    forced: AtomicBool,
}

impl Control {
    fn is(&self, flag: &AtomicBool) -> bool {
        flag.load(Ordering::Acquire)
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
        self.control.is(&self.control.reported)
    }

    /// Waiter and escalation workers still holding this run's control state.
    pub(crate) fn active_control_workers(&self) -> usize {
        Arc::strong_count(&self.control) - 1
    }

    /// Requests termination: SIGTERM to the group, then SIGKILL after [`KILL_AFTER`] while any
    /// member is alive. Repeated requests do nothing more.
    pub fn cancel(&self) {
        let control = &self.control;
        if self.exited() || control.cancel_requested.swap(true, Ordering::AcqRel) {
            return;
        }
        process_group::signal(control.pid, "TERM");
        let control = control.clone();
        std::thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < KILL_AFTER {
                if control.is(&control.reported) || !process_group::alive(control.pid) {
                    return;
                }
                std::thread::sleep(POLL);
            }
            if !control.is(&control.reported) && process_group::alive(control.pid) {
                control.forced.store(true, Ordering::Release);
                process_group::signal(control.pid, "KILL");
            }
        });
    }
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
    if !env.cwd().is_dir() {
        return Err(format!("Folder not found: {}", env.cwd().display()));
    }
    let mut child = env.command(line).spawn().map_err(|e| e.to_string())?;
    let control = Arc::new(Control {
        pid: child.id(),
        reported: AtomicBool::new(false),
        cancel_requested: AtomicBool::new(false),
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
        if waiter.is(&waiter.cancel_requested) {
            // The leader is gone, but a cancel is only over when its whole group is.
            let start = Instant::now();
            while process_group::alive(waiter.pid) && start.elapsed() < KILL_AFTER + GROUP_GRACE {
                std::thread::sleep(POLL);
            }
        }
        let start = Instant::now();
        while open.load(Ordering::Acquire) > 0 && start.elapsed() < DRAIN_GRACE {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut facts = exit_facts(status);
        facts.forced = waiter.is(&waiter.forced);
        // The deadline passed with members still alive (uninterruptible, or not stoppable at
        // all): say so instead of implying the cancel ended them.
        facts.lingering = waiter.is(&waiter.cancel_requested) && process_group::alive(waiter.pid);
        waiter.reported.store(true, Ordering::Release);
        tx.send_blocking(RunMsg::Exited(facts)).ok();
    });
    Ok((Run { control }, rx))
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
            carry.extend_from_slice(&buf[..n]);
            let text = take_utf8(&mut carry);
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
