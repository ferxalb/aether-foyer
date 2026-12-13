//! Assembles a streamed Responses response from its `data:` payloads.
//!
//! Every event is a JSON object with a `type` (the SSE `event:` line repeats it and is not
//! needed). The response is a list of output items, in order: `message` (text, or a refusal),
//! `function_call` and `reasoning`. Unlike Chat Completions, each item announces its end
//! (`response.output_item.done`, which carries the finished item), so a tool call is reported
//! the moment its item is complete, with the arguments parsed strictly. Nothing runs before
//! the response completes in any case.
//!
//! * Visible text and refusals are reported as they arrive. A reasoning item is never shown;
//!   it is kept (as a [`REASONING_BLOCK`]) only if it carries `encrypted_content`, the one way
//!   to give it back to the model with `store: false`.
//! * `response.completed` and `response.incomplete` end the response and carry the usage
//!   (`cached_tokens` and `cache_write_tokens` are the cached part of `input_tokens`).
//!   `response.failed` and `error` end it with the server's error.
//! * Lenient reading, each covered by a test: a server that sends only the final
//!   `response.completed` (or a plain JSON response body) with the whole `output`; a function
//!   call without `call_id` (one is made up); `[DONE]` markers; unknown event types and items
//!   (web search, ...), which are ignored.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::summary::{merge_usage, message_text, stop_reason};
use super::wire::{COMPACTION_BLOCK, REASONING_BLOCK};
use crate::harness::openai::chunks::{MAX_CALLS, MAX_TOOL_INPUT, made_up_id};
use crate::harness::openai::{assemble::Assemble, errors};
use crate::harness::provider::{Completion, ErrorKind, ProposedCall, ProviderError, StreamEvent};
use crate::work::turn_event::Usage;

/// The largest reasoning item kept; a larger one is left out rather than failing the turn.
const MAX_REASONING: usize = 4 << 20;

enum Block {
    Text(String),
    Call(Call),
    Reasoning(Value),
    /// A `compaction` item, kept exactly as the server sent it.
    Compaction(Value),
}

struct Call {
    id: String,
    name: String,
    args: String,
    /// The parsed input kept in the message sent back (always an object).
    input: Value,
    reported: bool,
}

#[derive(Default)]
pub struct Assembler {
    secret: Option<String>,
    blocks: Vec<Block>,
    /// `output_index` to the position of its block.
    at: BTreeMap<u64, usize>,
    usage: Usage,
    /// How the response ended, once it did.
    incomplete: Option<String>,
    done: bool,
    reported: bool,
}

fn protocol(message: impl Into<String>) -> ProviderError {
    ProviderError::new(ErrorKind::Protocol, message)
}

fn output_index(event: &Value) -> u64 {
    event["output_index"].as_u64().unwrap_or(0)
}

impl Assembler {
    /// `secret` is the credential, removed from any error message.
    pub fn new(secret: Option<String>) -> Self {
        Self {
            secret,
            ..Self::default()
        }
    }

    fn fail(&self, body: &str) -> ProviderError {
        let mut e = errors::from_body(None, body, self.secret.as_deref());
        e.partial = self.reported;
        e
    }

    fn take_event(&mut self, data: &str) -> Result<Vec<StreamEvent>, ProviderError> {
        let data = data.trim();
        if self.done || data.is_empty() || data == "[DONE]" {
            return Ok(Vec::new());
        }
        let event: Value = serde_json::from_str(data)
            .map_err(|e| protocol(format!("unreadable stream event: {e}")))?;
        let mut out = Vec::new();
        match event["type"].as_str() {
            Some("response.output_item.added") => self.added(&event),
            Some("response.output_text.delta" | "response.refusal.delta") => {
                self.text(output_index(&event), event["delta"].as_str(), &mut out);
            }
            Some("response.function_call_arguments.delta") => {
                self.arguments(&event, event["delta"].as_str(), false)?;
            }
            Some("response.function_call_arguments.done") => {
                self.arguments(&event, event["arguments"].as_str(), true)?;
            }
            Some("response.output_item.done") => {
                self.item_done(output_index(&event), &event["item"], &mut out)?;
            }
            Some("response.completed" | "response.incomplete") => {
                self.finish(&event["response"], &mut out)?;
            }
            Some("response.failed") => {
                let error = &event["response"]["error"];
                return Err(self.fail(&json!({ "error": error }).to_string()));
            }
            Some("error") => return Err(self.fail(data)),
            // A plain response body (`stream` ignored) has no event type.
            None if event["object"] == "response" => self.finish(&event, &mut out)?,
            _ => {}
        }
        self.reported |= out
            .iter()
            .any(|e| matches!(e, StreamEvent::Text { .. } | StreamEvent::ToolCall(_)));
        Ok(out)
    }

    /// A function call's block exists from the moment it starts, so its position is stable.
    fn added(&mut self, event: &Value) {
        let item = &event["item"];
        if item["type"] == "function_call" {
            let _ = self.call_block(output_index(event), item);
        }
    }

    fn call_block(&mut self, index: u64, item: &Value) -> Result<usize, ProviderError> {
        if let Some(at) = self.at.get(&index) {
            return Ok(*at);
        }
        if self.at.len() >= MAX_CALLS {
            return Err(protocol("the response holds too many items"));
        }
        let text = |key: &str| item[key].as_str().unwrap_or_default().to_string();
        self.blocks.push(Block::Call(Call {
            id: text("call_id"),
            name: text("name"),
            args: String::new(),
            input: Value::Null,
            reported: false,
        }));
        self.at.insert(index, self.blocks.len() - 1);
        Ok(self.blocks.len() - 1)
    }

    fn text(&mut self, index: u64, piece: Option<&str>, out: &mut Vec<StreamEvent>) {
        let Some(piece) = piece.filter(|p| !p.is_empty()) else {
            return;
        };
        let at = *self.at.entry(index).or_insert_with(|| {
            self.blocks.push(Block::Text(String::new()));
            self.blocks.len() - 1
        });
        if let Block::Text(whole) = &mut self.blocks[at] {
            whole.push_str(piece);
            out.push(StreamEvent::Text {
                index: at as u32,
                text: piece.to_string(),
            });
        }
    }

    /// Arguments of the call at the event's `output_index`; `whole` replaces what came before.
    fn arguments(
        &mut self,
        event: &Value,
        text: Option<&str>,
        whole: bool,
    ) -> Result<(), ProviderError> {
        let Some(&at) = self.at.get(&output_index(event)) else {
            return Ok(());
        };
        if let (Block::Call(call), Some(text)) = (&mut self.blocks[at], text) {
            if whole {
                call.args.clear();
            }
            call.args.push_str(text);
            if call.args.len() > MAX_TOOL_INPUT {
                return Err(protocol("a tool call's input is too large"));
            }
        }
        Ok(())
    }

    /// The finished item is authoritative; it also supplies what no delta carried.
    fn item_done(
        &mut self,
        index: u64,
        item: &Value,
        out: &mut Vec<StreamEvent>,
    ) -> Result<(), ProviderError> {
        match item["type"].as_str() {
            Some("message") => {
                let whole = message_text(item);
                let streamed = self
                    .at
                    .get(&index)
                    .is_some_and(|at| matches!(&self.blocks[*at], Block::Text(t) if !t.is_empty()));
                if !streamed {
                    self.text(index, Some(&whole), out);
                }
            }
            Some("function_call") => {
                let at = self.call_block(index, item)?;
                if let Block::Call(call) = &mut self.blocks[at] {
                    for (field, slot) in [("call_id", &mut call.id), ("name", &mut call.name)] {
                        if let Some(value) = item[field].as_str().filter(|v| !v.is_empty()) {
                            *slot = value.to_string();
                        }
                    }
                    if let Some(args) = item["arguments"].as_str().filter(|a| !a.is_empty()) {
                        call.args = args.to_string();
                    }
                    if call.args.len() > MAX_TOOL_INPUT {
                        return Err(protocol("a tool call's input is too large"));
                    }
                }
                out.extend(self.report(at));
            }
            Some("reasoning") => self.keep_reasoning(index, item),
            Some("compaction") => self.keep_compaction(index, item),
            _ => {}
        }
        Ok(())
    }

    /// The item is the model's only memory of what it replaced, so it is kept whole, unread.
    fn keep_compaction(&mut self, index: u64, item: &Value) {
        let encrypted = item["encrypted_content"].as_str().unwrap_or_default();
        if encrypted.is_empty() || encrypted.len() > MAX_REASONING || self.at.contains_key(&index)
        {
            return;
        }
        self.blocks.push(Block::Compaction(item.clone()));
        self.at.insert(index, self.blocks.len() - 1);
    }

    fn keep_reasoning(&mut self, index: u64, item: &Value) {
        let encrypted = item["encrypted_content"].as_str().unwrap_or_default();
        // The API requires the item's `id` when it is sent back; a server without ids has
        // nothing replayable.
        let has_id = item["id"].as_str().is_some_and(|id| !id.is_empty());
        let usable = has_id && !encrypted.is_empty() && encrypted.len() <= MAX_REASONING;
        if !usable || self.at.contains_key(&index) {
            return;
        }
        let kept = json!({
            "type": "reasoning",
            "id": item["id"],
            "summary": if item["summary"].is_array() { item["summary"].clone() } else { json!([]) },
            "encrypted_content": encrypted,
        });
        self.blocks.push(Block::Reasoning(kept));
        self.at.insert(index, self.blocks.len() - 1);
    }

    /// The tool call at block `at`, once.
    fn report(&mut self, at: usize) -> Option<StreamEvent> {
        let Block::Call(call) = &mut self.blocks[at] else {
            return None;
        };
        if std::mem::replace(&mut call.reported, true) {
            return None;
        }
        if call.id.is_empty() {
            call.id = made_up_id();
        }
        let input = if call.args.trim().is_empty() {
            Ok(json!({}))
        } else {
            serde_json::from_str::<Value>(&call.args)
                .map_err(|e| format!("invalid JSON input: {e}"))
        };
        // The message sent back must hold an object; an unparseable input is sent as `{}` and
        // answered with an error result.
        call.input = input
            .clone()
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        Some(StreamEvent::ToolCall(ProposedCall {
            index: at as u32,
            id: call.id.clone(),
            name: call.name.clone(),
            input,
        }))
    }

    /// The response ended: its usage, how it ended and (for a server that only sent the final
    /// object) every item.
    fn finish(
        &mut self,
        response: &Value,
        out: &mut Vec<StreamEvent>,
    ) -> Result<(), ProviderError> {
        if response["status"] == "failed" || response["error"].is_object() {
            let error = response["error"].clone();
            return Err(self.fail(&json!({ "error": error }).to_string()));
        }
        // A plain body can be a response that has not finished (or was cancelled).
        if let Some(status @ ("cancelled" | "queued" | "in_progress")) = response["status"].as_str()
        {
            let mut e = protocol(format!("the response did not complete (status: {status})"));
            e.partial = self.reported;
            return Err(e);
        }
        if self.blocks.is_empty() {
            for (index, item) in response["output"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                self.item_done(index as u64, item, out)?;
            }
        }
        merge_usage(&mut self.usage, &response["usage"]);
        self.incomplete = match response["status"].as_str() {
            Some("incomplete") => Some(
                response["incomplete_details"]["reason"]
                    .as_str()
                    .unwrap_or("max_output_tokens")
                    .to_string(),
            ),
            _ => None,
        };
        out.extend(self.complete());
        Ok(())
    }

    fn complete(&mut self) -> Vec<StreamEvent> {
        let mut out: Vec<StreamEvent> = (0..self.blocks.len())
            .filter_map(|at| self.report(at))
            .collect();
        let has_calls = self.blocks.iter().any(|b| matches!(b, Block::Call(_)));
        let content: Vec<Value> = self
            .blocks
            .iter()
            .map(|block| match block {
                Block::Text(text) => json!({ "type": "text", "text": text }),
                Block::Call(c) => {
                    json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": c.input })
                }
                Block::Reasoning(item) => json!({ "type": REASONING_BLOCK, "item": item }),
                Block::Compaction(item) => json!({ "type": COMPACTION_BLOCK, "item": item }),
            })
            .collect();
        self.done = true;
        out.push(StreamEvent::Completed(Completion {
            stop: stop_reason(self.incomplete.as_deref(), has_calls).to_string(),
            usage: self.usage,
            message: json!({ "role": "assistant", "content": content }),
        }));
        out
    }
}

impl Assemble for Assembler {
    fn take(&mut self, data: &str) -> Result<Vec<StreamEvent>, ProviderError> {
        self.take_event(data)
    }

    /// The connection ended without a final event: the response was cut off.
    fn end_of_stream(&mut self) -> Result<Vec<StreamEvent>, ProviderError> {
        if self.done {
            return Ok(Vec::new());
        }
        let mut e = ProviderError::new(
            ErrorKind::Network,
            "The connection closed before the response was complete.",
        );
        e.partial = self.reported;
        Err(e)
    }

    fn reported(&self) -> bool {
        self.reported
    }
}
