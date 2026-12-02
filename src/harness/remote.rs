//! The loop's side of a turn driven from another thread (the workspace's UI thread).
//!
//! Records travel to the owner of the session through a bounded channel and are applied there
//! in order; the loop does not wait for each one (its own mirror already validated it). It
//! waits only where an answer matters: a durability confirmation before a side effect, a new
//! step id, and the user's decision on an approval. If the owner goes away or refuses, those
//! answers are errors and the loop stops without running anything further.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use super::journal::Journal;
use super::provider::Cancel;
use super::turn_loop::{Ask, Decider, Decision, Ended};
use crate::work::event::{Event, StepId};

pub enum ToOwner {
    Record(Event),
    /// Answer once every record sent so far is durable (or say why not).
    Durable(async_channel::Sender<Result<(), String>>),
    NextStep(async_channel::Sender<StepId>),
    /// The loop finished (`Err`: the journal refused a record).
    Finished(Result<Ended, String>),
}

pub struct ChannelJournal {
    pub tx: async_channel::Sender<ToOwner>,
}

impl ChannelJournal {
    fn send(&self, msg: ToOwner) -> Result<(), String> {
        self.tx
            .send_blocking(msg)
            .map_err(|_| "The session is no longer open.".to_string())
    }
}

impl Journal for ChannelJournal {
    fn record(&mut self, event: Event) -> Result<(), String> {
        self.send(ToOwner::Record(event))
    }

    fn durable(&mut self) -> Result<(), String> {
        let (tx, rx) = async_channel::bounded(1);
        self.send(ToOwner::Durable(tx))?;
        rx.recv_blocking()
            .unwrap_or_else(|_| Err("The session closed before confirming its record.".into()))
    }

    fn next_step(&mut self) -> StepId {
        let (tx, rx) = async_channel::bounded(1);
        if self.send(ToOwner::NextStep(tx)).is_err() {
            return 0; // Step 0 is never valid: the record that uses it is refused.
        }
        rx.recv_blocking().unwrap_or(0)
    }
}

/// Decisions sent by the UI: `(call, decision)`.
pub struct ChannelDecider {
    pub rx: Receiver<(u32, Decision)>,
}

impl Decider for ChannelDecider {
    fn decide(&mut self, ask: &Ask, cancel: &Cancel) -> Decision {
        let call = ask.call;
        loop {
            if cancel.requested() {
                return Decision::Stop;
            }
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                // A decision for another call is stale (it was already settled): ignore it.
                Ok((c, decision)) if c == call => return decision,
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Decision::Stop,
            }
        }
    }
}
