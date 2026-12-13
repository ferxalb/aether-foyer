//! The Responses event assembler: what it reports, when, and how servers' deviations read.

use serde_json::{Value, json};

use super::events::Assembler;
use super::wire::REASONING_BLOCK;
use crate::harness::openai::assemble::Assemble;
use crate::harness::provider::{Completion, ErrorKind, ProviderError, StreamEvent};

fn run(events: &[Value]) -> Result<Vec<StreamEvent>, ProviderError> {
    let mut assembler = Assembler::new(None);
    let mut out = Vec::new();
    for event in events {
        out.extend(assembler.take(&event.to_string())?);
    }
    Ok(out)
}

fn done(events: &[StreamEvent]) -> &Completion {
    match events.last() {
        Some(StreamEvent::Completed(done)) => done,
        other => panic!("expected a completion, got {other:?}"),
    }
}

fn added(index: u64, item: Value) -> Value {
    json!({"type": "response.output_item.added", "output_index": index, "item": item})
}

fn item_done(index: u64, item: Value) -> Value {
    json!({"type": "response.output_item.done", "output_index": index, "item": item})
}

fn text(index: u64, delta: &str) -> Value {
    json!({"type": "response.output_text.delta", "output_index": index, "content_index": 0,
        "delta": delta})
}

fn args(index: u64, delta: &str) -> Value {
    json!({"type": "response.function_call_arguments.delta", "output_index": index,
        "delta": delta})
}

fn call(id: &str, name: &str, arguments: &str) -> Value {
    json!({"type": "function_call", "call_id": id, "name": name, "arguments": arguments})
}

fn completed(extra: Value) -> Value {
    let mut response = json!({"status": "completed", "usage": {
        "input_tokens": 220, "output_tokens": 42, "total_tokens": 262,
        "input_tokens_details": {"cached_tokens": 100},
        "output_tokens_details": {"reasoning_tokens": 10}}});
    for (k, v) in extra.as_object().into_iter().flatten() {
        response[k] = v.clone();
    }
    json!({"type": "response.completed", "response": response})
}

fn reasoning(encrypted: Option<&str>) -> Value {
    let mut item = json!({"type": "reasoning", "id": "rs_1", "summary": [], "status": "completed"});
    if let Some(e) = encrypted {
        item["encrypted_content"] = json!(e);
    }
    item
}

fn message(text: &str) -> Value {
    json!({"type": "message", "role": "assistant", "status": "completed",
        "content": [{"type": "output_text", "text": text}]})
}

#[test]
fn text_and_a_call_are_reported_as_they_complete() {
    let events = run(&[
        json!({"type": "response.created", "response": {"status": "in_progress"}}),
        added(0, reasoning(None)),
        item_done(0, reasoning(Some("enc=="))),
        added(
            1,
            json!({"type": "message", "role": "assistant", "content": []}),
        ),
        text(1, "Hel"),
        text(1, "lo — 🦀"),
        item_done(1, message("Hello — 🦀")),
        added(2, call("call_1", "read_file", "")),
        args(2, "{\"path\":"),
        args(2, "\"a.rs\"}"),
        item_done(2, call("call_1", "read_file", "{\"path\":\"a.rs\"}")),
        completed(json!({})),
    ])
    .unwrap();
    let texts: Vec<(u32, &str)> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Text { index, text } => Some((*index, text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(texts, [(1, "Hel"), (1, "lo — 🦀")]);
    let calls: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::ToolCall(c) => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].index, calls[0].id.as_str()), (2, "call_1"));
    assert_eq!(calls[0].input, Ok(json!({"path": "a.rs"})));
    let done = done(&events);
    assert_eq!(done.stop, "tool_use");
    assert_eq!(
        done.message["content"],
        json!([
            {"type": REASONING_BLOCK, "item": {"type": "reasoning", "id": "rs_1",
                "summary": [], "encrypted_content": "enc=="}},
            {"type": "text", "text": "Hello — 🦀"},
            {"type": "tool_use", "id": "call_1", "name": "read_file", "input": {"path": "a.rs"}},
        ])
    );
}

#[test]
fn usage_keeps_input_as_the_uncached_part_and_never_invents_values() {
    let events = run(&[added(0, message("")), text(0, "ok"), completed(json!({}))]).unwrap();
    let usage = done(&events).usage;
    assert_eq!(usage.input, Some(120));
    assert_eq!(usage.cache_read, Some(100));
    assert_eq!(usage.output, Some(42));
    assert_eq!(usage.cache_write, None);
    let written = run(&[completed(
        json!({"usage": {"input_tokens": 300, "output_tokens": 1,
        "input_tokens_details": {"cached_tokens": 100, "cache_write_tokens": 50}}}),
    )])
    .unwrap();
    let usage = done(&written).usage;
    assert_eq!(
        (usage.input, usage.cache_read, usage.cache_write),
        (Some(150), Some(100), Some(50))
    );
    let bare =
        run(&[json!({"type": "response.completed", "response": {"status": "completed"}})]).unwrap();
    let usage = done(&bare).usage;
    assert_eq!(
        (usage.input, usage.output, usage.cache_read),
        (None, None, None)
    );
    assert_eq!(done(&bare).stop, "end_turn");
}

#[test]
fn reasoning_without_encrypted_content_is_not_kept() {
    let events = run(&[
        item_done(0, reasoning(None)),
        item_done(1, message("hi")),
        completed(json!({})),
    ])
    .unwrap();
    assert_eq!(
        done(&events).message["content"],
        json!([{"type": "text", "text": "hi"}])
    );
    // Without a delta, the finished item supplies the text, and it is shown once.
    let shown: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, StreamEvent::Text { index: 0, .. }))
        .collect();
    assert_eq!(shown.len(), 1);
}

#[test]
fn reasoning_without_an_id_cannot_be_replayed_and_unfinished_bodies_fail() {
    let mut anonymous = reasoning(Some("enc=="));
    anonymous.as_object_mut().unwrap().remove("id");
    let events = run(&[
        item_done(0, anonymous),
        item_done(1, message("x")),
        completed(json!({})),
    ])
    .unwrap();
    assert_eq!(
        done(&events).message["content"],
        json!([{"type": "text", "text": "x"}])
    );
    for status in ["cancelled", "queued", "in_progress"] {
        let error =
            run(&[json!({"object": "response", "status": status, "output": []})]).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Protocol, "{status}");
    }
}

#[test]
fn how_the_response_ended_decides_the_stop_reason() {
    let ended = |reason: &str| {
        let events = run(&[
            text(0, "partial"),
            json!({"type": "response.incomplete", "response": {
                "status": "incomplete", "incomplete_details": {"reason": reason}}}),
        ])
        .unwrap();
        done(&events).stop.clone()
    };
    assert_eq!(ended("max_output_tokens"), "max_tokens");
    assert_eq!(ended("content_filter"), "refusal");
}

#[test]
fn a_refusal_is_shown_like_text() {
    let events = run(&[
        json!({"type": "response.refusal.delta", "output_index": 0, "delta": "I can't"}),
        completed(json!({})),
    ])
    .unwrap();
    assert!(matches!(&events[0], StreamEvent::Text { text, .. } if text == "I can't"));
}

#[test]
fn failures_end_the_response_with_the_servers_error() {
    let failed = run(&[
        json!({"type": "response.failed", "response": {"status": "failed",
        "error": {"code": "rate_limit_exceeded", "message": "slow down"}}}),
    ])
    .unwrap_err();
    assert_eq!(failed.kind, ErrorKind::RateLimited);
    assert!(failed.message.contains("slow down") && !failed.partial);
    // After output was reported, the failure says so.
    let mut assembler = Assembler::new(Some("sk-secret-key".into()));
    assembler.take(&text(0, "hi").to_string()).unwrap();
    let error = assembler
        .take(
            &json!({"type": "error", "code": "server_error",
            "message": "boom sk-secret-key"})
            .to_string(),
        )
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Server);
    assert!(error.partial && !error.message.contains("sk-secret-key"));
}

#[test]
fn a_cut_connection_is_an_error_unless_the_response_finished() {
    let mut assembler = Assembler::new(None);
    assembler.take(&text(0, "hi").to_string()).unwrap();
    let cut = assembler.end_of_stream().unwrap_err();
    assert_eq!(cut.kind, ErrorKind::Network);
    assert!(cut.partial);
    let mut finished = Assembler::new(None);
    finished.take(&completed(json!({})).to_string()).unwrap();
    assert_eq!(finished.end_of_stream().unwrap(), Vec::new());
}

#[test]
fn a_server_that_sends_only_the_final_object_is_read() {
    let output = json!([
        reasoning(Some("enc==")),
        message("done"),
        call("call_9", "list", "{}"),
    ]);
    // As a final event, and as a plain JSON body.
    let streamed = run(&[completed(json!({"output": output}))]).unwrap();
    let body = json!({"object": "response", "status": "completed", "output": output,
        "usage": {"input_tokens": 5, "output_tokens": 1}});
    let whole = run(&[body]).unwrap();
    for events in [&streamed, &whole] {
        let kinds: Vec<&str> = done(events).message["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["type"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, [REASONING_BLOCK, "text", "tool_use"]);
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, StreamEvent::ToolCall(_)))
                .count(),
            1
        );
        assert_eq!(done(events).stop, "tool_use");
    }
}

#[test]
fn a_call_without_an_id_gets_one_and_bad_arguments_are_reported() {
    let events = run(&[
        added(0, json!({"type": "function_call", "name": "a"})),
        item_done(
            0,
            json!({"type": "function_call", "name": "a", "arguments": "{oops"}),
        ),
        item_done(1, call("call_2", "b", "")),
        completed(json!({})),
    ])
    .unwrap();
    let calls: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::ToolCall(c) => Some(c),
            _ => None,
        })
        .collect();
    assert!(calls[0].id.starts_with("call_foyer_"));
    assert!(calls[0].input.is_err());
    assert_eq!(calls[1].input, Ok(json!({})));
    let content = &done(&events).message["content"];
    assert_eq!(content[0]["input"], json!({}));
    assert_eq!(content[0]["id"], calls[0].id.as_str());
}

#[test]
fn arguments_done_replaces_the_pieces_and_noise_is_ignored() {
    let events = run(&[
        added(0, call("c", "t", "")),
        args(0, "{\"a\":"),
        json!({"type": "response.function_call_arguments.done", "output_index": 0,
            "arguments": "{\"a\":1}"}),
        json!({"type": "response.in_progress"}),
        json!({"type": "response.web_search_call.searching"}),
        json!({"type": "something.new", "x": 1}),
        item_done(
            0,
            json!({"type": "function_call", "call_id": "c", "name": "t"}),
        ),
        completed(json!({})),
    ])
    .unwrap();
    let call = events.iter().find_map(|e| match e {
        StreamEvent::ToolCall(c) => Some(c),
        _ => None,
    });
    assert_eq!(call.unwrap().input, Ok(json!({"a": 1})));
    let mut assembler = Assembler::new(None);
    assert!(assembler.take("[DONE]").unwrap().is_empty());
    assert!(assembler.take("not json").is_err());
}

#[test]
fn limits_end_a_runaway_response() {
    let mut assembler = Assembler::new(None);
    assembler
        .take(&added(0, call("c", "t", "")).to_string())
        .unwrap();
    let big = "x".repeat(1 << 20);
    let mut result = Ok(Vec::new());
    for _ in 0..9 {
        result = assembler.take(&args(0, &big).to_string());
        if result.is_err() {
            break;
        }
    }
    assert_eq!(result.unwrap_err().kind, ErrorKind::Protocol);
}

#[test]
fn reasoning_tokens_are_reported_apart_and_never_added_to_output() {
    let events = run(&[completed(
        json!({"usage": {"input_tokens": 10, "output_tokens": 50,
        "output_tokens_details": {"reasoning_tokens": 35}}}),
    )])
    .unwrap();
    let usage = done(&events).usage;
    assert_eq!((usage.output, usage.reasoning), (Some(50), Some(35)));
    let plain = run(&[completed(
        json!({"usage": {"input_tokens": 10, "output_tokens": 50}}),
    )])
    .unwrap();
    assert_eq!(done(&plain).usage.reasoning, None);
}

#[path = "usage_tests.rs"]
mod usage;
