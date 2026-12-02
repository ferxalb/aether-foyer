//! A work session: identity, metadata and the projection of its event log into steps.
//!
//! [`WorkSession::apply`] is the only way state changes: it appends the event to the log and
//! updates the affected step. Nothing here starts processes or knows about GPUI.

use serde_json::Value;

use super::event::{Event, ExitFacts, Origin, StepId};
use super::output::OutputBuffer;

/// Output text kept in the log per step; later output still reaches the display buffer.
pub const LOG_OUTPUT_BUDGET: usize = 1024 * 1024;
const TITLE_CHARS: usize = 48;

/// Foyer's own session id: never a PTY, a pid or a provider's session id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

#[derive(Clone, Debug, PartialEq)]
pub enum StepKind {
    Command {
        line: String,
        cwd: String,
        environment: String,
        origin: Origin,
    },
    Instruction {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum StepState {
    Running,
    Succeeded,
    Failed {
        code: i32,
    },
    /// Ended by a signal the user did not request.
    Killed {
        signal: i32,
    },
    /// Ended after the user cancelled it (by signal, or a non-zero exit after the request).
    Cancelled,
    /// The process could not be started.
    NotStarted {
        error: String,
    },
    /// Recorded instruction; no provider is configured, so nothing ran.
    NotSent,
}

impl StepState {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    pub fn is_failure(&self) -> bool {
        matches!(
            self,
            Self::Failed { .. } | Self::Killed { .. } | Self::NotStarted { .. }
        )
    }
}

pub struct Step {
    pub id: StepId,
    pub kind: StepKind,
    pub state: StepState,
    pub output: OutputBuffer,
    pub pid: Option<u32>,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    pub exit: Option<ExitFacts>,
    pub cancel_requested: bool,
    log_bytes: usize,
    elided_bytes: usize,
}

impl Step {
    fn new(id: StepId, kind: StepKind, state: StepState, at_ms: u64) -> Self {
        Self {
            id,
            kind,
            state,
            output: OutputBuffer::default(),
            pid: None,
            started_ms: at_ms,
            ended_ms: None,
            exit: None,
            cancel_requested: false,
            log_bytes: 0,
            elided_bytes: 0,
        }
    }

    pub fn duration_ms(&self) -> Option<u64> {
        self.ended_ms.map(|end| end.saturating_sub(self.started_ms))
    }

    /// The text the user submitted.
    pub fn text(&self) -> &str {
        match &self.kind {
            StepKind::Command { line, .. } => line,
            StepKind::Instruction { text } => text,
        }
    }
}

/// What the navigation shows for a session; derived, never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionStatus {
    Empty,
    Running,
    /// The latest finished command failed.
    Failed,
    Done,
}

pub struct Record {
    pub at_ms: u64,
    pub event: Event,
}

pub struct WorkSession {
    pub id: SessionId,
    pub project: usize,
    pub created_ms: u64,
    log: Vec<Record>,
    steps: Vec<Step>,
    next_step: StepId,
}

impl WorkSession {
    pub fn new(id: SessionId, project: usize, created_ms: u64) -> Self {
        Self {
            id,
            project,
            created_ms,
            log: Vec::new(),
            steps: Vec::new(),
            next_step: 0,
        }
    }

    pub fn next_step_id(&mut self) -> StepId {
        self.next_step += 1;
        self.next_step
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn step(&self, id: StepId) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }

    fn step_mut(&mut self, id: StepId) -> Option<&mut Step> {
        self.steps.iter_mut().find(|s| s.id == id)
    }

    #[cfg(test)]
    pub fn log(&self) -> &[Record] {
        &self.log
    }

    /// Named after its first step, like a thread.
    pub fn title(&self) -> String {
        let Some(first) = self.steps.first() else {
            return "New session".into();
        };
        let text = first.text().lines().next().unwrap_or_default();
        let mut title: String = text.chars().take(TITLE_CHARS).collect();
        if text.chars().count() > TITLE_CHARS {
            title.push('…');
        }
        title
    }

    pub fn status(&self) -> SessionStatus {
        if self.steps.iter().any(|s| s.state.is_running()) {
            return SessionStatus::Running;
        }
        let last = self
            .steps
            .iter()
            .rev()
            .find(|s| matches!(s.kind, StepKind::Command { .. }));
        match last {
            Some(step) if step.state.is_failure() => SessionStatus::Failed,
            Some(_) => SessionStatus::Done,
            None if self.steps.is_empty() => SessionStatus::Empty,
            None => SessionStatus::Done,
        }
    }

    pub fn running_steps(&self) -> impl Iterator<Item = StepId> + '_ {
        self.steps
            .iter()
            .filter(|s| s.state.is_running())
            .map(|s| s.id)
    }

    /// Applies one event: updates the step, then appends the event to the log.
    pub fn apply(&mut self, at_ms: u64, event: Event) {
        let keep = self.project_event(at_ms, &event);
        if keep {
            self.log.push(Record { at_ms, event });
        }
    }

    /// Returns whether the event belongs in the log (output over budget does not).
    fn project_event(&mut self, at_ms: u64, event: &Event) -> bool {
        match event {
            Event::InstructionRecorded { step, text } => {
                let kind = StepKind::Instruction { text: text.clone() };
                self.steps
                    .push(Step::new(*step, kind, StepState::NotSent, at_ms));
            }
            Event::CommandStarted {
                step,
                line,
                cwd,
                environment,
                origin,
                pid,
            } => {
                let kind = command_kind(line, cwd, environment, *origin);
                let mut new = Step::new(*step, kind, StepState::Running, at_ms);
                new.pid = Some(*pid);
                self.steps.push(new);
            }
            Event::CommandSpawnFailed {
                step,
                line,
                cwd,
                environment,
                origin,
                error,
            } => {
                let kind = command_kind(line, cwd, environment, *origin);
                let state = StepState::NotStarted {
                    error: error.clone(),
                };
                let mut new = Step::new(*step, kind, state, at_ms);
                new.ended_ms = Some(at_ms);
                self.steps.push(new);
            }
            Event::Output { step, stream, text } => {
                return self.project_output(*step, *stream, text);
            }
            Event::OutputElided { .. } => {}
            Event::CancelRequested { step } => {
                if let Some(s) = self.step_mut(*step).filter(|s| s.state.is_running()) {
                    s.cancel_requested = true;
                }
            }
            Event::CommandExited { step, exit } => self.project_exit(at_ms, *step, *exit),
        }
        true
    }

    fn project_output(&mut self, step: StepId, stream: super::Stream, text: &str) -> bool {
        let Some(s) = self.step_mut(step) else {
            return false;
        };
        s.output.push(stream, text);
        if s.log_bytes + text.len() > LOG_OUTPUT_BUDGET {
            s.elided_bytes += text.len();
            return false;
        }
        s.log_bytes += text.len();
        true
    }

    fn project_exit(&mut self, at_ms: u64, step: StepId, exit: ExitFacts) {
        let Some(s) = self.step_mut(step) else { return };
        s.output.close();
        s.exit = Some(exit);
        s.ended_ms = Some(at_ms);
        s.state = exit_state(exit, s.cancel_requested);
        let elided = std::mem::take(&mut s.elided_bytes);
        if elided > 0 {
            let event = Event::OutputElided {
                step,
                bytes: elided,
            };
            self.log.push(Record { at_ms, event });
        }
    }

    /// The log as JSON Lines, one versioned event per line.
    pub fn export_jsonl(&self) -> String {
        let header = serde_json::json!({
            "v": super::event::EVENT_VERSION,
            "type": "session",
            "session": self.id.0,
            "created": self.created_ms,
            "title": self.title(),
        });
        std::iter::once(header)
            .chain(self.log.iter().map(|r| r.event.to_json(r.at_ms)))
            .map(|v: Value| v.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn command_kind(line: &str, cwd: &str, environment: &str, origin: Origin) -> StepKind {
    StepKind::Command {
        line: line.into(),
        cwd: cwd.into(),
        environment: environment.into(),
        origin,
    }
}

/// The result shown for a command, from the OS-reported exit and whether the user cancelled.
pub fn exit_state(exit: ExitFacts, cancel_requested: bool) -> StepState {
    match (exit.code, exit.signal, cancel_requested) {
        (Some(0), _, _) => StepState::Succeeded,
        (_, Some(_), true) | (Some(_), None, true) => StepState::Cancelled,
        (Some(code), _, false) => StepState::Failed { code },
        (None, Some(signal), false) => StepState::Killed { signal },
        (None, None, cancelled) => {
            if cancelled {
                StepState::Cancelled
            } else {
                StepState::Failed { code: -1 }
            }
        }
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
