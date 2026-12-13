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
//! * OpenAI reasoning is bound to the conversation on newer models: OpenAI documents that its
//!   API drops reasoning items that follow a change of the prefix (an earlier item edited,
//!   removed or replaced by a summary: here, the window moving) and reports the removal in the
//!   response's `input_transformations`. Foyer treats GPT-6.2 and later as such. Those models ([`Origin::prefix_bound`]) are handled like Anthropic
//!   thinking: the item is replayed only while the window is the one it was produced in, so
//!   the request is the stable prefix the provider expects. Earlier models keep their items
//!   across a window move (with `store: false` the encrypted item is the whole state).
//!   Changing the reasoning effort or the tools between turns is also a prefix change for
//!   them; the log does not record either per turn, so that is not detected here;
//! * visible text and tool calls are never touched: only the incompatible blocks are removed,
//!   from the messages that carry them, and nothing else in the history changes.
//!
//! The decision is a pure function of the recorded turns, so it is the same live and after a
//! restore, and nothing is stored for it.

use serde_json::{Value, json};

use super::provider::{ANTHROPIC_COMPACTION, OPENAI_COMPACTION, OPENAI_REASONING};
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

    /// Whether this provider and model take part in native compaction.
    pub fn native_compaction(&self) -> bool {
        native_compaction(&self.provider, &self.model)
    }

    /// Whether this provider and model drop its reasoning items once the prefix changed:
    /// OpenAI's own API with `gpt-6.2` or later (`gpt-6.2-mini`, `gpt-7`, ...). A compatible
    /// server is not assumed to behave like it.
    pub fn prefix_bound(&self) -> bool {
        self.provider == "openai" && gpt_version(&self.model).is_some_and(|v| v >= (6, 2))
    }
}

/// Models documented to take part in native compaction: Anthropic's `compact_20260112` edit and
/// OpenAI's Responses `compaction` item. Anything else is never asked to compact, and a
/// compaction it did not produce is never sent to it.
pub fn native_compaction(provider: &str, model: &str) -> bool {
    const ANTHROPIC: [&str; 9] = [
        "claude-fable-5",
        "claude-mythos-",
        "claude-opus-5",
        "claude-sonnet-5",
        "claude-haiku-5",
        "claude-opus-4-6",
        "claude-opus-4-7",
        "claude-opus-4-8",
        "claude-sonnet-4-6",
    ];
    match provider {
        "anthropic" => ANTHROPIC.iter().any(|p| model.starts_with(p)),
        "openai" => gpt_version(model).is_some_and(|v| v >= (6, 0)),
        _ => false,
    }
}

/// Whether `block` is a provider compaction that can be sent back: one with a summary
/// (Anthropic leaves `content` null when nothing was compacted) or an encrypted payload.
pub fn is_compaction(block: &Value) -> bool {
    let filled = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty());
    match block["type"].as_str() {
        Some(ANTHROPIC_COMPACTION) => filled(&block["content"]),
        Some(OPENAI_COMPACTION) => filled(&block["item"]["encrypted_content"]),
        _ => false,
    }
}

/// `(major, minor)` of a `gpt-<major>[.<minor>]...` model id; a missing minor is 0.
fn gpt_version(model: &str) -> Option<(u32, u32)> {
    let rest = model.strip_prefix("gpt-")?;
    let number = rest
        .split(|c: char| c != '.' && !c.is_ascii_digit())
        .next()?;
    let (major, minor) = number.split_once('.').unwrap_or((number, "0"));
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// What an assistant message says when no content is left to replay.
pub(super) const NO_CONTENT: &str = "[Foyer: this response had no visible content.]";

/// What decides whether a block may be replayed.
#[derive(Clone, Copy, Debug)]
pub struct Replay {
    /// The provider and model that produced it are the ones asked now.
    pub same_origin: bool,
    /// The context window is the one it was produced in.
    pub same_window: bool,
    /// The producing model drops reasoning after a prefix change ([`Origin::prefix_bound`]).
    pub prefix_bound: bool,
}

impl Replay {
    pub fn allows(self, block: &Value) -> bool {
        match block["type"].as_str() {
            Some("thinking" | "redacted_thinking") => self.same_origin && self.same_window,
            Some(OPENAI_REASONING) => self.same_origin && (self.same_window || !self.prefix_bound),
            // A compaction is opaque state of the provider that wrote it, bound to nothing
            // else: only that provider and model can read it, and an empty one means nothing
            // was compacted.
            Some(ANTHROPIC_COMPACTION | OPENAI_COMPACTION) => {
                self.same_origin && is_compaction(block)
            }
            _ => true,
        }
    }
}

/// The assistant `message` as it is replayed: without the reasoning blocks that are not valid
/// for this request. A message with nothing to remove is returned as it is, byte for byte.
pub fn replay(message: &Value, rule: Replay) -> Value {
    let mut out = message.clone();
    if let Some(content) = out["content"].as_array_mut() {
        let before = content.len();
        content.retain(|b| rule.allows(b));
        if content.len() != before && content.is_empty() {
            content.push(json!({"type": "text", "text": NO_CONTENT}));
        }
    }
    out
}
