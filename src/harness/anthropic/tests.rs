//! The real adapter (HTTP, SSE, assembly, retries, cancellation) against the loopback fixture.
//! Nothing here reaches a network or uses a real credential.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::fixture::{Reply, Server, event, response};
use super::{Anthropic, AnthropicConfig, ApiKey};
use crate::harness::provider::{
    Cancel, ErrorKind, ModelRequest, Provider, ProviderError, StreamEvent, ToolSpec,
};

fn request() -> ModelRequest {
    ModelRequest {
        model: "claude-opus-5-5".into(),
        effort: Some("high".into()),
        system: "You are a test.".into(),
        tools: vec![ToolSpec {
            name: "read_file",
            description: "Reads a file.",
            schema: json!({"type": "object"}),
        }],
        messages: vec![json!({"role": "user", "content": "hi"})],
        max_tokens: 2000,
    }
}

fn run_with(
    replies: Vec<Reply>,
    tune: impl FnOnce(&mut AnthropicConfig),
    cancel: &Cancel,
) -> (Vec<StreamEvent>, Server) {
    let server = Server::start(replies);
    let mut config = AnthropicConfig::new(ApiKey::new("test-key-not-real").unwrap());
    config.endpoint = server.endpoint.clone();
    tune(&mut config);
    let mut events = Vec::new();
    Anthropic::new(config).stream(&request(), cancel, &mut |e| events.push(e));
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

#[test]
fn a_fragmented_response_is_assembled_exactly_whatever_the_chunking() {
    let body = response(
        "Reading — 🦀 now.",
        &[("toolu_1", "read_file", r#"{"path":"src/a.rs"}"#)],
        "tool_use",
    );
    for split in [1, 3, 7, 64, 0] {
        let (events, server) = run(vec![Reply::stream(&body, split)]);
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                StreamEvent::Text { index: 1, text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Reading — 🦀 now.", "split {split}");
        let StreamEvent::ToolCall(call) = &events[events.len() - 2] else {
            panic!("{events:?}")
        };
        assert_eq!((call.id.as_str(), call.index), ("toolu_1", 2));
        assert_eq!(call.input, Ok(json!({"path": "src/a.rs"})));
        let StreamEvent::Completed(done) = events.last().unwrap() else {
            panic!("{events:?}")
        };
        assert_eq!(done.stop, "tool_use");
        assert_eq!((done.usage.input, done.usage.output), (Some(120), Some(42)));
        assert_eq!(done.usage.cache_read, Some(100));
        let content = &done.message["content"];
        assert_eq!(
            content[0],
            json!({"type": "thinking", "thinking": "", "signature": "sig=="})
        );
        assert_eq!(content[2]["input"], json!({"path": "src/a.rs"}));
        let sent = &server.requests()[0];
        let header = |n: &str| {
            sent.headers
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(header("x-api-key").as_deref(), Some("test-key-not-real"));
        assert_eq!(header("anthropic-version").as_deref(), Some("2026-10-21"));
        assert_eq!(sent.body["tools"][0]["eager_input_streaming"], json!(true));
        assert_eq!(sent.body["output_config"]["effort"], json!("high"));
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
        "tool_use",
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
        panic!()
    };
    assert_eq!(
        done.message["content"][2]["input"],
        json!({}),
        "sent back as an object"
    );
}

#[test]
fn transient_failures_before_output_are_retried_and_others_are_not() {
    let ok = response("fine", &[], "end_turn");
    let overloaded = Reply::error(529, "overloaded_error", "Overloaded").header("retry-after", "0");
    let (events, server) = run(vec![overloaded, Reply::stream(&ok, 0)]);
    assert!(matches!(
        events[0],
        StreamEvent::Retrying { attempt: 1, .. }
    ));
    assert!(matches!(events.last(), Some(StreamEvent::Completed(_))));
    assert_eq!(server.requests().len(), 2);

    let (events, server) = run(vec![Reply::error(
        401,
        "authentication_error",
        "invalid x-api-key",
    )]);
    assert_eq!(failure(&events).kind, ErrorKind::Auth);
    assert_eq!(failure(&events).message, "invalid x-api-key");
    assert_eq!(server.requests().len(), 1);

    let far = Reply::error(429, "rate_limit_error", "slow down").header("retry-after", "600");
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
    let full = response("Some text that arrives.", &[], "end_turn");
    // Cut after the visible text arrived (the first block stop is the thinking block's).
    let cut = full.rfind("event: content_block_stop").unwrap();
    let mut mid_error = full[..cut].to_string();
    mid_error += &event(
        "error",
        json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}),
    );
    let (events, server) = run(vec![Reply::stream(&mid_error, 9)]);
    let e = failure(&events);
    assert_eq!((e.kind, e.partial), (ErrorKind::Overloaded, true));
    assert_eq!(server.requests().len(), 1);

    let (events, server) = run(vec![Reply::stream(&full[..cut], 9)]);
    let e = failure(&events);
    assert_eq!((e.kind, e.partial), (ErrorKind::Network, true));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn unknown_events_are_ignored_and_out_of_order_blocks_fail() {
    let mut body = event("future_event", json!({"anything": 1}));
    body += &response("ok", &[], "end_turn");
    let (events, _) = run(vec![Reply::stream(&body, 4)]);
    assert!(matches!(events.last(), Some(StreamEvent::Completed(_))));

    let bad = event("message_start", json!({"message": {"usage": {}}}))
        + &event(
            "content_block_start",
            json!({"index": 3, "content_block": {"type": "text", "text": ""}}),
        );
    let (events, _) = run(vec![Reply::stream(&bad, 0)]);
    assert_eq!(failure(&events).kind, ErrorKind::Protocol);
}

#[test]
fn stopping_returns_promptly_and_a_silent_stream_stalls() {
    let slow = Reply {
        chunks: vec![(Duration::from_secs(3), b"event: ping\n".to_vec())],
        ..Reply::stream("", 0)
    };
    let cancel = Cancel::default();
    let trigger = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        trigger.request();
    });
    let started = Instant::now();
    let (events, _) = run_with(vec![slow.clone()], |_| {}, &cancel);
    assert_eq!(failure(&events).kind, ErrorKind::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );

    let (events, _) = run_with(
        vec![slow],
        |c| {
            c.stall = Duration::from_millis(300);
            c.max_retries = 0;
        },
        &Cancel::default(),
    );
    assert_eq!(failure(&events).kind, ErrorKind::Stalled);
}

#[test]
fn completed_messages_keep_blocks_foyer_does_not_know() {
    let body = event(
        "message_start",
        json!({"message": {"usage": {"input_tokens": 3}}}),
    ) + &event(
        "content_block_start",
        json!({"index": 0, "content_block": {"type": "future_block", "data": [1, 2]}}),
    ) + &event(
        "content_block_delta",
        json!({"index": 0, "delta": {"type": "future_delta"}}),
    ) + &event("content_block_stop", json!({"index": 0}))
        + &event(
            "message_delta",
            json!({"delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 1}}),
        )
        + &event("message_stop", json!({}));
    let (events, _) = run(vec![Reply::stream(&body, 2)]);
    let StreamEvent::Completed(done) = events.last().unwrap() else {
        panic!("{events:?}")
    };
    assert_eq!(
        done.message["content"][0],
        json!({"type": "future_block", "data": [1, 2]})
    );
    assert_eq!(done.usage.cache_read, None::<u64>);
    let _: &Value = &done.message;
}

#[test]
fn expiry_during_retry_notification_prevents_another_attempt() {
    let clock = Cancel::manual();
    let budget = Duration::from_secs(10);
    let cancel = clock.with_budget(budget);
    let server = Server::start(vec![Reply::error(429, "rate_limit_error", "try again")]);
    let mut config = AnthropicConfig::new(ApiKey::new("test-key-not-real").unwrap());
    config.endpoint = server.endpoint.clone();
    let mut events = Vec::new();
    Anthropic::new(config).stream(&request(), &cancel, &mut |event| {
        if matches!(event, StreamEvent::Retrying { .. }) {
            clock.advance(budget);
        }
        events.push(event);
    });
    assert_eq!(server.requests().len(), 1);
    assert_eq!(failure(&events).kind, ErrorKind::Deadline);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, StreamEvent::Retrying { .. }))
    );
}
