//! A deterministic provider that replays scripted responses, for tests and the evaluation
//! harness. It records every request it receives so a test can check exactly what the model
//! would have been sent. It never touches a network. Results produced with it are fixture
//! results, never evidence of live-model behavior.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use super::provider::{
    Cancel, Completion, ErrorKind, ModelRequest, ProposedCall, Provider, ProviderError, StreamEvent,
};
use crate::work::turn_event::Usage;

#[derive(Clone, Debug)]
pub enum Reply {
    /// Reported in order.
    Events(Vec<StreamEvent>),
    /// Reports these, then waits until cancelled (a stalled or very long response).
    Hang(Vec<StreamEvent>),
    /// Reported in order, one every `every`: a deliberately paced stream for visual checks.
    Paced(Vec<StreamEvent>, Duration),
}

#[derive(Default)]
pub struct Scripted {
    replies: Mutex<VecDeque<Reply>>,
    seen: Mutex<Vec<ModelRequest>>,
}

impl Scripted {
    pub fn new(replies: Vec<Reply>) -> Self {
        Self {
            replies: Mutex::new(replies.into()),
            seen: Mutex::new(Vec::new()),
        }
    }

    pub fn requests(&self) -> Vec<ModelRequest> {
        self.seen.lock().unwrap().clone()
    }

    #[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
    pub fn remaining(&self) -> usize {
        self.replies.lock().unwrap().len()
    }
}

impl Provider for Scripted {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn accepts_images(&self) -> bool {
        true
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        self.seen.lock().unwrap().push(request.clone());
        let reply = self.replies.lock().unwrap().pop_front();
        match reply {
            None => out(StreamEvent::Failed(ProviderError::new(
                ErrorKind::Protocol,
                "The script has no more responses.",
            ))),
            Some(Reply::Events(events)) => {
                for e in events {
                    if cancel.stop().is_some() {
                        return out(StreamEvent::Failed(cancel.provider_error(true)));
                    }
                    out(e);
                }
            }
            Some(Reply::Paced(events, every)) => {
                for e in events {
                    if cancel.sleep(every) {
                        return out(StreamEvent::Failed(cancel.provider_error(true)));
                    }
                    out(e);
                }
            }
            Some(Reply::Hang(events)) => {
                let partial = !events.is_empty();
                for event in events {
                    if cancel.stop().is_some() {
                        return out(StreamEvent::Failed(cancel.provider_error(partial)));
                    }
                    out(event);
                }
                while !cancel.sleep(Duration::from_millis(20)) {
                    out(StreamEvent::Idle);
                }
                out(StreamEvent::Failed(cancel.provider_error(partial)));
            }
        }
    }
}

/// A tool call for a script: `(provider id, tool name, input)`.
pub type Call<'a> = (&'a str, &'a str, Value);

/// A complete response: text, then tool calls, ending with `stop`.
pub fn response(text: &str, calls: &[Call], stop: &str) -> Reply {
    let mut events = Vec::new();
    let mut content = Vec::new();
    if !text.is_empty() {
        let mid = text
            .char_indices()
            .nth(text.chars().count() / 2)
            .map_or(0, |(i, _)| i);
        for part in [&text[..mid], &text[mid..]] {
            events.push(StreamEvent::Text {
                index: 0,
                text: part.into(),
            });
        }
        content.push(json!({"type": "text", "text": text}));
    }
    for (id, name, input) in calls {
        let index = content.len() as u32;
        events.push(StreamEvent::ToolCall(ProposedCall {
            index,
            id: (*id).into(),
            name: (*name).into(),
            input: Ok(input.clone()),
        }));
        content.push(json!({"type": "tool_use", "id": id, "name": name, "input": input}));
    }
    events.push(StreamEvent::Completed(Completion {
        stop: stop.into(),
        // A script reports no usage: no tokens were spent, so none are shown.
        usage: Usage::default(),
        message: json!({"role": "assistant", "content": content}),
    }));
    Reply::Events(events)
}

/// An answer streamed in pieces of about `chunk` characters, one piece every `every`.
pub fn paced(text: &str, chunk: usize, every: Duration) -> Reply {
    let Reply::Events(done) = answer(text) else { unreachable!() };
    let completed = done.into_iter().last();
    let mut events = Vec::new();
    let mut piece = String::new();
    for c in text.chars() {
        piece.push(c);
        if piece.chars().count() >= chunk && (c == ' ' || c == '\n') {
            events.push(StreamEvent::Text { index: 0, text: std::mem::take(&mut piece) });
        }
    }
    if !piece.is_empty() {
        events.push(StreamEvent::Text { index: 0, text: piece });
    }
    events.extend(completed);
    Reply::Paced(events, every)
}

pub fn answer(text: &str) -> Reply {
    response(text, &[], "end_turn")
}

pub fn tools(text: &str, calls: &[Call]) -> Reply {
    response(text, calls, "tool_use")
}

#[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
pub fn failure(kind: ErrorKind, message: &str, partial_text: &str) -> Reply {
    let mut events = Vec::new();
    if !partial_text.is_empty() {
        events.push(StreamEvent::Text {
            index: 0,
            text: partial_text.into(),
        });
    }
    let mut e = ProviderError::new(kind, message);
    e.partial = !partial_text.is_empty();
    events.push(StreamEvent::Failed(e));
    Reply::Events(events)
}
