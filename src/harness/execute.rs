//! Runs an authorized tool call and records what actually happened. Shell commands go through
//! the work runtime as their own command step (origin `agent`), so they appear, stream, stop
//! and are restored exactly like the user's commands.

use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use super::journal::Recorder;
use super::provider::{Cancel, Stop};
use super::tools::paths::Root;
use super::tools::{Invocation, RESULT_LIMIT, bounded, files, git, search};
use crate::work::environment::Environment;
use crate::work::event::{CallId, Event, ExitFacts, Origin, StepId};
use crate::work::runtime::{self, RunMsg};

const POLL: Duration = Duration::from_millis(15);

/// A read-only tool (no record of its own besides the call's result).
pub fn read_only(root: &Root, invocation: &Invocation, cancel: &Cancel) -> Result<String, String> {
    cancel.check()?;

    match invocation {
        Invocation::RenderVisualization => Ok(
            "Visualization published. Controls update locally; no execution actions are available."
                .into(),
        ),
        Invocation::ListFiles { path, depth } => files::list(root, path, *depth, cancel),
        Invocation::ReadFile { path, start, lines } => {
            files::read(root, path, *start, *lines, cancel)
        }
        Invocation::SearchText {
            query,
            path,
            options,
        } => search::search(root, query, path, options, cancel),
        Invocation::GitStatus => git::status(root, cancel),
        Invocation::GitDiff { path, staged } => git::diff(root, path.as_deref(), *staged, cancel),
        _ => Err("This tool needs an approval.".into()),
    }
}

/// Keeps the head and tail of a command's output within [`RESULT_LIMIT`].
#[derive(Default)]
struct Collected {
    text: String,
    dropped: usize,
}

impl Collected {
    fn push(&mut self, chunk: &str) {
        self.text.push_str(chunk);
        let limit = 2 * RESULT_LIMIT;
        if self.text.len() > limit {
            // Keep the first half intact; drop from the middle of what follows.
            let keep_head = RESULT_LIMIT / 2;
            let mut cut_from = keep_head;
            while !self.text.is_char_boundary(cut_from) {
                cut_from += 1;
            }
            let mut cut_to = self.text.len() - RESULT_LIMIT;
            while !self.text.is_char_boundary(cut_to) {
                cut_to += 1;
            }
            if cut_to > cut_from {
                self.dropped += cut_to - cut_from;
                self.text.replace_range(cut_from..cut_to, "");
            }
        }
    }
}

pub struct CommandCall<'a> {
    pub turn: StepId,
    pub call: CallId,
    pub step: StepId,
    pub shell: &'a Path,
    pub root: &'a Root,
    pub line: &'a str,
    pub timeout: Duration,
    /// `false` when the call asked to run outside the sandbox and the user allowed it.
    pub sandbox: bool,
}

/// Runs a command as step `c.step` (already named by `tool.started`). Returns `(ok, result)`;
/// `Err` only when a record was refused.
pub fn command(
    rec: &mut Recorder,
    c: &CommandCall,
    cancel: &Cancel,
) -> Result<(bool, String), String> {
    let env = if c.sandbox {
        Environment::for_project(c.shell, c.root.path())
    } else {
        Environment::local(c.shell, c.root.path())
    };
    let cwd = c.root.path().display().to_string();
    let origin = Origin::Agent {
        turn: c.turn,
        call: c.call,
    };
    let started = Instant::now();
    let (run, rx) = match runtime::start_if(&env, c.line, || cancel.stop().is_none()) {
        Ok(Some(started)) => started,
        Ok(None) => {
            return Ok((
                false,
                format!("Not run: {}", cancel.stop().unwrap().reason()),
            ));
        }
        Err(error) => {
            rec.emit(Event::CommandSpawnFailed {
                step: c.step,
                line: c.line.into(),
                cwd,
                environment: env.name().into(),
                origin,
                error: error.clone(),
            })?;
            return Ok((false, format!("The command could not start: {error}")));
        }
    };
    let stop = CommandStop {
        turn: cancel.clone(),
        started,
        timeout: c.timeout,
        why: Arc::new(OnceLock::new()),
    };
    let watch = stop.clone();
    run.watch_stop(move || {
        if watch.observe().is_some() {
            None
        } else {
            Some(watch.wait())
        }
    });
    rec.emit(Event::CommandStarted {
        step: c.step,
        line: c.line.into(),
        cwd,
        environment: env.name().into(),
        origin,
        pid: run.pid(),
    })?;
    let (exit, why_stopped, out) = drain(rec, c.step, &run, &rx, &stop)?;
    rec.emit(Event::CommandExited { step: c.step, exit })?;
    let (ok, mut text) = result(&exit, why_stopped, c.timeout, &out);
    if !ok && env.name() == "sandbox" {
        text.push_str(crate::work::sandbox::denial::hint(&out.text).unwrap_or_default());
    }
    Ok((ok, text))
}

#[derive(Clone)]
struct CommandStop {
    turn: Cancel,
    started: Instant,
    timeout: Duration,
    why: Arc<OnceLock<&'static str>>,
}

impl CommandStop {
    fn observe(&self) -> Option<&'static str> {
        if let Some(&why) = self.why.get() {
            return Some(why);
        }
        let why = match self.turn.stop() {
            Some(Stop::User) => "stopped by the user",
            Some(Stop::Deadline) => "stopped at the turn deadline",
            None if self.started.elapsed() >= self.timeout => "stopped at its time limit",
            None => return None,
        };
        Some(*self.why.get_or_init(|| why))
    }

    fn wait(&self) -> Duration {
        self.turn
            .wait_at_most(POLL.min(self.timeout.saturating_sub(self.started.elapsed())))
    }
}

fn drain(
    rec: &mut Recorder,
    step: StepId,
    run: &runtime::Run,
    rx: &async_channel::Receiver<RunMsg>,
    stop: &CommandStop,
) -> Result<(ExitFacts, Option<&'static str>, Collected), String> {
    let mut out = Collected::default();
    let mut why_stopped = None;
    loop {
        let message = rx.try_recv();
        if why_stopped.is_none() {
            if !run.exited() && stop.observe().is_some() {
                run.cancel();
            }
            if run.cancellation_started() {
                why_stopped = stop.why.get().copied();
                rec.emit(Event::CancelRequested { step })?;
            }
        }
        match message {
            Ok(RunMsg::Output(stream, text)) => {
                out.push(&text);
                rec.emit(Event::Output { step, stream, text })?;
            }
            Ok(RunMsg::Exited(exit)) => return Ok((exit, why_stopped, out)),
            Err(async_channel::TryRecvError::Closed) => {
                return Ok((ExitFacts::default(), why_stopped, out));
            }
            Err(async_channel::TryRecvError::Empty) => {
                let wait = if why_stopped.is_some() || run.exited() {
                    POLL
                } else {
                    stop.wait()
                };
                std::thread::sleep(wait);
            }
        }
    }
}

fn result(
    exit: &ExitFacts,
    stopped: Option<&str>,
    timeout: Duration,
    out: &Collected,
) -> (bool, String) {
    let status = match (exit.code, exit.signal) {
        (Some(code), _) => format!("Exit status {code}"),
        (None, Some(signal)) => format!("Ended by signal {signal}"),
        _ => "Ended; its status was not reported".into(),
    };
    let mut head = status;
    if let Some(why) = stopped {
        head.push_str(&format!(" ({why}"));
        if why.contains("time limit") {
            head.push_str(&format!(", {}s", timeout.as_secs()));
        }
        head.push(')');
    }
    if exit.lingering {
        head.push_str(". Some of its processes were still running when Foyer stopped waiting");
    }
    let mut text = out.text.clone();
    if out.dropped > 0 {
        let mid = RESULT_LIMIT / 2;
        let mut at = mid.min(text.len());
        while !text.is_char_boundary(at) {
            at += 1;
        }
        text.insert_str(
            at,
            &format!("\n[… {} bytes of output not shown …]\n", out.dropped),
        );
    }
    let body = if text.trim().is_empty() {
        "(no output)".to_string()
    } else {
        bounded(&text)
    };
    let ok = exit.code == Some(0) && stopped.is_none();
    (ok, format!("{head}.\n{body}"))
}
