//! A scripted provider whose reply is a function of the request, so agents running at the same
//! time each get their own script. Every response can report fixed token counts (what a
//! provider would report, not a measurement), and every request can take a fixed time (a
//! stand-in for model latency, so concurrency shows in wall time). Nothing here says how a
//! live model behaves.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::harness::provider::{Cancel, ModelRequest, Provider, StreamEvent};
use crate::harness::scripted::{Reply, Scripted};
use crate::work::turn_event::Usage;

/// Tokens each scripted response reports.
pub const REPORTED_INPUT: u64 = 1_000;
pub const REPORTED_OUTPUT: u64 = 50;

type Decide = Box<dyn Fn(&ModelRequest) -> Reply + Send + Sync>;

pub struct Brain {
    decide: Decide,
    seen: Mutex<Vec<ModelRequest>>,
    active: AtomicUsize,
    peak: AtomicUsize,
    delay: Duration,
    endpoint: &'static str,
}

impl Brain {
    pub fn new(
        delay_ms: u64,
        decide: impl Fn(&ModelRequest) -> Reply + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::at("scripted", delay_ms, decide)
    }

    /// A provider of the same kind living at another endpoint (another destination).
    pub fn at(
        endpoint: &'static str,
        delay_ms: u64,
        decide: impl Fn(&ModelRequest) -> Reply + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            decide: Box::new(decide),
            seen: Mutex::new(Vec::new()),
            active: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            delay: Duration::from_millis(delay_ms),
            endpoint,
        })
    }

    pub fn requests(&self) -> Vec<ModelRequest> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The most requests in the provider at the same moment.
    pub fn peak(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }
}

/// Reports the fixed counts on a response that completes.
fn reporting(reply: Reply) -> Reply {
    match reply {
        Reply::Events(mut events) => {
            if let Some(StreamEvent::Completed(done)) = events.last_mut() {
                done.usage = Usage {
                    input: Some(REPORTED_INPUT),
                    output: Some(REPORTED_OUTPUT),
                    ..Usage::default()
                };
            }
            Reply::Events(events)
        }
        other => other,
    }
}

impl Provider for Brain {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn endpoint(&self) -> String {
        self.endpoint.into()
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(request.clone());
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        if !self.delay.is_zero() && cancel.sleep(self.delay) {
            out(StreamEvent::Failed(cancel.provider_error(false)));
        } else {
            let reply = reporting((self.decide)(request));
            Scripted::new(vec![reply]).stream(request, cancel, out);
        }
        self.active.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn is_child(r: &ModelRequest) -> bool {
    r.messages[0].to_string().contains("read-only sub-agent")
}

/// Assistant messages already in the conversation: 0 for an agent's first request.
pub fn round(r: &ModelRequest) -> usize {
    r.messages
        .iter()
        .filter(|m| m["role"] == "assistant")
        .count()
}

/// The task a sub-agent was given (`Task: ...`, up to the end of the text).
pub fn task(r: &ModelRequest) -> String {
    let all = r.messages[0].to_string();
    let from = all.find("Task: ").map_or(0, |i| i + 6);
    all[from..]
        .split('"')
        .next()
        .unwrap_or_default()
        .to_string()
}

/// The last message of the conversation: the tool results just sent.
pub fn results(r: &ModelRequest) -> String {
    r.messages.last().map(|m| m.to_string()).unwrap_or_default()
}
