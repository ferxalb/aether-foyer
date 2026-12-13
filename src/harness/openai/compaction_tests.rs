//! OpenAI's server-side compaction on the Responses API through the real adapter: requested
//! only for OpenAI's own API and the models documented to take part, and the encrypted
//! `compaction` item is kept as received and sent back in the place it was produced.

use serde_json::{Value, json};

use super::fixture::responses_event;
use super::responses::{request::body, wire};
use super::wire as chat;
use super::{Api, Dialect, OpenAi, OpenAiConfig};
use crate::harness::anthropic::ApiKey;
use crate::harness::anthropic::fixture::{Reply, Server};
use crate::harness::provider::{Cancel, ModelRequest, OPENAI_COMPACTION, Provider, StreamEvent};

fn request(model: &str) -> ModelRequest {
    ModelRequest {
        model: model.into(),
        effort: None,
        system: "system".into(),
        tools: Vec::new(),
        messages: vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})],
        max_tokens: 1000,
    }
}

fn openai() -> OpenAiConfig {
    OpenAiConfig::openai(ApiKey::new("sk-test-secret").unwrap())
}

#[test]
fn compaction_is_requested_only_where_it_is_documented() {
    let sent = body(&request("gpt-6.2-astra"), &openai());
    assert_eq!(
        sent["context_management"],
        json!([{"type": "compaction", "compact_threshold": 100000}])
    );
    assert!(sent["store"] == false, "still stateless");
    let old = body(&request("gpt-5.5"), &openai());
    assert!(
        old.get("context_management").is_none(),
        "an undocumented model"
    );
    let compatible = OpenAiConfig::compatible("http://127.0.0.1:11434/v1", None);
    let other = body(&request("gpt-6.2-astra"), &compatible);
    assert!(
        other.get("context_management").is_none(),
        "not OpenAI's own API"
    );
    let mut off = openai();
    off.compaction = None;
    assert!(
        body(&request("gpt-6.2-astra"), &off)
            .get("context_management")
            .is_none()
    );
}

fn item() -> Value {
    json!({"type": "compaction", "id": "cmp_001", "encrypted_content": "gAAA-opaque=="})
}

fn compacting_stream() -> String {
    let mut s = responses_event(
        "response.created",
        json!({"response": {"status": "in_progress"}}),
    );
    s += &responses_event(
        "response.output_item.done",
        json!({"output_index": 0, "item": item()}),
    );
    let message = json!({"type": "message", "role": "assistant",
        "content": [{"type": "output_text", "text": "Continuing."}]});
    s += &responses_event(
        "response.output_item.done",
        json!({"output_index": 1, "item": message}),
    );
    let usage = json!({"input_tokens": 50, "output_tokens": 5});
    s + &responses_event(
        "response.completed",
        json!({"response": {"status": "completed", "usage": usage}}),
    )
}

#[test]
fn the_compaction_item_is_kept_whole_and_replayed_in_place() {
    let server = Server::start(vec![Reply::stream(&compacting_stream(), 7)]);
    let mut config = OpenAiConfig::compatible(format!("{}/v1", server.endpoint), None);
    config.api = Api::Responses;
    config.dialect = Dialect::openai();
    let mut events = Vec::new();
    OpenAi::new(config).stream(&request("gpt-6.2-astra"), &Cancel::default(), &mut |e| {
        events.push(e)
    });
    let Some(StreamEvent::Completed(done)) = events.last() else {
        panic!("{events:?}")
    };
    let block = json!({"type": OPENAI_COMPACTION, "item": item()});
    assert_eq!(done.message["content"][0], block);
    assert_eq!(done.message["content"][1]["text"], "Continuing.");
    assert_eq!(
        server.requests()[0].body["context_management"][0]["type"],
        "compaction"
    );

    let next = [
        json!({"role": "user", "content": "hi"}),
        done.message.clone(),
    ];
    let input = wire::input(&next);
    assert_eq!(input[0], json!({"role": "user", "content": "hi"}));
    assert_eq!(
        input[1],
        item(),
        "the item as received, before what followed it"
    );
    assert_eq!(input[2]["content"], "Continuing.");
}

#[test]
fn an_empty_compaction_item_is_not_kept() {
    let empty = json!({"type": "compaction", "id": "cmp_2", "encrypted_content": ""});
    let mut s = responses_event(
        "response.output_item.done",
        json!({"output_index": 0, "item": empty}),
    );
    s += &responses_event(
        "response.completed",
        json!({"response": {"status": "completed", "output": []}}),
    );
    let server = Server::start(vec![Reply::stream(&s, 0)]);
    let mut config = OpenAiConfig::compatible(format!("{}/v1", server.endpoint), None);
    config.api = Api::Responses;
    config.dialect = Dialect::openai();
    let mut events = Vec::new();
    OpenAi::new(config).stream(&request("gpt-6.2-astra"), &Cancel::default(), &mut |e| {
        events.push(e)
    });
    let Some(StreamEvent::Completed(done)) = events.last() else {
        panic!("{events:?}")
    };
    assert_eq!(done.message["content"], json!([]));
}

#[test]
fn chat_completions_has_no_compaction_and_never_sees_the_item() {
    let block = json!({"type": OPENAI_COMPACTION, "item": item()});
    let messages = [json!({"role": "assistant",
        "content": [block, {"type": "text", "text": "ok"}]})];
    let sent = chat::messages("system", &messages);
    assert_eq!(sent[1], json!({"role": "assistant", "content": "ok"}));
}
