//! How big a projected conversation is, measured from the messages themselves.
//!
//! Three sizes are never mixed: the **projection bytes** (the serialized messages Foyer
//! selected, measured here), the **provider request bytes** (the body an adapter builds from
//! them plus system prompt, tools and settings; adapters also drop blocks that mean nothing to
//! their API, so it differs from the projection) and the process's **peak RSS** (see
//! `eval/rss.rs`). Only the first is known here. Imports nothing from the crate so the
//! portable benchmark can compile this file.

use serde_json::Value;

/// The block type under which the OpenAI adapters keep a reasoning item in the transcript
/// (`provider::OPENAI_REASONING`; a test keeps the two equal).
pub const OPENAI_REASONING: &str = "openai_reasoning";

/// Sizes of a projection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Footprint {
    /// Serialized bytes of the projected messages. Not the request body.
    pub projection_bytes: usize,
    /// Bytes of opaque replay payload inside them (signatures, redacted thinking, encrypted
    /// reasoning). The estimate counts them as text, so they contribute to it; the providers
    /// do not bill them as text.
    pub opaque_bytes: usize,
    pub blocks: usize,
}

impl Footprint {
    /// Estimated tokens the opaque payload adds to the byte-based estimate (the same rule
    /// as `context::estimate`: one token per three bytes, rounded up).
    pub fn opaque_estimate_contribution(&self) -> u64 {
        self.opaque_bytes.div_ceil(3) as u64
    }
}

/// Measures `messages` without changing them.
pub fn footprint(messages: &[Value]) -> Footprint {
    let mut f = Footprint {
        projection_bytes: serde_json::to_string(messages).map_or(0, |s| s.len()),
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
        Some(OPENAI_REASONING) => len(&block["item"]["encrypted_content"]),
        _ => 0,
    }
}
