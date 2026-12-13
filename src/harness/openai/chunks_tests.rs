//! The streamed response assembler: what it reports, when, and how servers' deviations read.

use serde_json::{Value, json};

use super::chunks::{Assembler, MAX_TOOL_INPUT};
use crate::harness::provider::{Completion, ErrorKind, ProviderError, StreamEvent};

fn data(delta: Value, finish: Option<&str>) -> String {
    json!({"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}).to_string()
}

fn calls(delta: Value) -> String {
    data(json!({ "tool_calls": delta }), None)
}

/// Feeds every payload; the events, or the error that ended the response.
fn run(payloads: &[String]) -> Result<Vec<StreamEvent>, ProviderError> {
    let mut assembler = Assembler::new(None);
    let mut events = Vec::new();
    for payload in payloads {
        events.extend(assembler.take(payload)?);
    }
    Ok(events)
}

fn done(events: &[StreamEvent]) -> &Completion {
    match events.last() {
        Some(StreamEvent::Completed(done)) => done,
        other => panic!("expected a completion, got {other:?}"),
    }
}

fn tool_calls(events: &[StreamEvent]) -> Vec<Seen> {
    events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::ToolCall(c) => {
                Some((c.index, c.id.clone(), c.name.clone(), c.input.clone()))
            }
            _ => None,
        })
        .collect()
}

type Seen = (u32, String, String, Result<Value, String>);

fn want(index: u32, id: &str, name: &str, input: Value) -> Seen {
    (index, id.to_string(), name.to_string(), Ok(input))
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn text_is_reported_as_it_arrives_and_the_message_holds_it_whole() {
    let events = run(&[
        data(json!({"role": "assistant", "content": ""}), None),
        data(json!({"content": "Hel"}), None),
        data(json!({"content": "lo — 🦀"}), None),
        data(json!({}), Some("stop")),
        json!({"choices": [], "usage": null}).to_string(),
        "[DONE]".into(),
    ])
    .unwrap();
    let text: Vec<(u32, &str)> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Text { index, text } => Some((*index, text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(text, [(0, "Hel"), (0, "lo — 🦀")]);
    let done = done(&events);
    assert_eq!(done.stop, "end_turn");
    assert_eq!(
        done.message,
        json!({"role": "assistant", "content": [{"type": "text", "text": "Hello — 🦀"}]})
    );
    assert_eq!(done.usage.input, None, "an unreported value is never zero");
}

#[test]
fn tool_calls_are_reported_once_complete_in_the_order_they_started() {
    let mut assembler = Assembler::new(None);
    let mut before_finish = Vec::new();
    for payload in [
        calls(json!([{"index": 0, "id": "call_a", "type": "function",
            "function": {"name": "read_file", "arguments": ""}}])),
        calls(json!([{"index": 1, "id": "call_b", "type": "function",
            "function": {"name": "list_files", "arguments": "{\"pa"}}])),
        // The pieces of parallel calls interleave.
        calls(json!([{"index": 0, "function": {"arguments": "{\"path\":"}}])),
        calls(json!([{"index": 1, "function": {"arguments": "th\":\"src\"}"}}])),
        calls(json!([{"index": 0, "function": {"arguments": "\"a.rs\"}"}}])),
    ] {
        before_finish.extend(assembler.take(&payload).unwrap());
    }
    assert!(before_finish.is_empty(), "no partial call is ever reported");
    let events = assembler
        .take(&data(json!({}), Some("tool_calls")))
        .unwrap();
    assert_eq!(
        tool_calls(&events),
        vec![
            want(0, "call_a", "read_file", json!({"path": "a.rs"})),
            want(1, "call_b", "list_files", json!({"path": "src"})),
        ]
    );
    let events = [events, assembler.take("[DONE]").unwrap()].concat();
    let done = done(&events);
    assert_eq!(done.stop, "tool_use");
    assert_eq!(done.message["content"][0]["type"], "tool_use");
    assert_eq!(done.message["content"][1]["input"], json!({"path": "src"}));
    assert!(assembler.reported);
}

#[test]
fn text_comes_before_calls_and_late_text_joins_the_first_text_block() {
    let events = run(&[
        data(json!({"content": "Reading."}), None),
        calls(json!([{"index": 0, "id": "c", "function": {"name": "n", "arguments": "{}"}}])),
        data(json!({"content": " Done."}), None),
        data(json!({}), Some("tool_calls")),
        "[DONE]".into(),
    ])
    .unwrap();
    let blocks = &done(&events).message["content"];
    assert_eq!(blocks[0], json!({"type": "text", "text": "Reading. Done."}));
    assert_eq!(blocks[1]["type"], "tool_use");
    assert_eq!(
        tool_calls(&events)[0].0,
        1,
        "the call is block 1 after the text block 0"
    );
}

#[test]
fn servers_that_number_calls_badly_are_still_read_as_separate_calls() {
    // No `index`: a new id starts a new call, a piece without an id continues the last.
    let events = run(&[
        calls(json!([{"id": "a", "function": {"name": "n1", "arguments": "{\"x\":"}}])),
        calls(json!([{"function": {"arguments": "1}"}}])),
        calls(json!([{"id": "b", "function": {"name": "n2", "arguments": "{}"}}])),
        data(json!({}), Some("stop")),
        "[DONE]".into(),
    ])
    .unwrap();
    let got = tool_calls(&events);
    assert_eq!(
        (got[0].1.as_str(), got[0].3.clone()),
        ("a", Ok(json!({"x": 1})))
    );
    assert_eq!((got[1].1.as_str(), got[1].2.as_str()), ("b", "n2"));
    // Every call numbered 0, but with different ids.
    let events = run(&[
        calls(json!([{"index": 0, "id": "a", "function": {"name": "n1", "arguments": "{}"}}])),
        calls(json!([{"index": 0, "id": "b", "function": {"name": "n2", "arguments": "{}"}}])),
        data(json!({}), Some("tool_calls")),
        "[DONE]".into(),
    ])
    .unwrap();
    assert_eq!(tool_calls(&events).len(), 2);
    // A server that repeats the id and the whole name in every chunk.
    let events = run(&[
        calls(json!([{"index": 0, "id": "a", "function": {"name": "read_file", "arguments": "{\"p"}}])),
        calls(json!([{"index": 0, "id": "a", "function": {"name": "read_file", "arguments": "\":1}"}}])),
        data(json!({}), Some("tool_calls")),
        "[DONE]".into(),
    ])
    .unwrap();
    let got = tool_calls(&events);
    assert_eq!(got.len(), 1);
    assert_eq!(
        (got[0].2.as_str(), got[0].3.clone()),
        ("read_file", Ok(json!({"p": 1})))
    );
}

#[test]
fn a_whole_message_and_object_arguments_are_read() {
    let whole = json!({"object": "chat.completion", "choices": [{"index": 0, "finish_reason": "tool_calls",
        "message": {"role": "assistant", "content": "ok", "tool_calls": [
            {"id": "x", "type": "function", "function": {"name": "a", "arguments": "{\"k\":1}"}},
            {"id": "y", "type": "function", "function": {"name": "b", "arguments": {"k": 2}}},
        ]}}], "usage": {"prompt_tokens": 10, "completion_tokens": 3}});
    let mut assembler = Assembler::new(None);
    let mut events = assembler.take(&whole.to_string()).unwrap();
    events.extend(assembler.end_of_stream().unwrap());
    let got = tool_calls(&events);
    assert_eq!(got[0].3, Ok(json!({"k": 1})));
    assert_eq!(got[1].3, Ok(json!({"k": 2})));
    assert_eq!(done(&events).usage.input, Some(10));
    // Calls without ids or indexes keep their positions.
    let anonymous = json!({"choices": [{"finish_reason": "stop", "message": {"tool_calls": [
        {"function": {"name": "a", "arguments": "{}"}}, {"function": {"name": "b", "arguments": "{}"}}]}}]});
    let events = run(&[anonymous.to_string(), "[DONE]".into()]).unwrap();
    assert_eq!(tool_calls(&events).len(), 2);
}

#[test]
fn a_missing_id_is_made_up_and_never_repeats() {
    let one = || {
        run(&[
            calls(json!([{"index": 0, "function": {"name": "n", "arguments": "{}"}}])),
            data(json!({}), Some("tool_calls")),
        ])
        .unwrap()
    };
    let (a, b) = (tool_calls(&one()), tool_calls(&one()));
    assert!(a[0].1.starts_with("call_foyer_") && a[0].1.len() <= 40);
    assert_ne!(a[0].1, b[0].1, "ids must be unique within a turn");
}

#[test]
fn finish_reasons_become_foyers_stop_reasons() {
    let call =
        calls(json!([{"index": 0, "id": "c", "function": {"name": "n", "arguments": "{}"}}]));
    let stop = |with_call: bool, finish: Option<&str>| {
        let mut payloads = Vec::new();
        if with_call {
            payloads.push(call.clone());
        }
        if let Some(finish) = finish {
            payloads.push(data(json!({}), Some(finish)));
        }
        payloads.push("[DONE]".into());
        done(&run(&payloads).unwrap()).stop.clone()
    };
    assert_eq!(stop(false, Some("stop")), "end_turn");
    assert_eq!(stop(true, Some("tool_calls")), "tool_use");
    assert_eq!(
        stop(true, Some("stop")),
        "tool_use",
        "compatible servers say stop"
    );
    assert_eq!(
        stop(false, Some("tool_calls")),
        "end_turn",
        "no call to run"
    );
    assert_eq!(stop(true, Some("length")), "max_tokens");
    assert_eq!(stop(false, Some("content_filter")), "refusal");
    assert_eq!(
        stop(true, None),
        "tool_use",
        "[DONE] without a finish_reason"
    );
    assert_eq!(stop(false, None), "end_turn");
    assert_eq!(stop(false, Some("something_new")), "something_new");
}

#[test]
fn tool_inputs_that_are_not_objects_are_reported_and_sent_back_as_empty() {
    let events = run(&[
        calls(json!([{"index": 0, "id": "a", "function": {"name": "n", "arguments": "{\"x\":"}}])),
        calls(json!([{"index": 1, "id": "b", "function": {"name": "n", "arguments": ""}}])),
        calls(json!([{"index": 2, "id": "c", "function": {"name": "n", "arguments": "[1]"}}])),
        data(json!({}), Some("tool_calls")),
        "[DONE]".into(),
    ])
    .unwrap();
    let got = tool_calls(&events);
    assert!(
        got[0]
            .3
            .as_ref()
            .unwrap_err()
            .starts_with("invalid JSON input")
    );
    assert_eq!(got[1].3, Ok(json!({})), "no arguments means no input");
    assert_eq!(got[2].3, Ok(json!([1])));
    let content = &done(&events).message["content"];
    assert!(
        (0..3usize).all(|i| content[i]["input"] == json!({})),
        "the message holds objects"
    );
}

#[test]
fn usage_is_kept_the_way_foyer_keeps_it_for_every_provider() {
    let usage = |u: Value| {
        let events = run(&[
            data(json!({"content": "x"}), Some("stop")),
            json!({"choices": [], "usage": u}).to_string(),
            "[DONE]".into(),
        ])
        .unwrap();
        let u = done(&events).usage;
        (u.input, u.output, u.cache_read, u.cache_write)
    };
    // OpenAI counts the cached tokens inside prompt_tokens; Foyer's `input` is the uncached part.
    let openai = json!({"prompt_tokens": 220, "completion_tokens": 42,
        "prompt_tokens_details": {"cached_tokens": 100, "cache_write_tokens": 20}});
    assert_eq!(usage(openai), (Some(100), Some(42), Some(100), Some(20)));
    let deepseek =
        json!({"prompt_tokens": 50, "completion_tokens": 5, "prompt_cache_hit_tokens": 30});
    assert_eq!(usage(deepseek), (Some(20), Some(5), Some(30), None));
    let plain = json!({"prompt_tokens": 7, "completion_tokens": 1});
    assert_eq!(usage(plain), (Some(7), Some(1), None, None));
    assert_eq!(usage(json!(null)), (None, None, None, None));
    let odd = json!({"prompt_tokens": 5, "prompt_tokens_details": {"cached_tokens": 9}});
    assert_eq!(usage(odd).0, Some(0), "never negative");
}

#[test]
fn reasoning_fields_are_never_shown_but_a_refusal_is() {
    let events = run(&[
        data(
            json!({"reasoning_content": "thinking…", "reasoning": "x", "content": null}),
            None,
        ),
        data(json!({"refusal": "I can't help with that."}), None),
        data(json!({}), Some("stop")),
        "[DONE]".into(),
    ])
    .unwrap();
    let shown: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(shown, ["I can't help with that."]);
}

#[cfg(test)]
#[path = "chunks_edge_tests.rs"]
mod edge;

#[test]
fn reasoning_tokens_are_a_part_of_output_and_stay_unreported_when_absent() {
    let reasoning = |u: Value| {
        let events = run(&[
            data(json!({"content": "x"}), Some("stop")),
            json!({"choices": [], "usage": u}).to_string(),
            "[DONE]".into(),
        ])
        .unwrap();
        let u = done(&events).usage;
        (u.output, u.reasoning)
    };
    let with = json!({"prompt_tokens": 9, "completion_tokens": 40,
        "completion_tokens_details": {"reasoning_tokens": 30}});
    assert_eq!(reasoning(with), (Some(40), Some(30)));
    assert_eq!(
        reasoning(json!({"prompt_tokens": 9, "completion_tokens": 40})),
        (Some(40), None)
    );
}

#[path = "usage_chunks_tests.rs"]
mod usage;
