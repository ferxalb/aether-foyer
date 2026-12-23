//! A step of a work session (a command or an instruction) and the state shown for it.
//!
//! States come only from events: an OS-reported exit, a spawn error, an explicit interruption
//! record, or (for instructions) the fact that nothing was sent.

use super::event::{ExitFacts, Interruption, Origin, StepId};
use super::output::OutputBuffer;
use super::turn::Turn;
use super::turn_event::Outcome;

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
    /// An agent turn (milestone 003): an instruction sent to a model provider, shared by `Arc`
    /// so starting a new turn does not deep-clone every earlier turn.
    Turn(std::sync::Arc<Turn>),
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
    /// Ended after the user cancelled it, and the whole process group is gone.
    Cancelled,
    /// The process could not be started.
    NotStarted {
        error: String,
    },
    /// Foyer stopped observing it before it ended; how it ended is unknown.
    Interrupted {
        reason: Interruption,
    },
    /// Recorded instruction; no provider is configured, so nothing ran.
    NotSent,
    /// An agent turn ended (it is `Running` until then).
    TurnEnded(Outcome),
}

impl StepState {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    pub fn is_failure(&self) -> bool {
        matches!(
            self,
            Self::Failed { .. }
                | Self::Killed { .. }
                | Self::NotStarted { .. }
                | Self::TurnEnded(Outcome::Failed)
        )
    }
}

pub struct Step {
    pub id: StepId,
    pub kind: StepKind,
    pub state: StepState,
    /// What the display shows; while live this can hold more than the log kept.
    pub output: OutputBuffer,
    pub pid: Option<u32>,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    pub exit: Option<ExitFacts>,
    pub cancel_requested: bool,
    /// Output bytes recorded in the log (kept beginning plus kept end).
    pub logged_bytes: u64,
    /// Output bytes left out of the log (`output.elided`), whether live or restored.
    pub elided_bytes: u64,
}

impl Step {
    pub(super) fn new(id: StepId, kind: StepKind, state: StepState, at_ms: u64) -> Self {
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
            logged_bytes: 0,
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
            StepKind::Turn(turn) => &turn.text,
        }
    }

    pub fn turn(&self) -> Option<&Turn> {
        match &self.kind {
            StepKind::Turn(turn) => Some(turn),
            _ => None,
        }
    }

    pub fn turn_arc(&self) -> Option<std::sync::Arc<Turn>> {
        match &self.kind {
            StepKind::Turn(turn) => Some(std::sync::Arc::clone(turn)),
            _ => None,
        }
    }

    pub(super) fn turn_mut(&mut self) -> Option<&mut Turn> {
        match &mut self.kind {
            StepKind::Turn(turn) => Some(std::sync::Arc::make_mut(turn)),
            _ => None,
        }
    }

    /// Started by an agent turn's tool call.
    pub fn agent_origin(&self) -> Option<(StepId, super::turn_event::CallId)> {
        match self.kind {
            StepKind::Command {
                origin: Origin::Agent { turn, call },
                ..
            } => Some((turn, call)),
            _ => None,
        }
    }

    pub fn is_command(&self) -> bool {
        matches!(self.kind, StepKind::Command { .. })
    }
}

/// The result shown for a command, from the OS-reported exit and whether the user cancelled.
///
/// Exit 0 after a cancel request is success (it finished first) unless Foyer had to kill the
/// rest of the process group, in which case the cancel is what ended the work.
pub fn exit_state(exit: ExitFacts, cancel_requested: bool) -> StepState {
    match (exit.code, exit.signal, cancel_requested) {
        (_, _, true) if exit.forced => StepState::Cancelled,
        (Some(0), _, _) => StepState::Succeeded,
        (_, Some(_), true) | (Some(_), None, true) => StepState::Cancelled,
        (Some(code), _, false) => StepState::Failed { code },
        (None, Some(signal), false) => StepState::Killed { signal },
        (None, None, true) => StepState::Cancelled,
        (None, None, false) => StepState::Failed { code: -1 },
    }
}
