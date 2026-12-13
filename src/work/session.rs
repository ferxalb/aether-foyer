//! A work session: identity, the project it belongs to, and the projection of its event log
//! into steps.
//!
//! [`WorkSession::apply`] (live) and [`WorkSession::replay`] (restoring a stored log) are the
//! only ways state changes; both validate the event against the contract first (see
//! [`super::reduce`]). Nothing here starts processes, touches the disk or knows about GPUI.

use std::collections::HashMap;

use serde_json::Value;

use super::budget::Tail;
use super::codec::{SessionHeader, encode, encode_header};
use super::event::{CallId, Event, Interruption, StepId};
pub use super::ids::{ProjectUid, SessionId};
pub use super::step::{Step, StepKind, StepState};
use super::turn::CallState;
use super::turn_event::{Outcome, TurnEvent};

const TITLE_CHARS: usize = 48;

/// The project a session belongs to, as it was when the session was created. The uid decides;
/// the name and folder let history be shown and reattached if the uid is ever lost.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectRef {
    pub uid: ProjectUid,
    pub name: String,
    pub path: Option<String>,
}

/// What the navigation shows for a session; derived, never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionStatus {
    Empty,
    Running,
    /// The latest command failed.
    Failed,
    /// The latest command was interrupted: how it ended is unknown.
    Interrupted,
    /// The latest command finished (succeeded or was cancelled).
    Done,
    /// Only instructions, none sent: nothing has run or finished.
    Recorded,
}

pub struct Record {
    pub at_ms: u64,
    pub event: Event,
}

/// Records that were found in a stored log but not applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    /// Unreadable, newer or unknown records, kept on disk unchanged.
    pub unsupported: usize,
    /// Readable records that contradict the log before them (for example output for a step that
    /// never started).
    pub rejected: usize,
    /// The last line was cut off, as by an interrupted write.
    pub incomplete: bool,
}

impl Skipped {
    pub fn any(&self) -> bool {
        self.unsupported > 0 || self.rejected > 0 || self.incomplete
    }
}

pub struct WorkSession {
    pub id: SessionId,
    pub project: ProjectRef,
    pub created_ms: u64,
    /// Saved to disk. Temporary sessions live only in memory.
    pub persistent: bool,
    /// What restoring this session from disk could not apply.
    pub skipped: Skipped,
    pub(super) log: Vec<Record>,
    /// Records `[..saved]` have been handed to storage.
    saved: usize,
    pub(super) steps: Vec<Step>,
    pub(super) next_step: StepId,
    /// Live output past the log's head, per running step (see [`super::budget`]).
    pub(super) tails: HashMap<StepId, Tail>,
}

impl WorkSession {
    pub fn new(id: SessionId, project: ProjectRef, created_ms: u64) -> Self {
        Self {
            id,
            project,
            created_ms,
            persistent: true,
            skipped: Skipped::default(),
            log: Vec::new(),
            saved: 0,
            steps: Vec::new(),
            next_step: 0,
            tails: HashMap::new(),
        }
    }

    pub fn header(&self) -> SessionHeader {
        SessionHeader {
            id: self.id,
            created_ms: self.created_ms,
            project: self.project.clone(),
        }
    }

    /// A step id never used in this session, including restored steps.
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

    pub(super) fn step_mut(&mut self, id: StepId) -> Option<&mut Step> {
        self.steps.iter_mut().find(|s| s.id == id)
    }

    /// Every record applied, in order (the presentation reads only those it has not seen).
    pub fn records(&self) -> &[Record] {
        &self.log
    }

    /// Records not yet handed to storage.
    pub fn unsaved(&self) -> &[Record] {
        &self.log[self.saved..]
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.log.len();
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

    /// When something last happened in the session.
    pub fn updated_ms(&self) -> u64 {
        self.log.last().map_or(self.created_ms, |r| r.at_ms)
    }

    pub fn status(&self) -> SessionStatus {
        if self.steps.iter().any(|s| s.state.is_running()) {
            return SessionStatus::Running;
        }
        match self
            .steps
            .iter()
            .rev()
            .find(|s| s.is_command() || s.turn().is_some())
        {
            Some(step) if step.state.is_failure() => SessionStatus::Failed,
            Some(step)
                if matches!(
                    step.state,
                    StepState::Interrupted { .. }
                        | StepState::TurnEnded(crate::work::turn_event::Outcome::Interrupted)
                ) =>
            {
                SessionStatus::Interrupted
            }
            Some(_) => SessionStatus::Done,
            None if self.steps.is_empty() => SessionStatus::Empty,
            None => SessionStatus::Recorded,
        }
    }

    pub fn running_steps(&self) -> impl Iterator<Item = StepId> + '_ {
        self.steps
            .iter()
            .filter(|s| s.state.is_running())
            .map(|s| s.id)
    }

    /// Records an interruption for every step still running (see [`Interruption`]): commands
    /// first (an agent's command included), then open turns, whose running tool calls are
    /// recorded as `tool.unknown` (they may have partly run) and whose undecided or approved
    /// calls end as not run. Nothing is started, signalled or repeated.
    pub fn interrupt_running(&mut self, at_ms: u64, reason: Interruption) {
        let running: Vec<StepId> = self.running_steps().collect();
        for step in running.iter().copied() {
            if self.step(step).is_some_and(|s| s.is_command()) {
                // Running commands are valid targets by construction.
                let _ = self.apply(at_ms, Event::CommandInterrupted { step, reason });
            }
        }
        for step in running {
            self.interrupt_turn(at_ms, step, reason);
        }
    }

    fn interrupt_turn(&mut self, at_ms: u64, step: StepId, reason: Interruption) {
        let why = match reason {
            Interruption::Quit => "Foyer quit while this turn was running.",
            Interruption::Unobserved => "Foyer stopped unexpectedly while this turn was running.",
        };
        self.close_turn(at_ms, step, Outcome::Interrupted, why, reason);
    }

    /// Ends an open turn that its loop can no longer end: its running commands are recorded
    /// as interrupted, its running calls as unknown (they may have partly run), and the rest
    /// as not run. Nothing is signalled or repeated.
    pub fn close_turn(
        &mut self,
        at_ms: u64,
        step: StepId,
        outcome: Outcome,
        why: &str,
        reason: Interruption,
    ) {
        let Some(turn) = self
            .step(step)
            .and_then(|s| s.turn())
            .filter(|t| t.is_open())
        else {
            return;
        };
        let running: Vec<CallId> = turn
            .calls
            .iter()
            .filter(|c| matches!(c.state, CallState::Running { .. }))
            .map(|c| c.call)
            .collect();
        let commands: Vec<StepId> = self
            .steps
            .iter()
            .filter(|s| s.state.is_running() && s.agent_origin().is_some_and(|(t, _)| t == step))
            .map(|s| s.id)
            .collect();
        for command in commands {
            let _ = self.apply(
                at_ms,
                Event::CommandInterrupted {
                    step: command,
                    reason,
                },
            );
        }
        for call in running {
            let event = TurnEvent::ToolUnknown {
                step,
                call,
                reason: reason.name().into(),
            };
            let _ = self.apply(at_ms, Event::Turn(event));
        }
        // Sub-agents that never recorded an end are interrupted, newest first; nothing
        // restarts them (cut 005.4.1).
        let agents: Vec<u32> = self
            .step(step)
            .and_then(|s| s.turn())
            .map(|t| {
                t.agents
                    .iter()
                    .rev()
                    .filter(|a| a.running())
                    .map(|a| a.agent)
                    .collect()
            })
            .unwrap_or_default();
        for agent in agents {
            let event = TurnEvent::AgentEnded {
                step,
                agent,
                outcome: Outcome::Interrupted,
                reason: reason.name().into(),
                result: String::new(),
                requests: 0,
                calls: 0,
                output_tokens: 0,
                usage: Default::default(),
            };
            let _ = self.apply(at_ms, Event::Turn(event));
        }
        let ended = TurnEvent::Ended {
            step,
            outcome,
            reason: why.into(),
        };
        let _ = self.apply(at_ms, Event::Turn(ended));
    }

    /// The session as JSON Lines: the header, then one versioned event per line.
    pub fn export_jsonl(&self) -> String {
        let header = encode_header(&self.header(), Some(&self.title()));
        std::iter::once(header)
            .chain(self.log.iter().map(|r| encode(&r.event, r.at_ms)))
            .map(|v: Value| v.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
