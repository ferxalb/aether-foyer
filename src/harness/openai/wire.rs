//! The conversation, from Foyer's content-block form to Chat Completions messages.
//!
//! Foyer keeps one canonical transcript for every provider: messages with a `role` and
//! content blocks (`text`, `tool_use`, `tool_result`; `thinking` blocks belong to Anthropic).
//! This module is the only place that knows how those become Chat Completions messages, so a
//! session can move between providers and the stored history never changes.
//!
//! * The system prompt is the first message (`role: system`, accepted by every server;
//!   OpenAI maps it to `developer` for the models that use that role).
//! * A user message's text blocks become one user message. Each `tool_result` becomes its own
//!   `role: tool` message, placed first: the API requires the results to follow the assistant
//!   message that asked for them directly.
//! * An assistant message's text blocks are joined into `content`, its `tool_use` blocks
//!   become `tool_calls` with the input as a JSON string. Blocks that belong to another
//!   provider (`thinking`, `redacted_thinking`, anything unknown) are not portable and are
//!   left out.
//!
//! The translation is a pure function of the messages: the same prefix always produces the
//! same bytes, which is what the server's automatic prompt cache keys on.

use serde_json::{Value, json};

use crate::harness::images::image_parts;

/// What an assistant message that only held non-portable blocks is sent as.
pub(in crate::harness::openai) const NO_VISIBLE_CONTENT: &str =
    "[Foyer: this response had no visible content.]";
/// What a tool result without output is sent as (servers reject an empty tool message).
pub(in crate::harness::openai) const NO_OUTPUT: &str = "(no output)";
pub(in crate::harness::openai) const SEPARATOR: &str = "\n\n";

pub fn messages(system: &str, canonical: &[Value]) -> Vec<Value> {
    let mut out = Vec::with_capacity(canonical.len() + 1);
    out.push(json!({ "role": "system", "content": system }));
    for message in canonical {
        match message["role"].as_str() {
            Some("user") => user(message, &mut out),
            Some("assistant") => out.push(assistant(message)),
            _ => {}
        }
    }
    out
}

/// A message's content as blocks (a plain string is one text block).
pub(in crate::harness::openai) fn blocks(content: &Value) -> Vec<&Value> {
    match content {
        Value::Array(list) => list.iter().collect(),
        _ => Vec::new(),
    }
}

pub(in crate::harness::openai) fn text_of(content: &Value) -> Option<String> {
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(list) => {
            let parts: Vec<&str> = list
                .iter()
                .filter(|b| b["type"] == "text")
                .filter_map(|b| b["text"].as_str())
                .collect();
            Some(parts.join(SEPARATOR))
        }
        _ => None,
    }
}

fn user(message: &Value, out: &mut Vec<Value>) {
    if let Value::String(text) = &message["content"] {
        out.push(json!({ "role": "user", "content": text }));
        return;
    }
    let mut texts: Vec<&str> = Vec::new();
    // With an image the content is a list of parts, in the order they were written.
    let mut parts: Vec<Value> = Vec::new();
    let mut has_image = false;
    for block in blocks(&message["content"]) {
        match block["type"].as_str() {
            Some("tool_result") => out.push(tool_message(block)),
            Some("text") => {
                let text = block["text"].as_str().filter(|t| !t.is_empty());
                texts.extend(text);
                parts.extend(text.map(|t| json!({ "type": "text", "text": t })));
            }
            Some("image") => {
                if let Some((media_type, data)) = image_parts(block) {
                    has_image = true;
                    let url = format!("data:{media_type};base64,{data}");
                    parts.push(json!({ "type": "image_url", "image_url": { "url": url } }));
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

fn tool_message(block: &Value) -> Value {
    let mut content = text_of(&block["content"]).unwrap_or_default();
    if content.is_empty() {
        content = NO_OUTPUT.to_string();
    }
    json!({ "role": "tool", "tool_call_id": block["tool_use_id"], "content": content })
}

fn assistant(message: &Value) -> Value {
    let mut text = String::new();
    let mut calls: Vec<Value> = Vec::new();
    if let Value::String(plain) = &message["content"] {
        text.push_str(plain);
    }
    for block in blocks(&message["content"]) {
        match block["type"].as_str() {
            Some("text") => {
                let piece = block["text"].as_str().unwrap_or_default();
                if piece.is_empty() {
                    continue;
                }
                if !text.is_empty() {
                    text.push_str(SEPARATOR);
                }
                text.push_str(piece);
            }
            Some("tool_use") => calls.push(call(block)),
            _ => {}
        }
    }
    if text.is_empty() && calls.is_empty() {
        text = NO_VISIBLE_CONTENT.into();
    }
    // `content` is "" (not null) next to tool calls: every server reads a string.
    let mut message = json!({ "role": "assistant", "content": text });
    if !calls.is_empty() {
        message["tool_calls"] = Value::Array(calls);
    }
    message
}

fn call(block: &Value) -> Value {
    let input = &block["input"];
    let arguments = if input.is_object() {
        input.to_string()
    } else {
        "{}".to_string()
    };
    json!({
        "id": block["id"],
        "type": "function",
        "function": { "name": block["name"], "arguments": arguments },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool_use(id: &str, name: &str, input: Value) -> Value {
        json!({"type": "tool_use", "id": id, "name": name, "input": input})
    }

    fn result(id: &str, content: &str, error: bool) -> Value {
        json!({"type": "tool_result", "tool_use_id": id, "content": content, "is_error": error})
    }

    #[test]
    fn a_tool_round_trip_keeps_the_calls_and_answers_each_one_first() {
        let canonical = vec![
            json!({"role": "user", "content": [{"type": "text", "text": "fix it"}]}),
            json!({"role": "assistant", "content": [
                {"type": "thinking", "thinking": "hmm", "signature": "sig"},
                {"type": "text", "text": "Reading."},
                tool_use("call_1", "read_file", json!({"path": "a.rs"})),
                tool_use("call_2", "list_files", json!({})),
            ]}),
            // A failed turn's results, with the next turn's text merged into the same message.
            json!({"role": "user", "content": [
                result("call_1", "fn main() {}", false),
                result("call_2", "", true),
                {"type": "text", "text": "[Foyer: the previous turn ended as failed.]"},
                {"type": "text", "text": "try again"},
            ]}),
        ];
        let out = messages("SYS", &canonical);
        assert_eq!(out[0], json!({"role": "system", "content": "SYS"}));
        assert_eq!(out[1], json!({"role": "user", "content": "fix it"}));
        assert_eq!(
            out[2],
            json!({"role": "assistant", "content": "Reading.", "tool_calls": [
                {"id": "call_1", "type": "function",
                 "function": {"name": "read_file", "arguments": "{\"path\":\"a.rs\"}"}},
                {"id": "call_2", "type": "function",
                 "function": {"name": "list_files", "arguments": "{}"}},
            ]})
        );
        assert_eq!(
            out[3],
            json!({"role": "tool", "tool_call_id": "call_1", "content": "fn main() {}"})
        );
        assert_eq!(
            out[4],
            json!({"role": "tool", "tool_call_id": "call_2", "content": "(no output)"})
        );
        assert_eq!(
            out[5],
            json!({"role": "user", "content":
                "[Foyer: the previous turn ended as failed.]\n\ntry again"})
        );
        assert_eq!(out.len(), 6);
    }

    #[test]
    fn what_belongs_to_another_provider_is_not_sent() {
        let canonical = vec![
            json!({"role": "user", "content": "hi"}),
            json!({"role": "assistant", "content": [
                {"type": "thinking", "thinking": "", "signature": "s"},
                {"type": "redacted_thinking", "data": "x"},
            ]}),
            json!({"role": "assistant", "content": [tool_use("t", "n", json!("not an object"))]}),
            json!({"role": "system", "content": "ignored"}),
        ];
        let out = messages("S", &canonical);
        assert_eq!(out[2]["content"], NO_VISIBLE_CONTENT);
        assert!(out[2].get("tool_calls").is_none());
        assert_eq!(out[3]["content"], "");
        assert_eq!(out[3]["tool_calls"][0]["function"]["arguments"], "{}");
        assert_eq!(out.len(), 4, "an unknown role is dropped");
    }

    #[test]
    fn a_later_request_extends_the_earlier_one_byte_for_byte() {
        let first = vec![json!({"role": "user", "content": [{"type": "text", "text": "go"}]})];
        let mut second = first.clone();
        second.push(json!({"role": "assistant", "content": [
            {"type": "text", "text": "ok"},
            tool_use("c", "read_file", json!({"b": 1, "a": 2})),
        ]}));
        second.push(json!({"role": "user", "content": [result("c", "done", false)]}));
        let (a, b) = (messages("S", &first), messages("S", &second));
        assert_eq!(a[..], b[..a.len()]);
        assert_eq!(messages("S", &second), b, "deterministic");
    }

    #[test]
    fn tool_results_may_be_text_blocks_and_text_may_repeat() {
        let canonical = vec![json!({"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "c",
             "content": [{"type": "text", "text": "a"}, {"type": "text", "text": "b"}]},
            {"type": "text", "text": ""},
        ]})];
        let out = messages("S", &canonical);
        assert_eq!(out[1]["content"], "a\n\nb");
        assert_eq!(out.len(), 2, "an empty text block sends nothing");
    }
}
