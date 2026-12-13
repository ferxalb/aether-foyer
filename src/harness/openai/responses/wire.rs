//! The conversation, from Foyer's content-block form to Responses `input` items.
//!
//! The same canonical transcript the Chat Completions side reads (see `super::super::wire`),
//! translated for `POST /responses`:
//!
//! * a user message's text blocks become one `user` message; each `tool_result` becomes a
//!   `function_call_output` item, placed first, because the output must directly follow the
//!   call that asked for it;
//! * an assistant message is walked in order: text becomes an assistant `message` item (plain
//!   string content),
//!   `tool_use` a `function_call` item (`call_id`, the input as a JSON string);
//! * a [`REASONING_BLOCK`] carries a reasoning item the model produced. With `store: false`
//!   the provider keeps nothing, so the item's `encrypted_content` is how the model gets its
//!   own reasoning back after a tool call; it is sent exactly as received, ahead of the item
//!   it belongs to. One that no message or call follows would be rejected, so it is dropped;
//! * blocks that belong to another provider (`thinking`, `redacted_thinking`, anything
//!   unknown) are left out. Item ids are never sent: nothing is stored to refer to.
//!
//! A pure function of the messages: a request is the previous one plus appended items, the
//! byte-identical prefix that OpenAI's automatic prompt cache keys on.

use serde_json::{Value, json};

use crate::harness::images::image_parts;
use crate::harness::openai::wire::{NO_OUTPUT, NO_VISIBLE_CONTENT, SEPARATOR, blocks, text_of};

/// The canonical block holding a Responses reasoning item: `{"type": "openai_reasoning",
/// "item": {...}}`. Other providers' adapters leave it out.
pub const REASONING_BLOCK: &str = crate::harness::provider::OPENAI_REASONING;
/// The canonical block holding a Responses `compaction` item, exactly as received.
pub const COMPACTION_BLOCK: &str = crate::harness::provider::OPENAI_COMPACTION;

pub fn input(canonical: &[Value]) -> Vec<Value> {
    let mut out = Vec::with_capacity(canonical.len() + 1);
    for message in canonical {
        match message["role"].as_str() {
            Some("user") => user(message, &mut out),
            Some("assistant") => assistant(message, &mut out),
            _ => {}
        }
    }
    out
}

fn user(message: &Value, out: &mut Vec<Value>) {
    if let Value::String(text) = &message["content"] {
        out.push(json!({ "role": "user", "content": text }));
        return;
    }
    let mut texts: Vec<&str> = Vec::new();
    // With an image the content is a list of `input_text` / `input_image` parts, in order.
    let mut parts: Vec<Value> = Vec::new();
    let mut has_image = false;
    for block in blocks(&message["content"]) {
        match block["type"].as_str() {
            Some("tool_result") => out.push(output(block)),
            Some("text") => {
                let text = block["text"].as_str().filter(|t| !t.is_empty());
                texts.extend(text);
                parts.extend(text.map(|t| json!({ "type": "input_text", "text": t })));
            }
            Some("image") => {
                if let Some((media_type, data)) = image_parts(block) {
                    has_image = true;
                    let url = format!("data:{media_type};base64,{data}");
                    parts.push(json!({ "type": "input_image", "image_url": url }));
                }
            }
            _ => {}
        }
    }
    if has_image {
        out.push(json!({ "role": "user", "content": parts }));
    } else if !texts.is_empty() {
        out.push(json!({ "role": "user", "content": texts.join(SEPARATOR) }));
    }
}

fn output(block: &Value) -> Value {
    let mut content = text_of(&block["content"]).unwrap_or_default();
    if content.is_empty() {
        content = NO_OUTPUT.to_string();
    }
    json!({ "type": "function_call_output", "call_id": block["tool_use_id"], "output": content })
}

/// Items of one assistant message, in the order the model produced them.
struct Items<'a> {
    out: &'a mut Vec<Value>,
    text: String,
    /// Reasoning waiting for the message or call it belongs to.
    reasoning: Vec<Value>,
    /// A message or a call was written.
    visible: bool,
}

impl Items<'_> {
    fn push(&mut self, item: Value) {
        self.out.append(&mut self.reasoning);
        self.out.push(item);
        self.visible = true;
    }

    fn flush_text(&mut self) {
        if self.text.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.text);
        // The SDK's `EasyInputMessage`: a full output message would need an `id`, a `status`
        // and `annotations`, and there is nothing stored for an id to refer to.
        self.push(json!({ "type": "message", "role": "assistant", "content": text }));
    }

    fn add_text(&mut self, piece: &str) {
        if piece.is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text.push_str(SEPARATOR);
        }
        self.text.push_str(piece);
    }
}

fn assistant(message: &Value, out: &mut Vec<Value>) {
    let mut items = Items {
        out,
        text: String::new(),
        reasoning: Vec::new(),
        visible: false,
    };
    if let Value::String(plain) = &message["content"] {
        items.add_text(plain);
    }
    for block in blocks(&message["content"]) {
        match block["type"].as_str() {
            Some("text") => items.add_text(block["text"].as_str().unwrap_or_default()),
            Some("tool_use") => {
                items.flush_text();
                items.push(call(block));
            }
            // Opaque and encrypted: sent back as received, in the place it was produced.
            Some(COMPACTION_BLOCK) if block["item"].is_object() => {
                items.flush_text();
                items.push(block["item"].clone());
            }
            Some(REASONING_BLOCK) if block["item"].is_object() => {
                items.flush_text();
                items.reasoning.push(block["item"].clone());
            }
            _ => {}
        }
    }
    items.flush_text();
    if !items.visible {
        items.reasoning.clear();
        items.text = NO_VISIBLE_CONTENT.into();
        items.flush_text();
    }
}

fn call(block: &Value) -> Value {
    let input = &block["input"];
    let arguments = if input.is_object() {
        input.to_string()
    } else {
        "{}".to_string()
    };
    json!({
        "type": "function_call",
        "call_id": block["id"],
        "name": block["name"],
        "arguments": arguments,
    })
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
