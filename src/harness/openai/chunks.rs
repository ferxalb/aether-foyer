//! Assembles a streamed Chat Completions response from its `data:` payloads.
//!
//! The stream is `chat.completion.chunk` objects ending with `data: [DONE]`. Only choice 0 is
//! read. Visible text (`content`, and a `refusal`, which the user should see) is reported as it
//! arrives. A tool call is reported only once the response says it is finished
//! (`finish_reason`, or `[DONE]`), with its accumulated arguments parsed strictly and calls in
//! the order they started: Chat Completions has no per-call end marker, and a server may
//! interleave the pieces of parallel calls, so an earlier report could hand out a partial
//! call. Nothing runs before the response completes anyway.
//!
//! Servers differ at the edges and are read leniently:
//! * a call's `index` is missing, or reused by several calls: a new `id` starts a new call;
//! * a call has no `id`: one is made up, unique across the process, because Foyer requires
//!   unique ids within a turn;
//! * `finish_reason: "stop"` next to tool calls means the model called them;
//! * no `finish_reason` before `[DONE]`, or no `[DONE]` after one, is accepted;
//! * `arguments` as an object, a whole `message` instead of a `delta` (a server that ignored
//!   `stream`), `reasoning_content` and friends (never shown, never replayed);
//! * usage with cached tokens included in `prompt_tokens` (OpenAI) is reported the way Foyer
//!   keeps it for every provider: `input` is the uncached part.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::errors;
use crate::harness::provider::{Completion, ErrorKind, ProposedCall, ProviderError, StreamEvent};
use crate::work::turn_event::Usage;

/// Largest accepted tool input, as streamed JSON text.
pub const MAX_TOOL_INPUT: usize = 8 << 20;
/// Most tool calls one response may hold.
pub(super) const MAX_CALLS: usize = 128;

enum Block {
    Text(String),
    /// A tool call, by its key in [`Assembler::calls`].
    Call(i64),
}

struct Call {
    id: String,
    name: String,
    args: String,
    /// Position among the response's content blocks.
    block: u32,
    /// The parsed input kept in the message sent back (always an object).
    input: Value,
}

#[derive(Default)]
pub struct Assembler {
    secret: Option<String>,
    blocks: Vec<Block>,
    text_block: Option<usize>,
    calls: BTreeMap<i64, Call>,
    last_call: Option<i64>,
    finish: Option<String>,
    flushed: bool,
    done: bool,
    usage: Usage,
    /// Whether anything was reported to the caller (text or a tool call).
    pub reported: bool,
}

fn protocol(message: impl Into<String>) -> ProviderError {
    ProviderError::new(ErrorKind::Protocol, message)
}

impl Assembler {
    /// `secret` is the credential, removed from any error message.
    pub fn new(secret: Option<String>) -> Self {
        Self {
            secret,
            ..Self::default()
        }
    }

    /// Takes one `data:` payload; returns what it reports. An `Err` ends the response.
    pub fn take(&mut self, data: &str) -> Result<Vec<StreamEvent>, ProviderError> {
        let data = data.trim();
        if self.done || data.is_empty() {
            return Ok(Vec::new());
        }
        if data == "[DONE]" {
            return self.complete();
        }
        let chunk: Value = serde_json::from_str(data)
            .map_err(|e| protocol(format!("unreadable stream chunk: {e}")))?;
        if chunk.get("error").is_some_and(|e| !e.is_null()) {
            let mut e = errors::from_body(None, data, self.secret.as_deref());
            e.partial = self.reported;
            return Err(e);
        }
        if let Some(usage) = chunk.get("usage") {
            self.merge_usage(usage);
        }
        let mut out = Vec::new();
        let choices = chunk.get("choices").and_then(Value::as_array);
        for choice in choices.into_iter().flatten() {
            if choice.get("index").and_then(Value::as_u64).unwrap_or(0) == 0 {
                self.choice(choice, &mut out)?;
            }
        }
        self.reported |= out
            .iter()
            .any(|e| matches!(e, StreamEvent::Text { .. } | StreamEvent::ToolCall(_)));
        Ok(out)
    }

    /// The connection ended. Complete if the response had finished, else it was cut off.
    pub fn end_of_stream(&mut self) -> Result<Vec<StreamEvent>, ProviderError> {
        if self.done {
            return Ok(Vec::new());
        }
        if self.finish.is_some() {
            return self.complete();
        }
        let mut e = ProviderError::new(
            ErrorKind::Network,
            "The connection closed before the response was complete.",
        );
        e.partial = self.reported;
        Err(e)
    }

    fn choice(&mut self, choice: &Value, out: &mut Vec<StreamEvent>) -> Result<(), ProviderError> {
        if self.finish.is_none() {
            let whole = choice.get("delta").is_none();
            if let Some(delta) = choice.get("delta").or_else(|| choice.get("message")) {
                self.delta(delta, whole, out)?;
            }
        }
        let reason = choice.get("finish_reason").and_then(Value::as_str);
        if let Some(reason) = reason
            && !reason.is_empty()
            && self.finish.is_none()
        {
            self.finish = Some(reason.to_string());
            out.extend(self.flush());
        }
        Ok(())
    }

    /// `whole`: a complete message, whose calls have no `index` but are in order.
    fn delta(
        &mut self,
        delta: &Value,
        whole: bool,
        out: &mut Vec<StreamEvent>,
    ) -> Result<(), ProviderError> {
        for field in ["content", "refusal"] {
            if let Some(text) = delta.get(field).and_then(Value::as_str)
                && !text.is_empty()
            {
                self.text(text, out);
            }
        }
        let calls = delta.get("tool_calls").and_then(Value::as_array);
        for (position, entry) in calls.into_iter().flatten().enumerate() {
            self.tool_delta(entry, whole.then_some(position as i64))?;
        }
        if let Some(legacy) = delta.get("function_call").filter(|f| f.is_object()) {
            self.tool_delta(&json!({ "index": -1, "function": legacy }), None)?;
        }
        Ok(())
    }

    fn text(&mut self, text: &str, out: &mut Vec<StreamEvent>) {
        let at = match self.text_block {
            Some(at) => at,
            None => {
                self.blocks.push(Block::Text(String::new()));
                self.text_block = Some(self.blocks.len() - 1);
                self.blocks.len() - 1
            }
        };
        if let Block::Text(whole) = &mut self.blocks[at] {
            whole.push_str(text);
        }
        out.push(StreamEvent::Text {
            index: at as u32,
            text: text.to_string(),
        });
    }

    fn tool_delta(&mut self, entry: &Value, position: Option<i64>) -> Result<(), ProviderError> {
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let function = entry.get("function");
        let name = function
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let index = entry.get("index").and_then(Value::as_i64).or(position);
        let key = self.call_key(index, id);
        if !self.calls.contains_key(&key) {
            if self.calls.len() >= MAX_CALLS {
                return Err(protocol("the response holds too many tool calls"));
            }
            self.blocks.push(Block::Call(key));
            self.calls.insert(
                key,
                Call {
                    id: String::new(),
                    name: String::new(),
                    args: String::new(),
                    block: (self.blocks.len() - 1) as u32,
                    input: Value::Null,
                },
            );
        }
        self.last_call = Some(key);
        let call = self
            .calls
            .get_mut(&key)
            .expect("the call was just inserted");
        if call.id.is_empty()
            && let Some(id) = id
        {
            call.id = id.to_string();
        }
        // A server that repeats the whole name in every chunk must not double it.
        if !name.is_empty() && call.name != name {
            call.name.push_str(name);
        }
        match function.and_then(|f| f.get("arguments")) {
            Some(Value::String(piece)) => call.args.push_str(piece),
            Some(object) if object.is_object() => call.args = object.to_string(),
            _ => {}
        }
        if call.args.len() > MAX_TOOL_INPUT {
            return Err(protocol("a tool call's input is too large"));
        }
        Ok(())
    }

    /// Which call a piece belongs to.
    fn call_key(&self, index: Option<i64>, id: Option<&str>) -> i64 {
        let next = self.calls.keys().next_back().map_or(0, |k| k + 1);
        let key = match index {
            Some(index) => index,
            None => match (id, self.last_call) {
                (Some(id), Some(last)) if self.calls.get(&last).is_some_and(|c| c.id == id) => last,
                (Some(_), _) => next,
                (None, Some(last)) => last,
                (None, None) => next,
            },
        };
        // The same index with another id is another call (some servers number every call 0).
        match (id, self.calls.get(&key)) {
            (Some(id), Some(existing)) if !existing.id.is_empty() && existing.id != id => next,
            _ => key,
        }
    }

    /// Reports every tool call, once, in the order they started.
    fn flush(&mut self) -> Vec<StreamEvent> {
        if self.flushed {
            return Vec::new();
        }
        self.flushed = true;
        let mut proposed = Vec::new();
        for call in self.calls.values_mut() {
            if call.id.is_empty() {
                call.id = made_up_id();
            }
            let text = std::mem::take(&mut call.args);
            let input = if text.trim().is_empty() {
                Ok(json!({}))
            } else {
                serde_json::from_str::<Value>(&text).map_err(|e| format!("invalid JSON input: {e}"))
            };
            // The message sent back must hold an object; an unparseable input is sent as `{}`
            // and answered with an error result.
            call.input = input
                .clone()
                .ok()
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
            proposed.push(ProposedCall {
                index: call.block,
                id: call.id.clone(),
                name: call.name.clone(),
                input,
            });
        }
        proposed.sort_by_key(|p| p.index);
        proposed.into_iter().map(StreamEvent::ToolCall).collect()
    }

    fn complete(&mut self) -> Result<Vec<StreamEvent>, ProviderError> {
        let mut out = self.flush();
        let has_calls = !self.calls.is_empty();
        // `[DONE]` without a `finish_reason`: infer it from what the response held.
        let inferred = if has_calls { "tool_calls" } else { "stop" };
        let finish = self.finish.clone().unwrap_or_else(|| inferred.to_string());
        let content: Vec<Value> = self
            .blocks
            .iter()
            .map(|block| match block {
                Block::Text(text) => json!({ "type": "text", "text": text }),
                Block::Call(key) => {
                    let call = &self.calls[key];
                    json!({ "type": "tool_use", "id": call.id, "name": call.name, "input": call.input })
                }
            })
            .collect();
        self.done = true;
        out.push(StreamEvent::Completed(Completion {
            stop: stop_reason(&finish, has_calls).to_string(),
            usage: self.usage,
            message: json!({ "role": "assistant", "content": content }),
        }));
        Ok(out)
    }

    fn merge_usage(&mut self, usage: &Value) {
        if !usage.is_object() {
            return;
        }
        let get = |v: &Value, key: &str| v.get(key).and_then(Value::as_u64);
        let none = Value::Null;
        let details = usage.get("prompt_tokens_details").unwrap_or(&none);
        let cached =
            get(details, "cached_tokens").or_else(|| get(usage, "prompt_cache_hit_tokens"));
        let written = get(details, "cache_write_tokens");
        let u = &mut self.usage;
        if let Some(prompt) = get(usage, "prompt_tokens") {
            u.total_input = Some(prompt);
            let cache = cached.unwrap_or(0).saturating_add(written.unwrap_or(0));
            u.input = Some(prompt.saturating_sub(cache));
        }
        u.cache_read = cached.or(u.cache_read);
        u.cache_write = written.or(u.cache_write);
        u.output = get(usage, "completion_tokens").or(u.output);
        let reasoning = usage.get("completion_tokens_details");
        u.reasoning = reasoning
            .and_then(|d| get(d, "reasoning_tokens"))
            .or(u.reasoning);
    }
}

/// Foyer's stop vocabulary (the one `turn_loop` reads) for a `finish_reason`.
fn stop_reason(finish: &str, has_calls: bool) -> &str {
    let called = if has_calls { "tool_use" } else { "end_turn" };
    match finish {
        "stop" | "tool_calls" | "function_call" | "tool_use" | "eos" | "end_turn"
        | "stop_sequence" => called,
        "length" | "max_tokens" | "max_output_tokens" => "max_tokens",
        "content_filter" | "refusal" => "refusal",
        other => other,
    }
}

pub(super) fn made_up_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "call_foyer_{nanos:x}_{}",
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
