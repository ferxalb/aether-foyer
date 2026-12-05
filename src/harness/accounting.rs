//! What token counts mean per provider, kept apart from what Foyer only estimated.
//!
//! Foyer stores one [`Usage`] per request with `input` as the *uncached* prompt, whatever the
//! provider reports (see `docs/ade/PROVIDERS.md`). This module reads it back without inventing
//! values:
//!
//! * **Anthropic**: `input_tokens`, cache reads and cache writes are disjoint, so the prompt
//!   is their sum. A missing cache field may mean zero or "not reported", so the sum is then
//!   only a lower bound.
//! * **OpenAI** (and compatible servers): `prompt_tokens` already includes cached tokens, and
//!   Foyer subtracted what the server named, so the sum is the server's prompt total again,
//!   exact whenever `input` was reported.
//! * **Output** includes thinking/reasoning on both. Only OpenAI reports the reasoning part
//!   (`reasoning`); Anthropic does not, so the visible part is unknown there, never `output`.
//! * **Estimates** (bytes / 3, [`super::context::estimate`]) steer context selection and are
//!   never mixed with reported counts: [`compare`] puts them side by side and says so.
//!
//! Nothing here changes what a request sends or which turns it keeps.

use serde_json::Value;

use crate::work::turn_event::Usage;

/// How a provider counts the prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Input, cache reads and cache writes are separate counts.
    Anthropic,
    /// The prompt count includes cached tokens.
    OpenAi,
}

impl Family {
    /// The family of a provider's `name()` (`anthropic`, `openai`, `openai-compatible`).
    pub fn of(provider: &str) -> Option<Self> {
        match provider {
            "anthropic" => Some(Self::Anthropic),
            p if p.starts_with("openai") => Some(Self::OpenAi),
            _ => None,
        }
    }
}

/// The prompt of one request as the provider reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub uncached: u64,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    /// Every prompt token is accounted for in [`Prompt::tokens`]; when false it is a lower bound.
    pub exact: bool,
}

impl Prompt {
    /// Uncached plus every cached token that was reported.
    pub fn tokens(&self) -> u64 {
        self.uncached
            .saturating_add(self.cache_read.unwrap_or(0))
            .saturating_add(self.cache_write.unwrap_or(0))
    }
}

/// The reported prompt of a request, or `None` when the provider reported no input count.
pub fn prompt(family: Family, usage: &Usage) -> Option<Prompt> {
    let uncached = usage.input?;
    let exact = match family {
        Family::OpenAi => true,
        Family::Anthropic => usage.cache_read.is_some() && usage.cache_write.is_some(),
    };
    Some(Prompt {
        uncached,
        cache_read: usage.cache_read,
        cache_write: usage.cache_write,
        exact,
    })
}

/// Output tokens that were not reasoning, only when both counts were reported.
pub fn visible_output(usage: &Usage) -> Option<u64> {
    Some(usage.output?.saturating_sub(usage.reasoning?))
}

/// An estimate beside what the provider reported for the same request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accuracy {
    pub estimated: u64,
    pub reported: u64,
    /// The reported figure is a lower bound, so the estimate may be closer than it looks.
    pub reported_is_lower_bound: bool,
}

impl Accuracy {
    /// Estimated minus reported: positive means Foyer assumed more than was used.
    pub fn delta(&self) -> i64 {
        i64::try_from(self.estimated).unwrap_or(i64::MAX)
            - i64::try_from(self.reported).unwrap_or(i64::MAX)
    }

    /// Estimated over reported; `None` when nothing was reported to divide by.
    pub fn ratio(&self) -> Option<f64> {
        (self.reported > 0).then(|| self.estimated as f64 / self.reported as f64)
    }
}

/// The request's estimate against its reported prompt; `None` when no prompt was reported.
pub fn compare(family: Family, estimated: u64, usage: &Usage) -> Option<Accuracy> {
    let p = prompt(family, usage)?;
    Some(Accuracy {
        estimated,
        reported: p.tokens(),
        reported_is_lower_bound: !p.exact,
    })
}

/// Sizes of a projected conversation, measured from the messages themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Footprint {
    /// Serialized bytes of the messages: the part of the request body they account for.
    pub wire_bytes: usize,
    /// Bytes of opaque replay payload inside them (signatures, redacted or encrypted
    /// reasoning). The estimate counts these as text; the providers do not bill them as such.
    pub opaque_bytes: usize,
    pub blocks: usize,
}

/// Measures `messages` without changing them.
pub fn footprint(messages: &[Value]) -> Footprint {
    let mut f = Footprint {
        wire_bytes: serde_json::to_string(messages).map_or(0, |s| s.len()),
        ..Footprint::default()
    };
    let blocks = messages
        .iter()
        .filter_map(|m| m["content"].as_array())
        .flatten();
    for block in blocks {
        f.blocks += 1;
        f.opaque_bytes += opaque_len(block);
    }
    f
}

fn opaque_len(block: &Value) -> usize {
    let len = |v: &Value| v.as_str().map_or(0, str::len);
    match block["type"].as_str() {
        Some("thinking") => len(&block["signature"]),
        Some("redacted_thinking") => len(&block["data"]),
        Some(super::provider::OPENAI_REASONING) => len(&block["item"]["encrypted_content"]),
        _ => 0,
    }
}
