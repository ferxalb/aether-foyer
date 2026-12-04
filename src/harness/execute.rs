//! Runs an authorized tool call and records what actually happened. Shell commands go through
//! the work runtime as their own command step (origin `agent`), so they appear, stream, stop
//! and are restored exactly like the user's commands.

use std::path::Path;
use std::time::{Duration, Instant};

use super::journal::Recorder;
use super::provider::Cancel;
use super::tools::edit::{self, PreparedEdit};
use super::tools::paths::Root;
use super::tools::{Invocation, RESULT_LIMIT, bounded, files, git};
use crate::work::environment::Environment;
use crate::work::event::{CallId, Event, ExitFacts, Origin, StepId};
use crate::work::runtime::{self, RunMsg};

const POLL: Duration = Duration::from_millis(15);

/// A read-only tool (no record of its own besides the call's result).
pub fn read_only(root: &Root, invocation: &Invocation) -> Result<String, String> {
    match invocation {
        Invocation::RenderVisualization => Ok(
            "Visualization published. Controls update locally; no execution actions are available."
                .into(),
        ),
        Invocation::ListFiles { path, depth } => files::list(root, path, *depth),
        Invocation::ReadFile { path, start, lines } => files::read(root, path, *start, *lines),
        Invocation::SearchText { query, path } => files::search(root, query, path),
        Invocation::GitStatus => git::status(root),
        Invocation::GitDiff { path, staged } => git::diff(root, path.as_deref(), *staged),
        _ => Err("This tool needs an approval.".into()),
    }
}

pub fn apply_edit(root: &Root, change: &PreparedEdit) -> Result<String, String> {
    edit::apply(root, change)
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
}

/// Runs a command as step `c.step` (already named by `tool.started`). Returns `(ok, result)`;
/// `Err` only when a record was refused.
pub fn command(
    rec: &mut Recorder,
    c: &CommandCall,
    cancel: &Cancel,
) -> Result<(bool, String), String> {
    let env = Environment::local(c.shell, c.root.path());
    let cwd = c.root.path().display().to_string();
    let origin = Origin::Agent {
        turn: c.turn,
        call: c.call,
    };
    let (run, rx) = match runtime::start(&env, c.line) {
        Ok(started) => started,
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
    rec.emit(Event::CommandStarted {
        step: c.step,
        line: c.line.into(),
        cwd,
        environment: env.name().into(),
        origin,
        pid: run.pid(),
    })?;
    let started = Instant::now();
    let mut out = Collected::default();
    let mut why_stopped = None;
    let exit = loop {
        let message = rx.try_recv();
        if why_stopped.is_none()
            && !run.exited()
            && !matches!(
                &message,
                Ok(RunMsg::Exited(_)) | Err(async_channel::TryRecvError::Closed)
            )
        {
            if cancel.requested() {
                why_stopped = Some("stopped by the user");
            } else if started.elapsed() > c.timeout {
                why_stopped = Some("stopped at its time limit");
            }
            if why_stopped.is_some() {
                rec.emit(Event::CancelRequested { step: c.step })?;
                run.cancel();
            }
        }
        match message {
            Ok(RunMsg::Output(stream, text)) => {
                out.push(&text);
                rec.emit(Event::Output {
                    step: c.step,
                    stream,
                    text,
                })?;
            }
            Ok(RunMsg::Exited(exit)) => break exit,
            Err(async_channel::TryRecvError::Closed) => break ExitFacts::default(),
            Err(async_channel::TryRecvError::Empty) => std::thread::sleep(POLL),
        }
    };
    rec.emit(Event::CommandExited { step: c.step, exit })?;
    Ok(result(&exit, why_stopped, c.timeout, &out))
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
