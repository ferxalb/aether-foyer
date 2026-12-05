//! The Chat Completions transport at its edges: credentials, bad endpoints, stop and deadline.

use super::*;

#[test]
fn keys_travel_only_as_configured_and_never_to_a_redirect_target() {
    let ok = || Reply::stream(&response("ok", &[], "stop"), 0);
    let (_, server) = run_with(vec![ok()], |c| c.key = None, &Cancel::default());
    let sent = &server.requests()[0];
    assert!(
        sent.headers.iter().all(|(k, _)| k != "authorization"),
        "keyless means no header"
    );

    let redirect = Reply {
        status: 307,
        headers: vec![("location".into(), "http://127.0.0.1:1/elsewhere".into())],
        chunks: Vec::new(),
    };
    let (events, server) = run(vec![redirect.clone(), redirect.clone(), redirect]);
    assert!(matches!(events.last(), Some(StreamEvent::Failed(_))));
    assert!(
        server
            .requests()
            .iter()
            .all(|r| r.path == "/v1/chat/completions")
    );
}

#[test]
fn an_unusable_endpoint_fails_without_a_request() {
    let mut config = OpenAiConfig::compatible("http://example.com/v1", ApiKey::new("k"));
    config.retry.max_retries = 0;
    let mut events = Vec::new();
    OpenAi::new(config).stream(&request(), &Cancel::default(), &mut |e| events.push(e));
    assert_eq!(failure(&events).kind, ErrorKind::InvalidRequest);
    assert_eq!(events.len(), 1);
}

#[test]
fn stopping_returns_promptly_and_a_silent_stream_stalls() {
    let slow = Reply {
        chunks: vec![(Duration::from_secs(3), b": ping\n".to_vec())],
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
            c.retry.max_retries = 0;
        },
        &Cancel::default(),
    );
    assert_eq!(failure(&events).kind, ErrorKind::Stalled);
}

#[test]
fn expiry_during_the_retry_notification_prevents_another_attempt() {
    let clock = Cancel::manual();
    let budget = Duration::from_secs(10);
    let cancel = clock.with_budget(budget);
    let server = Server::start(vec![error(429, "try again", "requests", None)]);
    let mut events = Vec::new();
    OpenAi::new(config(&server)).stream(&request(), &cancel, &mut |event| {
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

#[test]
fn stop_or_deadline_does_not_deliver_a_tool_or_completion_already_buffered() {
    let body = response(
        "visible",
        &[("call", "read_file", r#"{"path":"file"}"#)],
        "tool_calls",
    );
    for expected in [ErrorKind::Cancelled, ErrorKind::Deadline]
        .into_iter()
        .cycle()
        .take(8)
    {
        let server = Server::start(vec![Reply::stream(&body, 0)]);
        let budget = Duration::from_secs(1);
        let cancel = Cancel::manual().with_budget(budget);
        let mut events: Vec<StreamEvent> = Vec::new();
        OpenAi::new(config(&server)).stream(&request(), &cancel, &mut |event| {
            if matches!(event, StreamEvent::Text { .. }) {
                if expected == ErrorKind::Deadline {
                    cancel.advance(budget);
                } else {
                    cancel.request();
                }
            }
            events.push(event);
        });
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, StreamEvent::ToolCall(_) | StreamEvent::Completed(_)))
        );
        let e = failure(&events);
        assert_eq!(e.kind, expected);
        assert!(e.partial);
    }
}

#[test]
fn the_reader_worker_is_released_once_the_response_ends() {
    let server = Server::start(vec![Reply::stream(&response("ok", &[], "stop"), 0)]);
    let provider = OpenAi::new(config(&server));
    provider.stream(&request(), &Cancel::default(), &mut |_| {});
    let start = Instant::now();
    while provider.active_readers() > 0 && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(provider.active_readers(), 0);
}
