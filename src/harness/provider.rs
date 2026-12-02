//! What Foyer needs from a model provider, independent of any one API.
//!
//! A provider takes one [`ModelRequest`] and reports its response as [`StreamEvent`]s, in order,
//! ending with exactly one [`StreamEvent::Completed`] or [`StreamEvent::Failed`]. Tool calls are
//! reported only once their block is complete, with their input parsed (or the parse error):
//! a partial tool call is never reported, so it can never be executed.
//!
//! `stream` blocks the calling thread (the agent loop's, never the UI's) and returns promptly
//! after [`Cancel::request`]. Retries are the provider's business only *before* any output
//! arrived ([`StreamEvent::Retrying`] says so); after output, a failure is reported with
//! `partial: true` and nothing is repeated.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::work::turn_event::Usage;

/// A tool as the model sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelRequest {
    pub model: String,
    /// Provider-specific reasoning effort (`low`..`max`), `None` for the provider default.
    pub effort: Option<String>,
    /// The stable system prompt (kept byte-identical across requests for caching).
    pub system: String,
    pub tools: Vec<ToolSpec>,
    /// Conversation in the provider's message format, oldest first. Append-only within a turn.
    pub messages: Vec<Value>,
    pub max_tokens: u32,
}

/// A complete tool call proposed by the model.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposedCall {
    /// Content block index within the response.
    pub index: u32,
    pub id: String,
    pub name: String,
    /// The parsed input, or why it could not be parsed.
    pub input: Result<Value, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    /// The provider's stop reason (`end_turn`, `tool_use`, `max_tokens`, `refusal`, ...).
    pub stop: String,
    pub usage: Usage,
    /// The complete assistant message to send back unchanged when continuing.
    pub message: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// Missing or invalid credentials.
    Auth,
    /// The credentials are valid but not allowed this (or billing/spend limits).
    Permission,
    RateLimited,
    Overloaded,
    /// The request was malformed or too large for the model.
    InvalidRequest,
    Server,
    /// Connection failed or was lost.
    Network,
    /// No data arrived for too long.
    Stalled,
    /// The stream did not follow the protocol.
    Protocol,
    Cancelled,
}

impl ErrorKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::Permission => "permission",
            Self::RateLimited => "rate_limited",
            Self::Overloaded => "overloaded",
            Self::InvalidRequest => "invalid_request",
            Self::Server => "server",
            Self::Network => "network",
            Self::Stalled => "stalled",
            Self::Protocol => "protocol",
            Self::Cancelled => "cancelled",
        }
    }

    /// Worth repeating the same request, if nothing of its response arrived yet.
    pub fn transient(self) -> bool {
        matches!(
            self,
            Self::RateLimited | Self::Overloaded | Self::Server | Self::Network | Self::Stalled
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderError {
    pub kind: ErrorKind,
    pub status: Option<u16>,
    pub message: String,
    /// Some of the response had already been reported.
    pub partial: bool,
    /// The provider's own guidance on when to try again.
    pub retry_after: Option<Duration>,
}

impl ProviderError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            status: None,
            message: message.into(),
            partial: false,
            retry_after: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StreamEvent {
    /// Visible text for content block `index`.
    Text {
        index: u32,
        text: String,
    },
    ToolCall(ProposedCall),
    /// The request failed before any output and will be sent again after `after`.
    Retrying {
        attempt: u32,
        after: Duration,
        reason: String,
    },
    Completed(Completion),
    Failed(ProviderError),
    /// Nothing arrived for a moment (sent periodically while waiting), so buffered text can be
    /// shown without waiting for the next chunk.
    Idle,
}

/// A shared cancel request for one turn.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn request(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn requested(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Sleeps up to `total`, waking early on a cancel. Returns whether it was cancelled.
    pub fn sleep(&self, total: Duration) -> bool {
        let step = Duration::from_millis(50);
        let mut slept = Duration::ZERO;
        while slept < total {
            if self.requested() {
                return true;
            }
            let now = step.min(total - slept);
            std::thread::sleep(now);
            slept += now;
        }
        self.requested()
    }
}

pub trait Provider: Send + Sync {
    /// Stable name recorded with each turn (`anthropic`, `scripted`).
    fn name(&self) -> &'static str;

    /// Sends `request` and reports its response through `out`, ending with exactly one
    /// `Completed` or `Failed`.
    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent));
}
