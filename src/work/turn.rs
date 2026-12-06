//! The projection of an agent turn: its requests, the visible text and tool calls in the order
//! the model produced them, and the derived state. Built only by the reducer from
//! [`TurnEvent`](super::turn_event::TurnEvent)s; nothing here performs I/O.

use serde_json::Value;

use super::event::StepId;
use super::turn_event::{Authority, CallId, Outcome, Usage};

/// Where a turn is now. Derived, never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnState {
    /// Recorded; no model request yet.
    Submitted,
    /// A request was sent; nothing has arrived for it yet.
    Requesting,
    /// The response is arriving.
    Streaming,
    /// A tool call waits for the user's decision.
    AwaitingApproval,
    /// A tool is running.
    Executing,
    /// Tool results are recorded; the next request has not started.
    Continuing,
    Ended(Outcome),
}

#[derive(Clone, Debug, PartialEq)]
pub enum CallState {
    /// Complete and recorded; no decision yet.
    Proposed,
    /// Not run: malformed, unsupported or not allowed.
    Rejected(String),
    AwaitingApproval {
        binding: String,
    },
    Approved {
        binding: String,
    },
    Declined,
    Running {
        authority: Authority,
    },
    Done {
        authority: Authority,
        ok: bool,
    },
    /// Started, but no result was recorded: it may have partly run.
    Unknown(String),
    /// The turn ended before this call was decided or started: it never ran.
    NotRun,
}

impl CallState {
    pub fn is_open(&self) -> bool {
        matches!(
            self,
            Self::Proposed | Self::AwaitingApproval { .. } | Self::Approved { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub call: CallId,
    pub request: u32,
    /// The provider's id for the call (for continuing the conversation).
    pub provider_id: String,
    pub name: String,
    pub input: Value,
    pub state: CallState,
    /// The command step a shell tool runs as.
    pub command: Option<StepId>,
    /// What the user was shown when asked to allow it.
    pub preview: Option<String>,
    /// What the model reads as the call's result.
    pub result: Option<String>,
    pub proposed_ms: u64,
    pub ended_ms: Option<u64>,
    /// Validated presentation from a successful render call, plus replayed local edits.
    /// The recorded tool input remains immutable for provider conversation continuity.
    pub surface: Option<super::universal::Surface>,
}

/// One block of a response, in the order the model produced it.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Text { index: u32, text: String },
    Call(CallId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelFailure {
    pub kind: String,
    pub message: String,
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub request: u32,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    pub estimate: u64,
    pub items: Vec<Item>,
    pub stop: Option<String>,
    pub usage: Usage,
    /// The provider's complete assistant message, kept opaque.
    pub message: Option<Value>,
    pub failure: Option<ModelFailure>,
}

impl Request {
    pub fn in_flight(&self) -> bool {
        self.ended_ms.is_none()
    }

    /// The visible text of the response so far.
    pub fn text(&self) -> String {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Text { text, .. } => Some(text.as_str()),
                Item::Call(_) => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub kind: String,
    pub path: String,
    pub text: String,
    pub truncated: bool,
}

/// An image the user attached to the turn: identity and metadata only. The bytes are in the
/// content-addressed store (`work::blobs`) under `sha256`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageAttachment {
    pub sha256: String,
    pub media_type: String,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub name: String,
}

/// How a sub-agent ended (cut 005.4.1), as recorded by `agent.ended`.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentEnd {
    pub outcome: Outcome,
    pub reason: String,
    pub result: String,
    pub requests: u32,
    pub calls: u32,
    pub output_tokens: u64,
    /// Tokens the provider reported for the agent's own requests.
    pub usage: Usage,
}

/// A sub-agent of the turn: identity, provenance and, once recorded, its outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentRun {
    pub agent: u32,
    pub parent: u32,
    pub depth: u32,
    pub call: CallId,
    pub task: String,
    /// The model the agent ran on; empty when the record predates it.
    pub model: String,
    pub end: Option<AgentEnd>,
}

impl AgentRun {
    pub fn running(&self) -> bool {
        self.end.is_none()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub text: String,
    pub provider: String,
    pub model: String,
    pub attachments: Vec<Attachment>,
    /// Images attached to the user's instruction, in the order they were attached.
    pub images: Vec<ImageAttachment>,
    pub requests: Vec<Request>,
    pub calls: Vec<ToolCall>,
    /// Sub-agents in start order (empty unless the turn delegated).
    pub agents: Vec<AgentRun>,
    pub cancel_requested: bool,
    pub outcome: Option<(Outcome, String)>,
}

impl Turn {
    pub fn new(text: String, provider: String, model: String) -> Self {
        Self {
            text,
            provider,
            model,
            attachments: Vec::new(),
            images: Vec::new(),
            requests: Vec::new(),
            calls: Vec::new(),
            agents: Vec::new(),
            cancel_requested: false,
            outcome: None,
        }
    }

    pub fn call(&self, call: CallId) -> Option<&ToolCall> {
        self.calls.iter().find(|c| c.call == call)
    }

    pub(super) fn call_mut(&mut self, call: CallId) -> Option<&mut ToolCall> {
        self.calls.iter_mut().find(|c| c.call == call)
    }

    pub fn last_request(&self) -> Option<&Request> {
        self.requests.last()
    }

    pub(super) fn request_mut(&mut self, request: u32) -> Option<&mut Request> {
        self.requests.iter_mut().find(|r| r.request == request)
    }

    pub fn is_open(&self) -> bool {
        self.outcome.is_none()
    }

    pub fn state(&self) -> TurnState {
        if let Some((outcome, _)) = self.outcome {
            return TurnState::Ended(outcome);
        }
        let calls = &self.calls;
        if calls
            .iter()
            .any(|c| matches!(c.state, CallState::Running { .. }))
        {
            return TurnState::Executing;
        }
        if calls
            .iter()
            .any(|c| matches!(c.state, CallState::AwaitingApproval { .. }))
        {
            return TurnState::AwaitingApproval;
        }
        match self.requests.last() {
            None => TurnState::Submitted,
            Some(r) if r.in_flight() && r.items.is_empty() => TurnState::Requesting,
            Some(r) if r.in_flight() => TurnState::Streaming,
            Some(_) => TurnState::Continuing,
        }
    }

    /// Tokens the provider reported over all requests (`None` when none were reported).
    /// What the provider reported for the whole turn: its own requests plus those of every
    /// sub-agent that has ended, each counted once (an agent's usage is recorded when it ends).
    /// A field nobody reported stays `None`.
    pub fn tree_usage(&self) -> Usage {
        let add = |a: Option<u64>, b: Option<u64>| match (a, b) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0).saturating_add(b.unwrap_or(0))),
        };
        let mut all = self.usage();
        for end in self.agents.iter().filter_map(|a| a.end.as_ref()) {
            let u = &end.usage;
            all.input = add(all.input, u.input);
            all.output = add(all.output, u.output);
            all.cache_read = add(all.cache_read, u.cache_read);
            all.cache_write = add(all.cache_write, u.cache_write);
            all.total_input = add(all.total_input, u.total_input);
            all.cache_write_30m = add(all.cache_write_30m, u.cache_write_30m);
            all.cache_write_12h = add(all.cache_write_12h, u.cache_write_12h);
            all.reasoning = add(all.reasoning, u.reasoning);
            all.compaction_input = add(all.compaction_input, u.compaction_input);
            all.compaction_output = add(all.compaction_output, u.compaction_output);
        }
        all
    }

    pub fn usage(&self) -> Usage {
        let sum = |f: fn(&Usage) -> Option<u64>| {
            self.requests
                .iter()
                .filter_map(|r| f(&r.usage))
                .reduce(|a, b| a + b)
        };
        Usage {
            input: sum(|u| u.input),
            output: sum(|u| u.output),
            cache_read: sum(|u| u.cache_read),
            cache_write: sum(|u| u.cache_write),
            total_input: sum(|u| u.total_input),
            cache_write_30m: sum(|u| u.cache_write_30m),
            cache_write_12h: sum(|u| u.cache_write_12h),
            reasoning: sum(|u| u.reasoning),
            compaction_input: sum(|u| u.compaction_input),
            compaction_output: sum(|u| u.compaction_output),
        }
    }
}
