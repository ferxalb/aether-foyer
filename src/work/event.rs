//! The work-session event contract, version [`EVENT_VERSION`]. The JSON encoding is in
//! [`super::codec`].
//!
//! Events are facts, appended in order and never edited. A command's lifecycle is
//! `command.started` (or `command.spawn_failed`), any number of `output` events (with at most one
//! `output.elided` gap), an optional `cancel.requested`, then exactly one end: `command.exited`
//! (the operating system reported it) or `command.interrupted` (Foyer stopped observing it and
//! does not know how it ended). An instruction is a single `instruction.recorded` event: with
//! no model provider configured it is never sent or executed.
//!
//! Changing the meaning of a field or removing one requires a new version; adding an event
//! type or an optional field does not.

pub use super::turn_event::{CallId, TurnEvent};

pub const EVENT_VERSION: u32 = 1;

/// A step's id, unique within its session.
pub type StepId = u32;

/// Who started a command: the user, or an agent turn's tool call (which only runs with an
/// authority recorded in that turn: see `tool.started`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    User,
    /// Tool call `call` of turn `turn` (milestone 003).
    Agent {
        turn: StepId,
        call: CallId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// How a process ended, as reported by the operating system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExitFacts {
    /// Exit status when the process exited normally.
    pub code: Option<i32>,
    /// Terminating signal when it did not.
    pub signal: Option<i32>,
    /// Foyer sent SIGKILL to the process group because SIGTERM had not ended it. Optional in
    /// JSON (absent means false).
    pub forced: bool,
    /// After a cancel, members of the process group were still alive when Foyer stopped waiting
    /// for them (they could not be stopped within the deadline). Optional in JSON (absent means
    /// false). Added in milestone 003.
    pub lingering: bool,
}

/// Why Foyer stopped observing a command before seeing it end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interruption {
    /// Foyer was quitting: it sent SIGKILL to the command's process group and stopped
    /// observing. The exit itself was not seen.
    Quit,
    /// No end was recorded: Foyer stopped unexpectedly (crash, forced quit, power loss) or the
    /// record was lost. Written when the session is next restored. Nothing is known about the
    /// process, and Foyer does not signal its recorded pid, which may belong to another process.
    Unobserved,
}

impl Interruption {
    pub fn name(self) -> &'static str {
        match self {
            Self::Quit => "quit",
            Self::Unobserved => "unobserved",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "quit" => Some(Self::Quit),
            "unobserved" => Some(Self::Unobserved),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    InstructionRecorded {
        step: StepId,
        text: String,
    },
    CommandStarted {
        step: StepId,
        line: String,
        cwd: String,
        environment: String,
        origin: Origin,
        pid: u32,
    },
    CommandSpawnFailed {
        step: StepId,
        line: String,
        cwd: String,
        environment: String,
        origin: Origin,
        error: String,
    },
    Output {
        step: StepId,
        stream: Stream,
        text: String,
    },
    /// Output that arrived but was not kept, at the place where it was left out (between the
    /// kept beginning and the kept end of a step's output).
    OutputElided {
        step: StepId,
        bytes: u64,
    },
    CancelRequested {
        step: StepId,
    },
    CommandExited {
        step: StepId,
        exit: ExitFacts,
    },
    CommandInterrupted {
        step: StepId,
        reason: Interruption,
    },
    /// An agent turn's events (milestone 003); see [`TurnEvent`].
    Turn(TurnEvent),
}

impl Event {
    pub fn step(&self) -> StepId {
        match self {
            Self::InstructionRecorded { step, .. }
            | Self::CommandStarted { step, .. }
            | Self::CommandSpawnFailed { step, .. }
            | Self::Output { step, .. }
            | Self::OutputElided { step, .. }
            | Self::CancelRequested { step }
            | Self::CommandExited { step, .. }
            | Self::CommandInterrupted { step, .. } => *step,
            Self::Turn(event) => event.step(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::InstructionRecorded { .. } => "instruction.recorded",
            Self::CommandStarted { .. } => "command.started",
            Self::CommandSpawnFailed { .. } => "command.spawn_failed",
            Self::Output { .. } => "output",
            Self::OutputElided { .. } => "output.elided",
            Self::CancelRequested { .. } => "cancel.requested",
            Self::CommandExited { .. } => "command.exited",
            Self::CommandInterrupted { .. } => "command.interrupted",
            Self::Turn(event) => event.kind(),
        }
    }

    /// Events that open a new step.
    pub fn opens_step(&self) -> bool {
        matches!(
            self,
            Self::InstructionRecorded { .. }
                | Self::CommandStarted { .. }
                | Self::CommandSpawnFailed { .. }
                | Self::Turn(TurnEvent::Submitted { .. })
        )
    }
}
