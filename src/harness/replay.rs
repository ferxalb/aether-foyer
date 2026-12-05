//! Which preserved reasoning a request may send back to the provider.
//!
//! Providers hand back opaque reasoning state that only they can read: Anthropic's signed
//! `thinking` / `redacted_thinking` blocks and OpenAI's `openai_reasoning` items (a Responses
//! reasoning item with its `encrypted_content`). The log keeps every one of them exactly as
//! received, so a restored session holds the same state as the live one. What a request
//! *replays* is decided here, per block, from facts that are recorded in the log:
//!
//! * state is replayed only to the provider and model that produced it ([`Origin`], the
//!   `provider` and `model` of the turn's `turn.submitted`). Another model, or another
//!   provider, cannot read it, and a replay it cannot read is a request the provider refuses;
//! * Anthropic thinking is also bound to the conversation before it, so it is replayed only
//!   while the context window has not moved since it was produced (`context_window.rs`);
//! * OpenAI reasoning is not bound to the conversation (with `store: false` the encrypted item
//!   is the whole state), so a moving window does not invalidate it;
//! * visible text and tool calls are never touched: only the incompatible blocks are removed,
//!   from the messages that carry them, and nothing else in the history changes.
//!
//! The decision is a pure function of the recorded turns, so it is the same live and after a
//! restore, and nothing is stored for it.

use serde_json::{Value, json};

use super::provider::OPENAI_REASONING;
use crate::work::turn::Turn;

/// Who produced a turn's responses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    provider: String,
    model: String,
}

impl Origin {
    pub fn of(turn: &Turn) -> Self {
        Self {
            provider: turn.provider.clone(),
            model: turn.model.clone(),
        }
    }
}

/// What an assistant message says when no content is left to replay.
pub(super) const NO_CONTENT: &str = "[Foyer: this response had no visible content.]";

/// Whether `block` may be replayed: `same_origin` is the provider and model that produced it
/// being the ones asked now, `same_window` the context window being the one it was produced in.
pub fn replayable(block: &Value, same_origin: bool, same_window: bool) -> bool {
    match block["type"].as_str() {
        Some("thinking" | "redacted_thinking") => same_origin && same_window,
        Some(OPENAI_REASONING) => same_origin,
        _ => true,
    }
}

/// The assistant `message` as it is replayed: without the reasoning blocks that are not valid
/// for this request. A message with nothing to remove is returned as it is, byte for byte.
pub fn replay(message: &Value, same_origin: bool, same_window: bool) -> Value {
    let mut out = message.clone();
    if let Some(content) = out["content"].as_array_mut() {
        let before = content.len();
        content.retain(|b| replayable(b, same_origin, same_window));
        if content.len() != before && content.is_empty() {
            content.push(json!({"type": "text", "text": NO_CONTENT}));
        }
    }
    out
}
