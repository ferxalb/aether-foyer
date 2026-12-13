//! What Foyer needs from a model provider, independent of any one API.
//!
//! A provider takes one [`ModelRequest`] and reports its response as [`StreamEvent`]s, in order,
//! ending with exactly one [`StreamEvent::Completed`] or [`StreamEvent::Failed`]. Tool calls are
//! reported only once their block is complete, with their input parsed (or the parse error):
//! a partial tool call is never reported, so it can never be executed.
//!
//! `stream` blocks the calling thread (the agent loop's, never the UI's) and returns promptly
//! when the turn deadline expires or after [`Cancel::request`]. Retries are the provider's business only *before* any output
//! arrived ([`StreamEvent::Retrying`] says so); after output, a failure is reported with
//! `partial: true` and nothing is repeated.

use std::time::Duration;

use serde_json::Value;

pub use super::deadline::{Cancel, Stop};

use crate::work::turn_event::Usage;

/// The content block in which the OpenAI adapter keeps a Responses reasoning item in the shared
/// transcript (`{"type": "openai_reasoning", "item": {...}}`). Another provider's adapter
/// leaves it out of its requests, and nothing invalidates it, unlike Anthropic's thinking.
pub const OPENAI_REASONING: &str = "openai_reasoning";

/// The content block in which the OpenAI adapter keeps the `compaction` item of the Responses
/// API (`{"type": "openai_compaction", "item": {"type": "compaction", "id", "encrypted_content"}}`),
/// exactly as received. Anthropic's compaction block is kept as it is, with its own type.
pub const OPENAI_COMPACTION: &str = "openai_compaction";
/// The type of Anthropic's compaction content block.
pub const ANTHROPIC_COMPACTION: &str = "compaction";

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
    Deadline,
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
            Self::Deadline => "budget_exhausted",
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

pub trait Provider: Send + Sync {
    /// Stable name recorded with each turn (`anthropic`, `scripted`).
    fn name(&self) -> &'static str;

    /// Where requests are sent: scheme, host and port, never the path or a credential. Two
    /// providers that share a name but not an endpoint (two compatible servers) are different
    /// destinations for project data. Defaults to the provider's name.
    fn endpoint(&self) -> String {
        self.name().into()
    }

    /// Whether the provider takes `image` content blocks. False unless it says so: an image is
    /// never sent to a provider that has not declared it can read one.
    fn accepts_images(&self) -> bool {
        false
    }

    /// Sends `request` and reports its response through `out`, ending with exactly one
    /// `Completed` or `Failed`.
    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent));
}

/// The origin (`scheme://host[:port]`, lowercase) of a request URL; empty if it is not one.
pub fn origin(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return String::new();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A credential in the URL is not part of where it goes.
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase()
    )
}

impl Cancel {
    pub(crate) fn provider_error(&self, partial: bool) -> ProviderError {
        let stop = self.stop().expect("a stop was observed");
        let kind = match stop {
            Stop::User => ErrorKind::Cancelled,
            Stop::Deadline => ErrorKind::Deadline,
        };
        let mut error = ProviderError::new(kind, stop.reason());
        error.partial = partial;
        error
    }
}
