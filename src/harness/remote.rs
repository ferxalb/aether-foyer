//! The loop's side of a turn driven from another thread (the workspace's UI thread).
//!
//! Records travel to the owner of the session through a bounded channel and are applied there
//! in order. The bounded queue can delay delivery of required records, including final facts.
//! The loop waits for replies only where an answer matters: a durability confirmation before a side effect, a new
//! step id, and the user's decision on an approval. If the owner goes away or refuses, those
//! answers are errors and the loop stops without running anything further.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use super::journal::Journal;
use super::provider::Cancel;
use super::turn_loop::{Ask, Decider, Decision, Ended};
use crate::work::event::{Event, StepId};

pub enum ToOwner {
    Record(Box<Event>),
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
        self.send(ToOwner::Record(Box::new(event)))
    }

    fn durable(&mut self, cancel: &Cancel) -> Result<(), String> {
        self.query(cancel, ToOwner::Durable)?
    }

    fn next_step(&mut self, cancel: &Cancel) -> Result<StepId, String> {
        self.query(cancel, ToOwner::NextStep)
    }
}

const JOURNAL_POLL: Duration = Duration::from_millis(5);

impl ChannelJournal {
    fn query<T>(
        &self,
        cancel: &Cancel,
        message: impl FnOnce(async_channel::Sender<T>) -> ToOwner,
    ) -> Result<T, String> {
        let (tx, rx) = async_channel::bounded(1);
        let mut msg = message(tx);
        loop {
            cancel.check()?;
            match self.tx.try_send(msg) {
                Ok(()) => break,
                Err(async_channel::TrySendError::Full(returned)) => msg = returned,
                Err(async_channel::TrySendError::Closed(_)) => return Err(closed()),
            }
            cancel.sleep(JOURNAL_POLL);
        }
        loop {
            cancel.check()?;
            match rx.try_recv() {
                Ok(reply) => {
                    cancel.check()?;
                    return Ok(reply);
                }
                Err(async_channel::TryRecvError::Closed) => return Err(closed()),
                Err(async_channel::TryRecvError::Empty) => {
                    cancel.sleep(JOURNAL_POLL);
                }
            }
        }
    }
}

fn closed() -> String {
    "The session is no longer open.".into()
}

/// Decisions sent by the UI: `(call, decision)`.
pub struct ChannelDecider {
    pub rx: Receiver<(u32, Decision)>,
}

impl Decider for ChannelDecider {
    fn decide(&mut self, ask: &Ask, cancel: &Cancel) -> Decision {
        let call = ask.call;
        loop {
            if cancel.stop().is_some() {
                return Decision::Stop;
            }
            match self
                .rx
                .recv_timeout(cancel.wait_at_most(Duration::from_millis(50)))
            {
                // A decision for another call is stale (it was already settled): ignore it.
                Ok((c, decision)) if c == call => {
                    return if cancel.stop().is_some() {
                        Decision::Stop
                    } else {
                        decision
                    };
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Decision::Stop,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_abandon_late_replies_and_never_enqueue_after_expiry() {
        let clock = Cancel::manual();
        let budget = Duration::from_secs(1);
        let cancel = clock.with_budget(budget);
        let (tx, rx) = async_channel::bounded(1);
        let mut journal = ChannelJournal { tx };
        std::thread::scope(|scope| {
            let owner = scope.spawn(|| {
                let ToOwner::Durable(ack) = rx.recv_blocking().unwrap() else {
                    panic!("expected a barrier");
                };
                clock.advance(budget);
                ack
            });
            assert_eq!(
                journal.durable(&cancel).unwrap_err(),
                cancel.stop().unwrap().reason()
            );
            let ack = owner.join().unwrap();
            assert!(ack.try_send(Ok(())).is_err());
            assert!(journal.next_step(&cancel).is_err());
            assert!(rx.is_empty());
        });
    }

    #[test]
    fn an_approval_already_in_the_queue_cannot_beat_expiry() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send((1, Decision::Allow("binding".into()))).unwrap();
        let cancel = Cancel::default().with_budget(Duration::ZERO);
        let ask = Ask {
            call: 1,
            binding: "binding",
            tool: "edit_file",
            input: &serde_json::Value::Null,
            preview: "",
        };
        assert_eq!(ChannelDecider { rx }.decide(&ask, &cancel), Decision::Stop);
        assert!(!cancel.requested());
    }
}
