//! What a finished Responses response says about itself: its usage, its text, how it ended.

use serde_json::Value;

use crate::work::turn_event::Usage;

/// `input` is the uncached part, as Foyer keeps it for every provider; `output` counts the
/// reasoning tokens, as billed. A value the server did not report stays unreported.
pub(super) fn merge_usage(u: &mut Usage, usage: &Value) {
    if !usage.is_object() {
        return;
    }
    let get = |v: &Value, key: &str| v.get(key).and_then(Value::as_u64);
    let details = &usage["input_tokens_details"];
    let (cached, written) = (
        get(details, "cached_tokens"),
        get(details, "cache_write_tokens"),
    );
    if let Some(input) = get(usage, "input_tokens") {
        u.total_input = Some(input);
        let cache = cached.unwrap_or(0).saturating_add(written.unwrap_or(0));
        u.input = Some(input.saturating_sub(cache));
    }
    u.cache_read = cached.or(u.cache_read);
    u.cache_write = written.or(u.cache_write);
    let write_details = &details["cache_write_tokens_details"];
    u.cache_write_30m = get(write_details, "ttl_30m_tokens").or(u.cache_write_30m);
    u.cache_write_12h = get(write_details, "ttl_12h_tokens").or(u.cache_write_12h);
    u.output = get(usage, "output_tokens").or(u.output);
    u.reasoning = get(&usage["output_tokens_details"], "reasoning_tokens").or(u.reasoning);
}

/// The text of a finished `message` item (a refusal counts: the user should see it).
pub(super) fn message_text(item: &Value) -> String {
    let parts = item["content"].as_array().into_iter().flatten();
    parts
        .filter_map(|p| p["text"].as_str().or_else(|| p["refusal"].as_str()))
        .collect::<Vec<_>>()
        .join("")
}

/// Foyer's stop vocabulary (the one `turn_loop` reads).
pub(super) fn stop_reason(incomplete: Option<&str>, has_calls: bool) -> &str {
    match incomplete {
        Some("max_output_tokens" | "max_tokens") => "max_tokens",
        Some("content_filter") => "refusal",
        Some(other) => other,
        None if has_calls => "tool_use",
        None => "end_turn",
    }
}
