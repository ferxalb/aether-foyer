use serde_json::json;

use super::*;

fn tool_use(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "tool_use", "id": id, "name": name, "input": input})
}

fn reasoning(id: &str) -> Value {
    json!({"type": REASONING_BLOCK, "item": {
        "type": "reasoning", "id": id, "summary": [], "encrypted_content": "enc=="}})
}

#[test]
fn a_turn_becomes_items_in_order() {
    let items = input(&[
        json!({"role": "user", "content": [{"type": "text", "text": "fix it"}]}),
        json!({"role": "assistant", "content": [
            reasoning("rs_1"),
            {"type": "text", "text": "Reading."},
            tool_use("call_1", "read_file", json!({"path": "a.rs"})),
        ]}),
        json!({"role": "user", "content": [
            {"type": "text", "text": "note"},
            {"type": "tool_result", "tool_use_id": "call_1", "content": "fn main() {}"},
        ]}),
    ]);
    assert_eq!(
        items,
        vec![
            json!({"role": "user", "content": "fix it"}),
            json!({"type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "enc=="}),
            json!({"type": "message", "role": "assistant", "content": "Reading."}),
            json!({"type": "function_call", "call_id": "call_1", "name": "read_file",
                "arguments": "{\"path\":\"a.rs\"}"}),
            json!({"type": "function_call_output", "call_id": "call_1", "output": "fn main() {}"}),
            json!({"role": "user", "content": "note"}),
        ]
    );
}

#[test]
fn reasoning_stays_ahead_of_the_item_it_belongs_to() {
    let items = input(&[json!({"role": "assistant", "content": [
        {"type": "text", "text": "first"},
        reasoning("rs_2"),
        tool_use("c", "t", json!({})),
    ]})]);
    let kinds: Vec<&str> = items.iter().map(|i| i["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["message", "reasoning", "function_call"]);
}

#[test]
fn reasoning_nothing_follows_is_dropped() {
    let items = input(&[json!({"role": "assistant", "content": [reasoning("rs_3")]})]);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["content"], NO_VISIBLE_CONTENT);
    let trailing = input(&[json!({"role": "assistant", "content": [
        {"type": "text", "text": "done"}, reasoning("rs_4")]})]);
    assert_eq!(trailing.len(), 1);
    assert_eq!(trailing[0]["type"], "message");
}

#[test]
fn other_providers_blocks_and_odd_input_are_not_sent() {
    let items = input(&[
        json!({"role": "assistant", "content": [
            {"type": "thinking", "thinking": "hm", "signature": "s"},
            {"type": "redacted_thinking", "data": "x"},
            {"type": "text", "text": "ok"},
            tool_use("c", "t", json!("not an object")),
        ]}),
        json!({"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "c", "content": ""}]}),
    ]);
    assert_eq!(items[0]["content"], "ok");
    assert_eq!(items[1]["arguments"], "{}");
    assert_eq!(items[2]["output"], NO_OUTPUT);
    assert!(items.iter().all(|i| i.get("id").is_none()));
}

#[test]
fn plain_string_content_and_split_text_blocks() {
    let items = input(&[
        json!({"role": "user", "content": "hello"}),
        json!({"role": "assistant", "content": [
            {"type": "text", "text": "a"}, {"type": "text", "text": "b"}]}),
    ]);
    assert_eq!(items[0], json!({"role": "user", "content": "hello"}));
    assert_eq!(items[1]["content"], "a\n\nb");
}

#[test]
fn the_translation_is_a_pure_prefix_function() {
    let a = vec![json!({"role": "user", "content": "x"})];
    let mut b = a.clone();
    b.push(json!({"role": "assistant", "content": [{"type": "text", "text": "y"}]}));
    let (first, second) = (input(&a), input(&b));
    assert_eq!(second[..first.len()], first[..]);
}
