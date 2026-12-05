//! The adapter on the Responses API (HTTP, SSE, assembly, retries) against the loopback
//! fixture. Nothing here reaches a network or uses a real credential.

use std::time::Duration;

use serde_json::{Value, json};

use super::fixture::{error, responses_event, responses_stream};
use super::responses::wire::REASONING_BLOCK;
use super::{Api, Dialect, OpenAi, OpenAiConfig};
use crate::harness::anthropic::ApiKey;
use crate::harness::anthropic::fixture::{Reply, Server};
use crate::harness::provider::{Cancel, ErrorKind, ModelRequest, Provider, StreamEvent, ToolSpec};

fn request(messages: Vec<Value>) -> ModelRequest {
    ModelRequest {
        model: "gpt-5.5".into(),
        effort: Some("high".into()),
        system: "You are a test.".into(),
        tools: vec![ToolSpec {
            name: "read_file",
            description: "Reads a file.",
            schema: json!({"type": "object"}),
        }],
        messages,
        max_tokens: 2000,
    }
}

fn first_message() -> Vec<Value> {
    vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})]
}

fn provider(server: &Server) -> OpenAi {
    let key = ApiKey::new("test-key-not-real");
    let mut config = OpenAiConfig::compatible(format!("{}/v1", server.endpoint), key);
    config.api = Api::Responses;
    config.dialect = Dialect::openai();
    config.retry.initial = Duration::from_millis(1);
    OpenAi::new(config)
}

fn stream(provider: &OpenAi, messages: Vec<Value>) -> Vec<StreamEvent> {
    let mut events = Vec::new();
    provider.stream(&request(messages), &Cancel::default(), &mut |e| {
        events.push(e)
    });
    events
}

fn completion(events: &[StreamEvent]) -> &crate::harness::provider::Completion {
    match events.last() {
        Some(StreamEvent::Completed(done)) => done,
        other => panic!("expected a completion, got {other:?}"),
    }
}

#[test]
fn a_fragmented_response_is_assembled_exactly_whatever_the_chunking() {
    let body = responses_stream(
        "Reading — 🦀 now.",
        &[("call_1", "read_file", r#"{"path":"src/a.rs"}"#)],
        Some("enc=="),
    );
    for split in [1, 3, 7, 64, 0] {
        let server = Server::start(vec![Reply::stream(&body, split)]);
        let events = stream(&provider(&server), first_message());
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                StreamEvent::Text { index: 1, text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Reading — 🦀 now.", "split {split}");
        let done = completion(&events);
        assert_eq!(done.stop, "tool_use");
        assert_eq!((done.usage.input, done.usage.output), (Some(120), Some(42)));
        assert_eq!(done.message["content"][0]["type"], REASONING_BLOCK);
        assert_eq!(
            done.message["content"][2]["input"],
            json!({"path": "src/a.rs"})
        );

        let sent = &server.requests()[0];
        let header = |n: &str| {
            sent.headers
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(sent.path, "/v1/responses");
        assert_eq!(header("authorization"), Some("Bearer test-key-not-real"));
        assert_eq!(header("accept"), Some("text/event-stream"));
        assert_eq!(sent.body["instructions"], "You are a test.");
        assert_eq!(sent.body["max_output_tokens"], 2000);
        assert_eq!(sent.body["reasoning"], json!({"effort": "high"}));
        assert_eq!(sent.body["store"], false);
        assert_eq!(sent.body["include"], json!(["reasoning.encrypted_content"]));
        assert_eq!(sent.body["tools"][0]["strict"], false);
        assert!(sent.body.get("messages").is_none());
        assert!(!sent.body.to_string().contains("test-key-not-real"));
    }
}

#[test]
fn reasoning_comes_back_ahead_of_its_call_on_the_next_request() {
    let first = responses_stream("", &[("call_1", "read_file", "{}")], Some("enc=="));
    let second = responses_stream("All done.", &[], None);
    let server = Server::start(vec![Reply::stream(&first, 0), Reply::stream(&second, 0)]);
    let provider = provider(&server);
    let mut messages = first_message();
    let events = stream(&provider, messages.clone());
    messages.push(completion(&events).message.clone());
    messages.push(json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "call_1", "content": "contents"}]}));
    let events = stream(&provider, messages);
    assert_eq!(completion(&events).stop, "end_turn");

    let sent = server.requests();
    let input = sent[1].body["input"].as_array().unwrap();
    let kinds: Vec<&str> = input
        .iter()
        .map(|i| i["type"].as_str().or(i["role"].as_str()).unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["user", "reasoning", "function_call", "function_call_output"]
    );
    assert_eq!(input[1]["encrypted_content"], "enc==");
    assert_eq!(input[2]["call_id"], "call_1");
    // The first request's input is a prefix of the second's: what the prompt cache keys on.
    let before = sent[0].body["input"].as_array().unwrap();
    assert_eq!(input[..before.len()], before[..]);
}

#[test]
fn a_transient_failure_before_output_is_retried() {
    let body = responses_stream("ok", &[], None);
    let server = Server::start(vec![
        error(500, "server broke", "server_error", None),
        Reply::stream(&body, 0),
    ]);
    let events = stream(&provider(&server), first_message());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, StreamEvent::Retrying { attempt: 1, .. }))
    );
    assert_eq!(completion(&events).stop, "end_turn");
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn a_failure_after_output_is_reported_partial_and_never_repeated() {
    let body = responses_event(
        "response.output_text.delta",
        json!({"output_index": 0, "content_index": 0, "delta": "Half"}),
    ) + &responses_event(
        "response.failed",
        json!({"response": {"status": "failed",
            "error": {"code": "server_error", "message": "the model crashed"}}}),
    );
    let server = Server::start(vec![Reply::stream(&body, 0)]);
    let events = stream(&provider(&server), first_message());
    let Some(StreamEvent::Failed(failure)) = events.last() else {
        panic!("{events:?}")
    };
    assert_eq!(failure.kind, ErrorKind::Server);
    assert!(failure.partial && failure.message.contains("the model crashed"));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_server_that_ignores_stream_answers_with_one_document() {
    let body = json!({"object": "response", "status": "completed",
        "output": [{"type": "message", "role": "assistant",
            "content": [{"type": "output_text", "text": "whole"}]}],
        "usage": {"input_tokens": 9, "output_tokens": 2}});
    let reply = Reply {
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        chunks: vec![(Duration::ZERO, body.to_string().into_bytes())],
    };
    let server = Server::start(vec![reply]);
    let events = stream(&provider(&server), first_message());
    assert!(matches!(&events[0], StreamEvent::Text { text, .. } if text == "whole"));
    assert_eq!(completion(&events).usage.input, Some(9));
}

#[test]
fn a_stream_cut_before_the_final_event_is_not_a_completed_response() {
    let body = responses_stream("partial", &[], None);
    let cut = &body[..body.find("event: response.completed").unwrap()];
    let server = Server::start(vec![Reply::stream(cut, 0)]);
    let events = stream(&provider(&server), first_message());
    let Some(StreamEvent::Failed(failure)) = events.last() else {
        panic!("{events:?}")
    };
    assert!(failure.partial);
}
