//! The Chat Completions assembler at its edges: other choices, errors, early ends, limits.

use super::*;

#[test]
fn only_the_first_choice_is_read_and_nothing_follows_the_end() {
    let other = json!({"choices": [{"index": 1, "delta": {"content": "second"}}]}).to_string();
    let events = run(&[
        other,
        data(json!({"content": "first"}), Some("stop")),
        data(json!({"content": "after the finish"}), None),
        "[DONE]".into(),
        data(json!({"content": "after done"}), None),
    ])
    .unwrap();
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "first");
    assert_eq!(done(&events).message["content"][0]["text"], "first");
}

#[test]
fn an_error_inside_the_stream_fails_the_response_and_says_whether_output_was_shown() {
    let error = json!({"error": {"message": "The server had an error", "type": "server_error"}})
        .to_string();
    let e = run(std::slice::from_ref(&error)).unwrap_err();
    assert_eq!(
        (e.kind, e.partial, e.message.as_str()),
        (ErrorKind::Server, false, "The server had an error")
    );
    let e = run(&[data(json!({"content": "hi"}), None), error]).unwrap_err();
    assert!(e.partial, "text had been shown");
    let mut assembler = Assembler::new(Some("sk-live-1234567890".into()));
    let leaky = json!({"error": {"message": "bad key sk-live-1234567890"}}).to_string();
    assert_eq!(
        assembler.take(&leaky).unwrap_err().message,
        "bad key <redacted>"
    );
}

#[test]
fn a_stream_that_breaks_the_protocol_or_ends_early_is_an_error() {
    assert_eq!(
        run(&strings(&["{not json"])).unwrap_err().kind,
        ErrorKind::Protocol
    );
    let mut assembler = Assembler::new(None);
    assembler
        .take(&data(json!({"content": "partial"}), None))
        .unwrap();
    let e = assembler.end_of_stream().unwrap_err();
    assert_eq!(
        (e.kind, e.partial),
        (ErrorKind::Network, true),
        "cut off after output"
    );
    let mut finished = Assembler::new(None);
    finished
        .take(&data(json!({"content": "ok"}), Some("stop")))
        .unwrap();
    assert!(matches!(
        finished.end_of_stream().unwrap().last(),
        Some(StreamEvent::Completed(_))
    ));
    // Blank payloads and non-object JSON carry nothing.
    assert!(run(&strings(&["", "  ", "null", "7"])).unwrap().is_empty());
}

#[test]
fn oversized_or_too_many_tool_calls_are_refused() {
    let big = "x".repeat(MAX_TOOL_INPUT + 1);
    let e = run(&[calls(
        json!([{"index": 0, "id": "a", "function": {"name": "n", "arguments": big}}]),
    )])
    .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Protocol);
    let many: Vec<Value> = (0..129)
        .map(|i| json!({"index": i, "id": format!("c{i}"), "function": {"name": "n", "arguments": "{}"}}))
        .collect();
    assert_eq!(
        run(&[calls(Value::Array(many))]).unwrap_err().kind,
        ErrorKind::Protocol
    );
}
