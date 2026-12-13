//! The real adapter (HTTP, SSE, assembly, retries, cancellation) against the loopback fixture.
//! Nothing here reaches a network or uses a real credential.

use std::time::{Duration, Instant};

use serde_json::json;

use super::fixture::{error, response};
use super::{Dialect, OpenAi, OpenAiConfig};
use crate::harness::anthropic::ApiKey;
use crate::harness::anthropic::fixture::{Reply, Server};
use crate::harness::provider::{
    Cancel, ErrorKind, ModelRequest, Provider, ProviderError, StreamEvent, ToolSpec,
};

fn request() -> ModelRequest {
    ModelRequest {
        model: "gpt-5.5".into(),
        effort: Some("high".into()),
        system: "You are a test.".into(),
        tools: vec![ToolSpec {
            name: "read_file",
            description: "Reads a file.",
            schema: json!({"type": "object"}),
        }],
        messages: vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})],
        max_tokens: 2000,
    }
}

fn config(server: &Server) -> OpenAiConfig {
    let key = ApiKey::new("test-key-not-real");
    let mut config = OpenAiConfig::compatible(format!("{}/v1", server.endpoint), key);
    config.retry.initial = Duration::from_millis(1);
    config
}

fn run_with(
    replies: Vec<Reply>,
    tune: impl FnOnce(&mut OpenAiConfig),
    cancel: &Cancel,
) -> (Vec<StreamEvent>, Server) {
    let server = Server::start(replies);
    let mut config = config(&server);
    tune(&mut config);
    let mut events = Vec::new();
    OpenAi::new(config).stream(&request(), cancel, &mut |e| events.push(e));
    (events, server)
}

fn run(replies: Vec<Reply>) -> (Vec<StreamEvent>, Server) {
    run_with(replies, |_| {}, &Cancel::default())
}

fn failure(events: &[StreamEvent]) -> &ProviderError {
    match events.last() {
        Some(StreamEvent::Failed(e)) => e,
        other => panic!("expected a failure, got {other:?}"),
    }
}

fn completed(events: &[StreamEvent]) -> bool {
    matches!(events.last(), Some(StreamEvent::Completed(_)))
}

#[test]
fn a_fragmented_response_is_assembled_exactly_whatever_the_chunking() {
    let body = response(
        "Reading — 🦀 now.",
        &[("call_1", "read_file", r#"{"path":"src/a.rs"}"#)],
        "tool_calls",
    );
    for split in [1, 3, 7, 64, 0] {
        let (events, server) = run_with(
            vec![Reply::stream(&body, split)],
            |c| c.dialect = Dialect::openai(),
            &Cancel::default(),
        );
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                StreamEvent::Text { index: 0, text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Reading — 🦀 now.", "split {split}");
        let StreamEvent::ToolCall(call) = &events[events.len() - 2] else {
            panic!("{events:?}")
        };
        assert_eq!((call.id.as_str(), call.index), ("call_1", 1));
        assert_eq!(call.input, Ok(json!({"path": "src/a.rs"})));
        let StreamEvent::Completed(done) = events.last().unwrap() else {
            panic!("{events:?}")
        };
        assert_eq!(done.stop, "tool_use");
        assert_eq!((done.usage.input, done.usage.output), (Some(120), Some(42)));
        assert_eq!(done.usage.cache_read, Some(100));
        assert_eq!(
            done.message["content"][1]["input"],
            json!({"path": "src/a.rs"})
        );

        let sent = &server.requests()[0];
        let header = |n: &str| {
            sent.headers
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(sent.path, "/v1/chat/completions");
        assert_eq!(header("authorization"), Some("Bearer test-key-not-real"));
        assert_eq!(header("accept"), Some("text/event-stream"));
        assert_eq!(sent.body["stream_options"], json!({"include_usage": true}));
        assert_eq!(sent.body["reasoning_effort"], "high");
        assert_eq!(sent.body["max_completion_tokens"], 2000);
        assert_eq!(sent.body["messages"][0]["role"], "system");
        assert!(!sent.body.to_string().contains("test-key-not-real"));
    }
}

#[test]
fn several_tool_calls_and_malformed_input_are_reported_separately() {
    let body = response(
        "",
        &[
            ("t1", "read_file", r#"{"path":"a"}"#),
            ("t2", "read_file", r#"{"path": "#),
        ],
        "tool_calls",
    );
    let (events, _) = run(vec![Reply::stream(&body, 5)]);
    let calls: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::ToolCall(c) => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].input.is_ok());
    assert!(calls[1].input.is_err(), "never guessed from partial JSON");
    let StreamEvent::Completed(done) = events.last().unwrap() else {
        panic!("{events:?}")
    };
    assert_eq!(
        done.message["content"][1]["input"],
        json!({}),
        "sent back as an object"
    );
}

#[test]
fn transient_failures_before_output_are_retried_the_way_the_sdk_does() {
    let ok = response("fine", &[], "stop");
    let limited = error(429, "slow down", "requests", Some("rate_limit_exceeded"))
        .header("retry-after-ms", "1");
    let (events, server) = run(vec![limited, Reply::stream(&ok, 0)]);
    assert!(matches!(
        events[0],
        StreamEvent::Retrying { attempt: 1, .. }
    ));
    assert!(completed(&events));
    assert_eq!(server.requests().len(), 2);

    // Two retries, then the third failure is final.
    let down = || error(500, "The server had an error", "server_error", None);
    let (events, server) = run(vec![down(), down(), down(), Reply::stream(&ok, 0)]);
    assert_eq!(failure(&events).kind, ErrorKind::Server);
    assert_eq!(server.requests().len(), 3);
    let (events, _) = run(vec![down(), down(), Reply::stream(&ok, 0)]);
    assert!(completed(&events));

    // The server's `x-should-retry` decides.
    let (events, server) = run(vec![
        down().header("x-should-retry", "false"),
        Reply::stream(&ok, 0),
    ]);
    assert_eq!(failure(&events).kind, ErrorKind::Server);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn failures_that_waiting_cannot_fix_are_not_retried() {
    let (events, server) = run(vec![error(
        401,
        "Incorrect API key",
        "invalid_request_error",
        Some("invalid_api_key"),
    )]);
    assert_eq!(failure(&events).kind, ErrorKind::Auth);
    assert_eq!(failure(&events).message, "Incorrect API key");
    assert_eq!(failure(&events).status, Some(401));
    assert_eq!(server.requests().len(), 1);

    let quota = error(
        429,
        "You exceeded your current quota",
        "insufficient_quota",
        Some("insufficient_quota"),
    );
    let (events, server) = run(vec![quota]);
    assert_eq!(failure(&events).kind, ErrorKind::Permission);
    assert_eq!(server.requests().len(), 1);

    let far = error(429, "slow down", "requests", None).header("retry-after", "600");
    let (events, server) = run(vec![far]);
    let e = failure(&events);
    assert_eq!(
        (e.kind, e.retry_after),
        (ErrorKind::RateLimited, Some(Duration::from_secs(600)))
    );
    assert_eq!(
        server.requests().len(),
        1,
        "a long wait is reported, not slept through"
    );
}

#[test]
fn failures_after_output_are_partial_and_never_repeated() {
    let full = response("Some text that arrives.", &[], "stop");
    let cut = full.find("\"finish_reason\":\"stop\"").unwrap();
    let cut = full[..cut].rfind("data: ").unwrap();
    let mut mid_error = full[..cut].to_string();
    mid_error +=
        "data: {\"error\":{\"message\":\"The server had an error\",\"type\":\"server_error\"}}\n\n";
    let (events, server) = run(vec![Reply::stream(&mid_error, 9)]);
    let e = failure(&events);
    assert_eq!((e.kind, e.partial), (ErrorKind::Server, true));
    assert_eq!(server.requests().len(), 1);

    let (events, server) = run(vec![Reply::stream(&full[..cut], 9)]);
    let e = failure(&events);
    assert_eq!((e.kind, e.partial), (ErrorKind::Network, true));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_stream_without_done_completes_and_an_empty_one_is_a_network_failure() {
    let full = response("ok", &[], "stop");
    let without = full.replace("data: [DONE]\n\n", "");
    let (events, _) = run(vec![Reply::stream(&without, 7)]);
    assert!(completed(&events));
    let (events, server) = run(vec![
        Reply::stream("", 0),
        Reply::stream("", 0),
        Reply::stream("", 0),
    ]);
    assert_eq!(failure(&events).kind, ErrorKind::Network);
    assert_eq!(
        server.requests().len(),
        3,
        "nothing arrived, so it was retried"
    );
}

#[test]
fn a_server_that_ignores_stream_answers_with_one_document() {
    let message = json!({"object": "chat.completion", "choices": [{"index": 0, "finish_reason": "stop",
        "message": {"role": "assistant", "content": "whole"}}],
        "usage": {"prompt_tokens": 9, "completion_tokens": 2}});
    let reply = Reply {
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        chunks: vec![(Duration::ZERO, message.to_string().into_bytes())],
    };
    let (events, _) = run(vec![reply]);
    assert!(matches!(&events[0], StreamEvent::Text { text, .. } if text == "whole"));
    let StreamEvent::Completed(done) = events.last().unwrap() else {
        panic!("{events:?}")
    };
    assert_eq!(
        (done.stop.as_str(), done.usage.input),
        ("end_turn", Some(9))
    );
}

#[cfg(test)]
#[path = "transport_edge_tests.rs"]
mod edge;
