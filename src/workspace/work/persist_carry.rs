//! Masking context for saved output. Output arrives in chunks cut wherever a read ended, so
//! a secret can straddle two records. Each running step keeps a [`Carry`] per stream while its
//! records are encoded, so the part that completes a secret is masked (see `redact::Carry`).

use std::collections::HashMap;

use crate::work::codec;
use crate::work::event::{Event, StepId, Stream};
use crate::work::ids::SessionId;
use crate::work::redact::Carry;
use crate::work::session::Record;

#[derive(Default)]
pub(super) struct Carries(HashMap<(SessionId, StepId, bool), Carry>);

impl Carries {
    /// The JSON line for `record`, with output masked given the chunks before it.
    pub(super) fn line(&mut self, session: SessionId, record: &Record) -> String {
        match &record.event {
            Event::Output { step, stream, text } => {
                let stderr = matches!(stream, Stream::Stderr);
                let carry = self.0.entry((session, *step, stderr)).or_default();
                let event = Event::Output {
                    step: *step,
                    stream: *stream,
                    text: carry.next(text).into_owned(),
                };
                codec::encode(&event, record.at_ms).to_string()
            }
            Event::CommandExited { step, .. }
            | Event::CommandSpawnFailed { step, .. }
            | Event::CommandInterrupted { step, .. } => {
                self.0.retain(|key, _| !(key.0 == session && key.1 == *step));
                codec::encode(&record.event, record.at_ms).to_string()
            }
            other => codec::encode(other, record.at_ms).to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(step: StepId, text: &str) -> Record {
        Record {
            at_ms: 1,
            event: Event::Output {
                step,
                stream: Stream::Stdout,
                text: text.into(),
            },
        }
    }

    #[test]
    fn a_secret_split_across_saved_records_is_masked_in_the_second() {
        let mut carries = Carries::default();
        let id = SessionId(7);
        carries.line(id, &output(1, "export API_KEY="));
        let second = carries.line(id, &output(1, "hunter2\n"));
        assert!(!second.contains("hunter2"), "{second}");
        assert!(second.contains("[redacted]"), "{second}");
    }

    #[test]
    fn steps_do_not_share_context() {
        let mut carries = Carries::default();
        let id = SessionId(7);
        carries.line(id, &output(1, "export API_KEY="));
        let other = carries.line(id, &output(2, "hunter2\n"));
        assert!(other.contains("hunter2"), "{other}");
    }
}
