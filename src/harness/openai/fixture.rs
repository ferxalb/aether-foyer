//! Chat Completions responses for the loopback test server (see
//! [`crate::harness::anthropic::fixture::Server`]): complete event streams, deliberately
//! splittable at any byte, and error replies. Nothing here reaches a network.

use serde_json::{Value, json};

use crate::harness::anthropic::fixture::Reply;

/// One `data:` event holding a chunk with `delta` (and optionally a `finish_reason`).
pub fn chunk(delta: Value, finish: Option<&str>) -> String {
    let body = json!({
        "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "gpt-5.5",
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
        "usage": null,
    });
    format!("data: {body}\n\n")
}

/// A complete response: text, then tool calls `(id, name, arguments JSON)`, then the usage
/// chunk and `[DONE]`. The arguments arrive in two pieces.
pub fn response(text: &str, tools: &[(&str, &str, &str)], finish: &str) -> String {
    let mut s = chunk(json!({"role": "assistant", "content": ""}), None);
    if !text.is_empty() {
        let mid = text
            .char_indices()
            .nth(text.chars().count() / 2)
            .map_or(0, |(i, _)| i);
        for part in [&text[..mid], &text[mid..]] {
            s += &chunk(json!({ "content": part }), None);
        }
    }
    for (n, (id, name, arguments)) in tools.iter().enumerate() {
        let first = json!({"tool_calls": [{"index": n, "id": id, "type": "function",
            "function": {"name": name, "arguments": ""}}]});
        s += &chunk(first, None);
        let mid = arguments.len() / 2;
        for part in [&arguments[..mid], &arguments[mid..]] {
            let delta = json!({"tool_calls": [{"index": n, "function": {"arguments": part}}]});
            s += &chunk(delta, None);
        }
    }
    s += &chunk(json!({}), Some(finish));
    let usage = json!({
        "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "gpt-5.5",
        "choices": [],
        "usage": {"prompt_tokens": 220, "completion_tokens": 42, "total_tokens": 262,
            "prompt_tokens_details": {"cached_tokens": 100}},
    });
    s + &format!("data: {usage}\n\ndata: [DONE]\n\n")
}

/// An error reply in OpenAI's envelope.
pub fn error(status: u16, message: &str, kind: &str, code: Option<&str>) -> Reply {
    let body = json!({"error": {"message": message, "type": kind, "param": null, "code": code}});
    Reply {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        chunks: vec![(std::time::Duration::ZERO, body.to_string().into_bytes())],
    }
}

/// One Responses stream event: `event: <type>` and a `data:` object that repeats the type.
pub fn responses_event(kind: &str, mut data: Value) -> String {
    data["type"] = json!(kind);
    format!("event: {kind}\ndata: {data}\n\n")
}

/// A complete Responses stream: an encrypted reasoning item (if given), text in two pieces,
/// then tool calls `(call_id, name, arguments JSON)` with their arguments in two pieces, then
/// `response.completed` with usage.
pub fn responses_stream(
    text: &str,
    tools: &[(&str, &str, &str)],
    encrypted: Option<&str>,
) -> String {
    let mut s = responses_event(
        "response.created",
        json!({"response": {"status": "in_progress"}}),
    );
    let mut index = 0;
    if let Some(encrypted) = encrypted {
        let item = json!({"type": "reasoning", "id": "rs_1", "summary": [],
            "encrypted_content": encrypted});
        s += &responses_event(
            "response.output_item.added",
            json!({"output_index": index, "item": {"type": "reasoning", "id": "rs_1",
                "summary": []}}),
        );
        s += &responses_event(
            "response.output_item.done",
            json!({"output_index": index, "item": item}),
        );
        index += 1;
    }
    if !text.is_empty() {
        let mid = text
            .char_indices()
            .nth(text.chars().count() / 2)
            .map_or(0, |(i, _)| i);
        s += &responses_event(
            "response.output_item.added",
            json!({"output_index": index, "item": {"type": "message", "role": "assistant",
                "content": []}}),
        );
        for part in [&text[..mid], &text[mid..]] {
            s += &responses_event(
                "response.output_text.delta",
                json!({"output_index": index, "content_index": 0, "delta": part}),
            );
        }
        let done = json!({"type": "message", "role": "assistant",
            "content": [{"type": "output_text", "text": text}]});
        s += &responses_event(
            "response.output_item.done",
            json!({"output_index": index, "item": done}),
        );
        index += 1;
    }
    for (id, name, arguments) in tools {
        let start = json!({"type": "function_call", "call_id": id, "name": name, "arguments": ""});
        s += &responses_event(
            "response.output_item.added",
            json!({"output_index": index, "item": start}),
        );
        let mid = arguments.len() / 2;
        for part in [&arguments[..mid], &arguments[mid..]] {
            s += &responses_event(
                "response.function_call_arguments.delta",
                json!({"output_index": index, "delta": part}),
            );
        }
        let done = json!({"type": "function_call", "call_id": id, "name": name,
            "arguments": arguments});
        s += &responses_event(
            "response.output_item.done",
            json!({"output_index": index, "item": done}),
        );
        index += 1;
    }
    let usage = json!({"input_tokens": 220, "output_tokens": 42, "total_tokens": 262,
        "input_tokens_details": {"cached_tokens": 100}});
    s + &responses_event(
        "response.completed",
        json!({"response": {"status": "completed", "usage": usage}}),
    )
}
