//! Assembles a streamed Messages API response from its events.
//!
//! Every content block is kept as the API sent it (thinking blocks with their signatures,
//! citations, block types Foyer does not know) so the assistant message can be sent back
//! unchanged. Visible text is reported as it arrives; a tool call is reported only when its
//! block stops, with its accumulated input parsed strictly. Unknown event types are ignored
//! (forward compatibility); unknown delta types are counted and leave their block unchanged.

use serde_json::{Map, Value, json};

use super::errors;
use super::sse::SseEvent;
use crate::harness::provider::{Completion, ErrorKind, ProposedCall, ProviderError, StreamEvent};
use crate::work::turn_event::Usage;

/// Largest accepted tool input, as streamed JSON text.
pub const MAX_TOOL_INPUT: usize = 8 << 20;

struct Block {
    value: Map<String, Value>,
    /// Streamed `partial_json` of a tool call.
    json: String,
    stopped: bool,
}

#[derive(Default)]
pub struct Assembler {
    started: bool,
    blocks: Vec<Block>,
    stop: Option<String>,
    usage: Usage,
    /// Whether anything was reported to the caller (text or a tool call).
    pub reported: bool,
    pub unknown_deltas: u32,
    done: bool,
}

fn protocol(message: impl Into<String>) -> ProviderError {
    ProviderError::new(ErrorKind::Protocol, message)
}

impl Assembler {
    /// Takes one event; returns what it reports. An `Err` ends the response.
    pub fn take(&mut self, event: &SseEvent) -> Result<Vec<StreamEvent>, ProviderError> {
        if self.done {
            return Ok(Vec::new()); // Nothing follows `message_stop`.
        }
        let name = event.name.as_deref().unwrap_or("message");
        if name == "ping" {
            return Ok(Vec::new());
        }
        let data: Value = serde_json::from_str(&event.data)
            .map_err(|e| protocol(format!("unreadable `{name}` event: {e}")))?;
        let mut out = Vec::new();
        match name {
            "message_start" => {
                self.started = true;
                self.merge_usage(data.pointer("/message/usage"));
            }
            "content_block_start" => self.block_start(&data, &mut out)?,
            "content_block_delta" => self.block_delta(&data, &mut out)?,
            "content_block_stop" => self.block_stop(&data, &mut out)?,
            "message_delta" => {
                if let Some(stop) = data.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop = Some(stop.to_string());
                }
                self.merge_usage(data.get("usage"));
            }
            "message_stop" => out.push(StreamEvent::Completed(self.complete()?)),
            "error" => {
                let mut e = errors::from_body(None, &event.data, None);
                e.partial = self.reported;
                return Err(e);
            }
            _ => {}
        }
        self.reported |= out
            .iter()
            .any(|e| matches!(e, StreamEvent::Text { .. } | StreamEvent::ToolCall(_)));
        Ok(out)
    }

    fn block(&mut self, data: &Value) -> Result<(u32, &mut Block), ProviderError> {
        let index = index(data)?;
        match self.blocks.get_mut(index as usize) {
            Some(b) if !b.stopped => Ok((index, b)),
            _ => Err(protocol(format!(
                "event for block {index}, which is not open"
            ))),
        }
    }

    fn block_start(
        &mut self,
        data: &Value,
        out: &mut Vec<StreamEvent>,
    ) -> Result<(), ProviderError> {
        let index = index(data)?;
        if !self.started || index as usize != self.blocks.len() {
            return Err(protocol(format!("block {index} started out of order")));
        }
        let Some(Value::Object(value)) = data.get("content_block").cloned() else {
            return Err(protocol("a block without content"));
        };
        if let Some(text) = value.get("text").and_then(Value::as_str)
            && value.get("type").and_then(Value::as_str) == Some("text")
            && !text.is_empty()
        {
            out.push(StreamEvent::Text {
                index,
                text: text.to_string(),
            });
        }
        self.blocks.push(Block {
            value,
            json: String::new(),
            stopped: false,
        });
        Ok(())
    }

    fn block_delta(
        &mut self,
        data: &Value,
        out: &mut Vec<StreamEvent>,
    ) -> Result<(), ProviderError> {
        let delta = data.get("delta").cloned().unwrap_or(Value::Null);
        let field = |key: &str| delta.get(key).and_then(Value::as_str).unwrap_or_default();
        let mut unknown = false;
        let (index, block) = self.block(data)?;
        match field("type") {
            "text_delta" => {
                append(&mut block.value, "text", field("text"));
                out.push(StreamEvent::Text {
                    index,
                    text: field("text").to_string(),
                });
            }
            "input_json_delta" => {
                block.json.push_str(field("partial_json"));
                if block.json.len() > MAX_TOOL_INPUT {
                    return Err(protocol("a tool call's input is too large"));
                }
            }
            // The summary arrives whole, in one delta; the block is sent back as it is.
            "compaction_delta" => {
                block
                    .value
                    .insert("content".into(), json!(field("content")));
            }
            "thinking_delta" => append(&mut block.value, "thinking", field("thinking")),
            "signature_delta" => append(&mut block.value, "signature", field("signature")),
            "citations_delta" => {
                let citation = delta.get("citation").cloned().unwrap_or(Value::Null);
                let list = block.value.entry("citations").or_insert_with(|| json!([]));
                if let Value::Array(list) = list {
                    list.push(citation);
                }
            }
            _ => unknown = true,
        }
        self.unknown_deltas += u32::from(unknown);
        Ok(())
    }

    fn block_stop(
        &mut self,
        data: &Value,
        out: &mut Vec<StreamEvent>,
    ) -> Result<(), ProviderError> {
        let (index, block) = self.block(data)?;
        block.stopped = true;
        if block.value.get("type").and_then(Value::as_str) != Some("tool_use") {
            return Ok(());
        }
        let text = std::mem::take(&mut block.json);
        let input = if text.trim().is_empty() {
            Ok(block
                .value
                .get("input")
                .cloned()
                .unwrap_or_else(|| json!({})))
        } else {
            serde_json::from_str::<Value>(&text).map_err(|e| format!("invalid JSON input: {e}"))
        };
        // The message sent back must hold an object; an unparseable input is sent as `{}`
        // and answered with an error result.
        let kept = input
            .clone()
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        block.value.insert("input".into(), kept);
        let get = |k: &str| {
            block
                .value
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        out.push(StreamEvent::ToolCall(ProposedCall {
            index,
            id: get("id").to_string(),
            name: get("name").to_string(),
            input,
        }));
        Ok(())
    }

    fn complete(&mut self) -> Result<Completion, ProviderError> {
        if self.blocks.iter().any(|b| !b.stopped) {
            return Err(protocol("the message ended inside a block"));
        }
        let stop = self
            .stop
            .clone()
            .ok_or_else(|| protocol("no stop reason"))?;
        self.done = true;
        let content: Vec<Value> = self
            .blocks
            .iter()
            .map(|b| Value::Object(b.value.clone()))
            .collect();
        Ok(Completion {
            stop,
            usage: self.usage,
            message: json!({ "role": "assistant", "content": content }),
        })
    }

    fn merge_usage(&mut self, usage: Option<&Value>) {
        let Some(u) = usage else { return };
        let get = |k: &str| u.get(k).and_then(Value::as_u64);
        // Compaction runs are listed apart: the top-level counts leave them out, and they are
        // billed. Every compaction entry of a report counts once (a request can compact more
        // than once); reports are cumulative, see `largest`.
        let iterations = |key: &str| {
            let list = u.get("iterations").and_then(Value::as_array)?;
            list.iter()
                .filter(|i| i.get("type").and_then(Value::as_str) == Some("compaction"))
                .filter_map(|i| i.get(key).and_then(Value::as_u64))
                .reduce(u64::saturating_add)
        };
        let (compaction_input, compaction_output) =
            (iterations("input_tokens"), iterations("output_tokens"));
        let u = &mut self.usage;
        u.compaction_input = largest(compaction_input, u.compaction_input);
        u.compaction_output = largest(compaction_output, u.compaction_output);
        u.input = get("input_tokens").or(u.input);
        u.output = get("output_tokens").or(u.output);
        u.cache_read = get("cache_read_input_tokens").or(u.cache_read);
        u.cache_write = get("cache_creation_input_tokens").or(u.cache_write);
    }
}

/// Usage reports are cumulative, so a report never adds to an earlier one (the same list can
/// arrive in `message_start` and again in `message_delta`) and a later one never lowers it.
fn largest(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

fn index(data: &Value) -> Result<u32, ProviderError> {
    data.get("index")
        .and_then(Value::as_u64)
        .and_then(|i| u32::try_from(i).ok())
        .ok_or_else(|| protocol("an event without a block index"))
}

fn append(block: &mut Map<String, Value>, key: &str, text: &str) {
    let entry = block
        .entry(key)
        .or_insert_with(|| Value::String(String::new()));
    if let Value::String(s) = entry {
        s.push_str(text);
    }
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod usage_tests;
