//! Runs one command line in an [`Environment`] and reports what really happened.
//!
//! Threads: one reader per output stream and one waiter. They report through a bounded
//! `async_channel`, so a command that floods output is slowed by the UI instead of growing an
//! unbounded queue (the same back-pressure a pipe gives). The waiter reports the exit only
//! after the readers drained what the process wrote, or after a short grace period when a
//! background child keeps the pipes open.
//!
//! Cancelling sends SIGTERM to the command's process group, then SIGKILL if it is still
//! running after [`KILL_AFTER`]. The step stays running until the operating system reports the
//! exit; a cancel request is never shown as a result.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::environment::Environment;
use super::event::{ExitFacts, Stream};

pub const KILL_AFTER: Duration = Duration::from_secs(3);
const DRAIN_GRACE: Duration = Duration::from_millis(300);
const CHANNEL: usize = 256;
const CHUNK: usize = 16 * 1024;

#[derive(Debug, PartialEq)]
pub enum RunMsg {
    Output(Stream, String),
    Exited(ExitFacts),
}

struct Control {
    pid: u32,
    exited: AtomicBool,
}

/// A started command. Dropping it kills the process group if it is still running.
pub struct Run {
    control: Arc<Control>,
}

impl Run {
    pub fn pid(&self) -> u32 {
        self.control.pid
    }

    pub fn exited(&self) -> bool {
        self.control.exited.load(Ordering::Acquire)
    }

    /// Requests termination (SIGTERM to the group, SIGKILL after [`KILL_AFTER`]).
    pub fn cancel(&self) {
        if self.exited() {
            return;
        }
        signal_group(self.control.pid, "TERM");
        let control = self.control.clone();
        std::thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < KILL_AFTER {
                if control.exited.load(Ordering::Acquire) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if !control.exited.load(Ordering::Acquire) {
                signal_group(control.pid, "KILL");
            }
        });
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if !self.exited() {
            signal_group(self.control.pid, "KILL");
        }
    }
}

/// Signals a whole process group through the POSIX `kill` utility (application code forbids
/// `unsafe`, so there is no direct `kill(2)` call).
fn signal_group(pgid: u32, signal: &str) {
    if cfg!(unix) {
        std::process::Command::new("/bin/sh")
            .args(["-c", r#"kill -s "$1" -- "-$2" 2>/dev/null"#, "sh", signal])
            .arg(pgid.to_string())
            .stdin(std::process::Stdio::null())
            .status()
            .ok();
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
        exited: AtomicBool::new(false),
    });
    let (tx, rx) = async_channel::bounded(CHANNEL);
    let open = Arc::new(AtomicUsize::new(0));
    if let Some(out) = child.stdout.take() {
        spawn_reader(out, Stream::Stdout, tx.clone(), open.clone());
    }
    if let Some(err) = child.stderr.take() {
        spawn_reader(err, Stream::Stderr, tx.clone(), open.clone());
    }
    let waiter_control = control.clone();
    std::thread::spawn(move || {
        let status = child.wait();
        waiter_control.exited.store(true, Ordering::Release);
        let start = Instant::now();
        while open.load(Ordering::Acquire) > 0 && start.elapsed() < DRAIN_GRACE {
            std::thread::sleep(Duration::from_millis(5));
        }
        tx.send_blocking(RunMsg::Exited(exit_facts(status))).ok();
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
        return ExitFacts {
            code: None,
            signal: None,
        };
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
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
