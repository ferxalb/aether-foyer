//! Events of an agent turn (milestone 003), part of the v1 event contract. A turn is a step:
//! one submitted user intent and the model requests and tool calls that follow it. Its JSON
//! encoding is in [`super::codec_turn`]; the rules that order these events are in
//! [`super::reduce_turn`].
//!
//! The log's line order is the only ordering of events. `at` is for display; nothing is
//! ordered or compared by it.

use serde_json::Value;

use super::event::StepId;

/// A tool call's number within its turn, starting at 1. The provider's own id for the call is
/// kept beside it (`tool.proposed` `id`) for continuing the conversation, never as an identity.
pub type CallId = u32;

/// Tokens a provider reported for one request. Unreported values stay `None`, never zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    /// Raw OpenAI prompt total, including cache reads and writes.
    pub total_input: Option<u64>,
    pub cache_write_30m: Option<u64>,
    pub cache_write_12h: Option<u64>,
    /// Reasoning tokens, a part of `output` (never added to it). Only a provider that reports
    /// them separately sets it (OpenAI); Anthropic bills thinking inside `output` and says no more.
    pub reasoning: Option<u64>,
    /// Tokens the provider spent compacting the conversation inside this request: billed, and
    /// not part of `input` and `output` above (Anthropic reports them apart, in
    /// `usage.iterations`). Unreported unless a compaction ran.
    pub compaction_input: Option<u64>,
    pub compaction_output: Option<u64>,
}

/// Who authorized a tool to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Authority {
    /// Foyer's policy: a bounded, read-only tool inside the project.
    Policy,
    /// The user allowed this exact call once.
    User,
    /// The user turned on auto mode and its fixed rules allowed this call.
    Auto,
}

/// How a turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The model finished its response. This is not proof that the work succeeded.
    Completed,
    /// The provider or Foyer failed; the reason says which.
    Failed,
    /// The user stopped it.
    Cancelled,
    /// A limit (requests, tool calls, tokens, context, time, repetition) stopped it.
    BudgetExhausted,
    /// Foyer stopped observing it (quit, crash). Nothing about it ran again.
    Interrupted,
}

impl Outcome {
    pub fn name(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::BudgetExhausted => "budget_exhausted",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            "budget_exhausted" => Self::BudgetExhausted,
            "interrupted" => Self::Interrupted,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TurnEvent {
    /// A local control edit, including after the turn ended; never sent to execution.
    ValueChanged {
        step: StepId,
        call: CallId,
        component: String,
        value: f64,
    },
    /// The user's instruction, to be sent to `provider` with `model`. Opens the turn.
    Submitted {
        step: StepId,
        text: String,
        provider: String,
        model: String,
    },
    /// Context captured for the turn (repository instructions, an attached file): an immutable
    /// copy, so restoring the session shows and sends exactly what was used.
    ContextAttached {
        step: StepId,
        kind: String,
        path: String,
        text: String,
        truncated: bool,
    },
    /// An image the user attached to the turn. Only its identity and metadata are recorded:
    /// the bytes live in the content-addressed store (`work::blobs`) under `sha256`, so the
    /// log stays small and a restored session sends exactly the image it recorded (or says
    /// plainly that the file is gone or damaged).
    ImageAttached {
        step: StepId,
        sha256: String,
        media_type: String,
        bytes: u64,
        width: u32,
        height: u32,
        name: String,
    },
    /// Foyer started model request `request` (1, 2, ...).
    ModelRequested {
        step: StepId,
        request: u32,
        estimate: u64,
    },
    /// Visible response text of content block `index`, in checkpointed chunks.
    ModelText {
        step: StepId,
        request: u32,
        index: u32,
        text: String,
    },
    /// The response is complete. `message` is the provider's own assistant message, kept
    /// opaque so the conversation can continue exactly (it may hold blocks never shown).
    ModelCompleted {
        step: StepId,
        request: u32,
        stop: String,
        usage: Usage,
        message: Value,
    },
    /// The request failed. `partial`: some of its response had already arrived.
    ModelFailed {
        step: StepId,
        request: u32,
        kind: String,
        message: String,
        partial: bool,
    },
    /// A complete tool call the model proposed (block `index` of request `request`).
    ToolProposed {
        step: StepId,
        call: CallId,
        request: u32,
        index: u32,
        id: String,
        name: String,
        input: Value,
    },
    /// Not run: malformed, unsupported or not allowed. The reason goes back to the model.
    ToolRejected {
        step: StepId,
        call: CallId,
        reason: String,
    },
    /// Waiting for the user. `binding` fingerprints exactly what an approval allows;
    /// `preview` is what the user is shown (the command and folder, or the exact diff).
    ToolApprovalRequested {
        step: StepId,
        call: CallId,
        binding: String,
        preview: String,
    },
    /// The user allowed this call once. Valid only with the requested `binding`.
    ToolApproved {
        step: StepId,
        call: CallId,
        binding: String,
    },
    ToolDeclined {
        step: StepId,
        call: CallId,
    },
    /// Execution begins. `command` links the command step a shell tool runs as.
    ToolStarted {
        step: StepId,
        call: CallId,
        authority: Authority,
        command: Option<StepId>,
    },
    /// What actually happened. `result` is what the model reads (bounded).
    ToolCompleted {
        step: StepId,
        call: CallId,
        ok: bool,
        result: String,
    },
    /// The call started but its result was never recorded: it may have partly run.
    ToolUnknown {
        step: StepId,
        call: CallId,
        reason: String,
    },
    /// A sub-agent started (cut 005.4.1). `agent` numbers the turn's agents 1, 2, ... in start
    /// order (0 is the turn itself, which is never recorded as spawned); `parent` is the agent
    /// that started it and `call` that agent's own call number, which names a call of this turn
    /// only when `parent` is 0. Recorded by the turn's loop, never by the user.
    AgentSpawned {
        step: StepId,
        agent: u32,
        parent: u32,
        depth: u32,
        call: CallId,
        task: String,
        /// The model the agent runs on (empty in records written before it was recorded).
        model: String,
    },
    /// A sub-agent ended, once. `result` is its bounded final answer; the counts are what it
    /// used (output tokens are charged: a response that reported none is charged in full).
    /// Recovery records `interrupted` for agents that never ended; nothing restarts them.
    AgentEnded {
        step: StepId,
        agent: u32,
        outcome: Outcome,
        reason: String,
        result: String,
        requests: u32,
        calls: u32,
        output_tokens: u64,
        /// What the provider reported for the agent's own requests (unreported stays `None`).
        usage: Usage,
    },
    Ended {
        step: StepId,
        outcome: Outcome,
        reason: String,
    },
}

impl TurnEvent {
    pub fn step(&self) -> StepId {
        match self {
            Self::ValueChanged { step, .. }
            | Self::Submitted { step, .. }
            | Self::ContextAttached { step, .. }
            | Self::ImageAttached { step, .. }
            | Self::ModelRequested { step, .. }
            | Self::ModelText { step, .. }
            | Self::ModelCompleted { step, .. }
            | Self::ModelFailed { step, .. }
            | Self::ToolProposed { step, .. }
            | Self::ToolRejected { step, .. }
            | Self::ToolApprovalRequested { step, .. }
            | Self::ToolApproved { step, .. }
            | Self::ToolDeclined { step, .. }
            | Self::ToolStarted { step, .. }
            | Self::ToolCompleted { step, .. }
            | Self::ToolUnknown { step, .. }
            | Self::AgentSpawned { step, .. }
            | Self::AgentEnded { step, .. }
            | Self::Ended { step, .. } => *step,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::ValueChanged { .. } => "render.value_changed",
            Self::Submitted { .. } => "turn.submitted",
            Self::ContextAttached { .. } => "context.attached",
            Self::ImageAttached { .. } => "image.attached",
            Self::ModelRequested { .. } => "model.requested",
            Self::ModelText { .. } => "model.text",
            Self::ModelCompleted { .. } => "model.completed",
            Self::ModelFailed { .. } => "model.failed",
            Self::ToolProposed { .. } => "tool.proposed",
            Self::ToolRejected { .. } => "tool.rejected",
            Self::ToolApprovalRequested { .. } => "tool.approval_requested",
            Self::ToolApproved { .. } => "tool.approved",
            Self::ToolDeclined { .. } => "tool.declined",
            Self::ToolStarted { .. } => "tool.started",
            Self::ToolCompleted { .. } => "tool.completed",
            Self::ToolUnknown { .. } => "tool.unknown",
            Self::AgentSpawned { .. } => "agent.spawned",
            Self::AgentEnded { .. } => "agent.ended",
            Self::Ended { .. } => "turn.ended",
        }
    }

    /// The tool call this event is about, if any.
    pub fn call(&self) -> Option<CallId> {
        match self {
            Self::ToolProposed { call, .. }
            | Self::ToolRejected { call, .. }
            | Self::ToolApprovalRequested { call, .. }
            | Self::ToolApproved { call, .. }
            | Self::ToolDeclined { call, .. }
            | Self::ToolStarted { call, .. }
            | Self::ToolCompleted { call, .. }
            | Self::ToolUnknown { call, .. } => Some(*call),
            _ => None,
        }
    }
}
