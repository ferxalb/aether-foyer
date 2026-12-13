//! Where a turn's events go. The loop records every fact through a [`Recorder`], which
//! validates it against its own mirror of the turn (the same reducer as the session, so the
//! loop can never record something the log would reject) and hands it to the [`Journal`]: the
//! workspace's session (through a channel) or, in evaluations, a session in memory or on disk.
//!
//! Streamed text is coalesced: one `model.text` record per [`TEXT_BYTES`] or [`TEXT_WAIT`],
//! never one per token. Any other event flushes pending text first, so order is preserved.

use std::time::{Duration, Instant};

use super::provider::Cancel;
use crate::work::event::{Event, StepId};
use crate::work::ids::SessionId;
use crate::work::now_ms;
use crate::work::session::{ProjectRef, WorkSession};
use crate::work::turn::Turn;
use crate::work::turn_event::TurnEvent;

pub const TEXT_BYTES: usize = 1024;
pub const TEXT_WAIT: Duration = Duration::from_millis(100);

pub trait Journal: Send {
    /// Appends one event in order, including completion and recovery facts after expiry.
    /// `Err` means it was not accepted; the loop stops.
    fn record(&mut self, event: Event) -> Result<(), String>;
    /// Returns once every recorded event is durably stored, or why that is not confirmed.
    /// May return early on a stop. The barrier itself may still complete on the writer.
    /// A temporary session returns `Ok` (nothing is stored; the UI says so).
    fn durable(&mut self, cancel: &Cancel) -> Result<(), String>;
    /// A step id not used in the session. The wait may end early on a stop.
    fn next_step(&mut self, cancel: &Cancel) -> Result<StepId, String>;
}

struct Pending {
    request: u32,
    index: u32,
    text: String,
    since: Instant,
}

pub struct Recorder<'a> {
    journal: &'a mut dyn Journal,
    mirror: WorkSession,
    step: StepId,
    pending: Option<Pending>,
    /// Records written, for measurements.
    pub records: u64,
}

impl<'a> Recorder<'a> {
    pub fn new(
        journal: &'a mut dyn Journal,
        session: SessionId,
        project: ProjectRef,
        step: StepId,
    ) -> Self {
        let mut mirror = WorkSession::new(session, project, 0);
        mirror.persistent = false;
        Self {
            journal,
            mirror,
            step,
            pending: None,
            records: 0,
        }
    }

    pub fn step(&self) -> StepId {
        self.step
    }

    pub fn turn(&self) -> &Turn {
        self.mirror
            .step(self.step)
            .and_then(|s| s.turn())
            .expect("the turn was submitted first")
    }

    pub fn journal(&mut self) -> &mut dyn Journal {
        self.journal
    }

    pub fn emit(&mut self, event: Event) -> Result<(), String> {
        self.flush()?;
        self.write(event)
    }

    pub fn turn_event(&mut self, event: TurnEvent) -> Result<(), String> {
        self.emit(Event::Turn(event))
    }

    fn write(&mut self, event: Event) -> Result<(), String> {
        let kind = event.kind();
        self.mirror
            .apply(now_ms(), event.clone())
            .map_err(|r| format!("Foyer refused its own `{kind}` record ({r:?})."))?;
        self.records += 1;
        self.journal.record(event)
    }

    /// Streamed text for block `index` of `request`.
    pub fn text(&mut self, request: u32, index: u32, text: &str) -> Result<(), String> {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.request != request || p.index != index)
        {
            self.flush()?;
        }
        let p = self.pending.get_or_insert_with(|| Pending {
            request,
            index,
            text: String::new(),
            since: Instant::now(),
        });
        p.text.push_str(text);
        if p.text.len() >= TEXT_BYTES || p.since.elapsed() >= TEXT_WAIT {
            self.flush()?;
        }
        Ok(())
    }

    /// Writes buffered text that has waited [`TEXT_WAIT`] (the stream went quiet).
    pub fn flush_if_due(&mut self) -> Result<(), String> {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.since.elapsed() >= TEXT_WAIT)
        {
            return self.flush();
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result<(), String> {
        match self.pending.take() {
            Some(p) if !p.text.is_empty() => self.write(Event::Turn(TurnEvent::ModelText {
                step: self.step,
                request: p.request,
                index: p.index,
                text: p.text,
            })),
            _ => Ok(()),
        }
    }
}

/// A journal that keeps the session in memory (evaluations and tests).
pub struct MemoryJournal {
    pub session: WorkSession,
    /// Called by `durable` (an evaluation can make it fail).
    pub durable_result: Result<(), String>,
}

impl MemoryJournal {
    pub fn new(session: WorkSession) -> Self {
        Self {
            session,
            durable_result: Ok(()),
        }
    }
}

impl Journal for MemoryJournal {
    fn record(&mut self, event: Event) -> Result<(), String> {
        let kind = event.kind();
        self.session
            .apply(now_ms(), event)
            .map_err(|r| format!("The session refused `{kind}` ({r:?})."))
    }

    fn durable(&mut self, _cancel: &Cancel) -> Result<(), String> {
        self.durable_result.clone()
    }

    fn next_step(&mut self, _cancel: &Cancel) -> Result<StepId, String> {
        Ok(self.session.next_step_id())
    }
}
