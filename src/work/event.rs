//! The work-session event contract, version [`EVENT_VERSION`].
//!
//! Events are facts, appended in order and never edited. A command's lifecycle is
//! `command.started` (or `command.spawn_failed`), any number of `output` events, an optional
//! `cancel.requested`, then exactly one `command.exited`. An instruction is a single
//! `instruction.recorded` event: with no model provider configured it is never executed.
//!
//! Changing the meaning of a field or removing one requires a new version; adding an event
//! type or an optional field does not.

use serde_json::{Value, json};

pub const EVENT_VERSION: u32 = 1;

/// A step's id, unique within its session.
pub type StepId = u32;

/// Who authorized an action. Only the user can start commands in this version; a future
/// provider-proposed command will carry its own origin and require explicit approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    User,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// How a process ended, as reported by the operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitFacts {
    /// Exit status when the process exited normally.
    pub code: Option<i32>,
    /// Terminating signal when it did not.
    pub signal: Option<i32>,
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
    /// Output that arrived but was not kept in the log (the per-step log budget was spent).
    OutputElided {
        step: StepId,
        bytes: usize,
    },
    CancelRequested {
        step: StepId,
    },
    CommandExited {
        step: StepId,
        exit: ExitFacts,
    },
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
            | Self::CommandExited { step, .. } => *step,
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
        }
    }

    /// One JSON object per event: `{"v", "at", "type", "step", ...fields}`.
    pub fn to_json(&self, at_ms: u64) -> Value {
        let mut value = json!({
            "v": EVENT_VERSION,
            "at": at_ms,
            "type": self.kind(),
            "step": self.step(),
        });
        let fields = match self {
            Self::InstructionRecorded { text, .. } => json!({ "text": text, "provider": null }),
            Self::CommandStarted {
                line,
                cwd,
                environment,
                origin,
                pid,
                ..
            } => json!({
                "line": line, "cwd": cwd, "environment": environment,
                "origin": origin_name(*origin), "pid": pid,
            }),
            Self::CommandSpawnFailed {
                line,
                cwd,
                environment,
                origin,
                error,
                ..
            } => json!({
                "line": line, "cwd": cwd, "environment": environment,
                "origin": origin_name(*origin), "error": error,
            }),
            Self::Output { stream, text, .. } => json!({
                "stream": match stream { Stream::Stdout => "stdout", Stream::Stderr => "stderr" },
                "text": text,
            }),
            Self::OutputElided { bytes, .. } => json!({ "bytes": bytes }),
            Self::CancelRequested { .. } => json!({}),
            Self::CommandExited { exit, .. } => json!({ "code": exit.code, "signal": exit.signal }),
        };
        if let (Value::Object(target), Value::Object(extra)) = (&mut value, fields) {
            target.extend(extra);
        }
        value
    }
}

fn origin_name(origin: Origin) -> &'static str {
    match origin {
        Origin::User => "user",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_carries_version_type_and_fields() {
        let event = Event::CommandExited {
            step: 3,
            exit: ExitFacts {
                code: Some(2),
                signal: None,
            },
        };
        let value = event.to_json(42);
        assert_eq!(value["v"], 1);
        assert_eq!(value["at"], 42);
        assert_eq!(value["type"], "command.exited");
        assert_eq!(value["step"], 3);
        assert_eq!(value["code"], 2);
        assert!(value["signal"].is_null());
    }

    #[test]
    fn instruction_records_that_no_provider_received_it() {
        let value = Event::InstructionRecorded {
            step: 0,
            text: "explain".into(),
        }
        .to_json(1);
        assert_eq!(value["type"], "instruction.recorded");
        assert!(value["provider"].is_null());
    }

    #[test]
    fn command_started_names_origin_and_environment() {
        let value = Event::CommandStarted {
            step: 1,
            line: "ls".into(),
            cwd: "/tmp".into(),
            environment: "local".into(),
            origin: Origin::User,
            pid: 7,
        }
        .to_json(0);
        assert_eq!(value["origin"], "user");
        assert_eq!(value["environment"], "local");
        assert_eq!(value["pid"], 7);
    }
}
