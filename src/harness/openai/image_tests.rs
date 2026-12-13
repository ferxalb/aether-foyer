//! Images in the canonical transcript become `image_url` parts (Chat Completions) and
//! `input_image` parts (Responses), in the order they were written; a message without an
//! image keeps its plain-string form, so nothing that was sent before changes.

use serde_json::{Value, json};

use super::responses::wire as responses;
use super::wire;

fn image(data: &str) -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}})
}

fn message() -> Value {
    json!({"role": "user", "content": [
        {"type": "text", "text": "[Foyer: attached image 1 of 1]"},
        image("QUJD"),
        {"type": "text", "text": "what is this?"},
    ]})
}

#[test]
fn chat_completions_gets_ordered_parts_with_a_data_url() {
    let out = wire::messages("sys", &[message()]);
    let user = &out[1];
    assert_eq!(user["role"], "user");
    let parts = user["content"].as_array().unwrap();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0], json!({"type": "text", "text": "[Foyer: attached image 1 of 1]"}));
    assert_eq!(
        parts[1],
        json!({"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}})
    );
    assert_eq!(parts[2]["text"], "what is this?");
}

#[test]
fn responses_gets_input_text_and_input_image_parts() {
    let out = responses::input(&[message()]);
    let parts = out[0]["content"].as_array().unwrap();
    assert_eq!(parts[0]["type"], "input_text");
    assert_eq!(
        parts[1],
        json!({"type": "input_image", "image_url": "data:image/png;base64,QUJD"})
    );
    assert_eq!(parts[2], json!({"type": "input_text", "text": "what is this?"}));
}

#[test]
fn without_an_image_the_content_stays_a_plain_string() {
    let plain = json!({"role": "user", "content": [{"type": "text", "text": "hi"}]});
    assert_eq!(wire::messages("sys", &[plain.clone()])[1]["content"], "hi");
    assert_eq!(responses::input(&[plain])[0]["content"], "hi");
}

#[test]
fn a_malformed_image_block_is_left_out_not_sent() {
    let bad = json!({"role": "user", "content": [
        {"type": "text", "text": "hi"},
        {"type": "image", "source": {"type": "url", "url": "https://example.test/a.png"}},
        {"type": "image", "source": {"type": "base64", "media_type": "image/svg+xml", "data": "AA"}},
    ]});
    assert_eq!(wire::messages("sys", &[bad.clone()])[1]["content"], "hi");
    assert_eq!(responses::input(&[bad])[0]["content"], "hi");
}

#[test]
fn tool_results_still_come_first_next_to_an_image_message() {
    let mixed = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": "ok"},
        image("QUJD"),
    ]});
    let out = wire::messages("sys", &[mixed]);
    assert_eq!(out[1]["role"], "tool");
    assert_eq!(out[2]["role"], "user");
}
