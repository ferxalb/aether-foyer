//! The session reducer: validates an event against the contract, projects it into steps and
//! appends it to the log. Live events ([`WorkSession::apply`]) go through the output budget;
//! restored events ([`WorkSession::replay`]) are taken as recorded, so replaying a log
//! reproduces it exactly. Replay only rebuilds state: it never starts, signals or re-runs
//! anything.

use super::budget::LOG_HEAD_BYTES;
use super::event::{Event, ExitFacts, Origin, StepId, Stream};
use super::session::{Record, WorkSession};
use super::step::{Step, StepKind, StepState, exit_state};

/// Why an event does not fit the session's log. The session is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    /// Step ids start at 1.
    ZeroStep,
    /// A step with this id already exists.
    DuplicateStep,
    /// No step with this id.
    UnknownStep,
    /// The step is not a running command or turn (it ended, or it is an instruction).
    NotRunning,
    /// A turn event for a step that is not an agent turn.
    NotATurn,
    /// The event does not follow from the turn's state (see `reduce_turn`).
    OutOfOrder,
    /// An approval for something other than what was asked.
    BindingMismatch,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Live,
    Replay,
}

impl WorkSession {
    /// Applies a live event: validates, projects (output within the budget), and logs it.
    pub fn apply(&mut self, at_ms: u64, event: Event) -> Result<(), Rejected> {
        self.reduce(at_ms, event, Mode::Live)
    }

    /// Applies an event read back from storage, exactly as recorded.
    pub fn replay(&mut self, at_ms: u64, event: Event) -> Result<(), Rejected> {
        let step = event.step();
        self.reduce(at_ms, event, Mode::Replay)?;
        self.next_step = self.next_step.max(step);
        Ok(())
    }

    fn validate(&self, event: &Event) -> Result<(), Rejected> {
        let step = event.step();
        if step == 0 {
            return Err(Rejected::ZeroStep);
        }
        let existing = self.step(step);
        if event.opens_step() {
            if existing.is_some() {
                return Err(Rejected::DuplicateStep);
            }
            // An agent's command runs only as the running tool call that named this step.
            return match event {
                Event::CommandStarted {
                    origin: Origin::Agent { turn, call },
                    ..
                }
                | Event::CommandSpawnFailed {
                    origin: Origin::Agent { turn, call },
                    ..
                } if !self.agent_command_fits(*turn, *call, step) => Err(Rejected::OutOfOrder),
                _ => Ok(()),
            };
        }
        if let Event::Turn(turn) = event {
            return self.validate_turn(turn);
        }
        if let (Event::CancelRequested { .. }, Some(s)) = (event, existing)
            && let Some(turn) = s.turn()
        {
            return if turn.is_open() {
                Ok(())
            } else {
                Err(Rejected::NotRunning)
            };
        }
        match existing {
            None => Err(Rejected::UnknownStep),
            Some(s) if s.is_command() && s.state.is_running() => Ok(()),
            Some(_) => Err(Rejected::NotRunning),
        }
    }

    fn reduce(&mut self, at_ms: u64, event: Event, mode: Mode) -> Result<(), Rejected> {
        self.validate(&event)?;
        let keep = match &event {
            Event::Output { step, stream, text } => self.project_output(*step, *stream, text, mode),
            Event::CommandExited { step, exit } => {
                self.end(at_ms, *step, mode, |s| finish(s, at_ms, *exit));
                true
            }
            Event::CommandInterrupted { step, reason } => {
                let state = StepState::Interrupted { reason: *reason };
                self.end(at_ms, *step, mode, |s| {
                    s.output.close();
                    s.state = state;
                });
                true
            }
            Event::Turn(turn) => {
                self.project_turn(at_ms, turn);
                true
            }
            other => {
                self.project_simple(at_ms, other);
                true
            }
        };
        if keep {
            self.log.push(Record { at_ms, event });
        }
        Ok(())
    }

    fn project_simple(&mut self, at_ms: u64, event: &Event) {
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
                let kind = command(line, cwd, environment, *origin);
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
                let kind = command(line, cwd, environment, *origin);
                let state = StepState::NotStarted {
                    error: error.clone(),
                };
                let mut new = Step::new(*step, kind, state, at_ms);
                new.ended_ms = Some(at_ms);
                self.steps.push(new);
            }
            Event::OutputElided { step, bytes } => {
                if let Some(s) = self.step_mut(*step) {
                    s.elided_bytes += bytes;
                    s.output.push_gap(*bytes);
                }
            }
            Event::CancelRequested { step } => {
                if let Some(s) = self.step_mut(*step) {
                    s.cancel_requested = true;
                    if let Some(turn) = s.turn_mut() {
                        turn.cancel_requested = true;
                    }
                }
            }
            Event::Output { .. }
            | Event::CommandExited { .. }
            | Event::CommandInterrupted { .. }
            | Event::Turn(_) => {}
        }
    }

    /// Returns whether the event is logged now (live output past the head waits in the tail).
    fn project_output(&mut self, step: StepId, stream: Stream, text: &str, mode: Mode) -> bool {
        let tailing = self.tails.contains_key(&step);
        let Some(s) = self.step_mut(step) else {
            return false;
        };
        s.output.push(stream, text);
        let len = text.len() as u64;
        if mode == Mode::Replay || (!tailing && s.logged_bytes + len <= LOG_HEAD_BYTES) {
            s.logged_bytes += len;
            return true;
        }
        self.tails.entry(step).or_default().push(stream, text);
        false
    }

    /// Ends a step: live, the kept tail is logged first (behind one `output.elided` gap).
    fn end(&mut self, at_ms: u64, step: StepId, mode: Mode, finish: impl FnOnce(&mut Step)) {
        if mode == Mode::Live {
            self.flush_tail(at_ms, step);
        }
        if let Some(s) = self.step_mut(step) {
            finish(s);
        }
    }

    fn flush_tail(&mut self, at_ms: u64, step: StepId) {
        let Some(tail) = self.tails.remove(&step) else {
            return;
        };
        let (dropped, chunks) = tail.finish();
        if dropped > 0 {
            if let Some(s) = self.step_mut(step) {
                s.elided_bytes += dropped;
            }
            let event = Event::OutputElided {
                step,
                bytes: dropped,
            };
            self.log.push(Record { at_ms, event });
        }
        for (stream, text) in chunks {
            if let Some(s) = self.step_mut(step) {
                s.logged_bytes += text.len() as u64;
            }
            let event = Event::Output { step, stream, text };
            self.log.push(Record { at_ms, event });
        }
    }
}

fn finish(step: &mut Step, at_ms: u64, exit: ExitFacts) {
    step.output.close();
    step.exit = Some(exit);
    step.ended_ms = Some(at_ms);
    step.state = exit_state(exit, step.cancel_requested);
}

fn command(line: &str, cwd: &str, environment: &str, origin: super::Origin) -> StepKind {
    StepKind::Command {
        line: line.into(),
        cwd: cwd.into(),
        environment: environment.into(),
        origin,
    }
}
