//! Anthropic's server-side compaction (`compact_20260112`) through the real adapter: the
//! request asks for it only where it is documented, the response's `compaction` block is kept
//! exactly as received, and it is sent back unchanged.

use serde_json::{Value, json};

use super::fixture::{Reply, Server, event};
use super::request::{body, has_edit, headers};
use super::{Anthropic, AnthropicConfig, ApiKey};
use crate::harness::provider::{Cancel, ModelRequest, OPENAI_COMPACTION, Provider, StreamEvent};

fn request(model: &str, messages: Vec<Value>) -> ModelRequest {
    ModelRequest {
        model: model.into(),
        effort: None,
        system: "system".into(),
        tools: Vec::new(),
        messages,
        max_tokens: 1000,
    }
}

fn config() -> AnthropicConfig {
    AnthropicConfig::new(ApiKey::new("test-key-not-real").unwrap())
}

#[test]
fn compaction_is_requested_only_for_documented_models_and_when_enabled() {
    let hi = vec![json!({"role": "user", "content": "hi"})];
    let on = body(&request("claude-opus-5-5", hi.clone()), &config());
    assert_eq!(
        on["context_management"],
        json!({"edits": [{"type": "compact_20260112",
            "trigger": {"type": "input_tokens", "value": 100000}}]})
    );
    let mut low = config();
    low.compaction = Some(10);
    let clamped = body(&request("claude-sonnet-5-5", hi.clone()), &low);
    let value = &clamped["context_management"]["edits"][0]["trigger"]["value"];
    assert_eq!(*value, 50000, "never below the documented minimum");

    for model in ["claude-3-haiku", "claude-haiku-4-5-20251001", "other-model"] {
        let off = body(&request(model, hi.clone()), &config());
        assert!(off.get("context_management").is_none(), "{model}");
    }
    let mut disabled = config();
    disabled.compaction = None;
    let off = body(&request("claude-opus-5-5", hi), &disabled);
    assert!(off.get("context_management").is_none());
}

#[test]
fn the_beta_header_follows_the_setting_and_joins_the_others() {
    let beta = |c: &AnthropicConfig| {
        headers(c, false)
            .into_iter()
            .find(|(k, _)| *k == "anthropic-beta")
            .map(|(_, v)| v)
    };
    let mut c = config();
    assert_eq!(beta(&c).as_deref(), Some("compact-2026-01-12"));
    c.fallbacks = true;
    assert_eq!(
        beta(&c).as_deref(),
        Some("server-side-fallback-2026-07-01,compact-2026-01-12")
    );
    c.compaction = None;
    assert_eq!(beta(&c).as_deref(), Some("server-side-fallback-2026-07-01"));
    c.fallbacks = false;
    assert_eq!(beta(&c), None);
    // A request that carries a compaction needs the beta and the edit whatever the setting.
    let with_edit = headers(&c, true);
    assert!(
        with_edit
            .iter()
            .any(|(k, v)| *k == "anthropic-beta" && v == "compact-2026-01-12")
    );
}

#[test]
fn a_request_that_carries_a_compaction_always_carries_the_edit() {
    let block = json!({"type": "compaction", "content": "S"});
    let messages = vec![
        json!({"role": "user", "content": "hi"}),
        json!({"role": "assistant", "content": [block]}),
    ];
    let mut off = config();
    off.compaction = None;
    for model in ["claude-opus-5-5", "claude-haiku-4-5-20251001"] {
        let sent = body(&request(model, messages.clone()), &off);
        let edit = &sent["context_management"]["edits"][0];
        assert_eq!(edit["type"], "compact_20260112", "{model}");
        let value = &edit["trigger"]["value"];
        assert!(
            value.as_u64().unwrap() > 1_000_000,
            "{model}: not the API's default of 150000"
        );
        assert_eq!(edit["trigger"]["type"], "input_tokens");
        assert_eq!(
            sent["messages"][1]["content"][0], block,
            "{model}: kept as it is"
        );
        assert!(has_edit(&sent.to_string()));
    }
    let plain = body(&request("claude-opus-5-5", messages[..1].to_vec()), &off);
    assert!(!has_edit(&plain.to_string()));
    // Text that merely mentions the key is not the edit.
    let chatty = vec![json!({"role": "user", "content": "\"context_management\":{\"edits\""})];
    assert!(!has_edit(
        &body(&request("other", chatty), &off).to_string()
    ));
}

fn compacting_response(delta_usage: Value) -> String {
    let start = |index: u32, block: Value| {
        event(
            "content_block_start",
            json!({"type": "content_block_start", "index": index, "content_block": block}),
        )
    };
    let stop = |index: u32| {
        event(
            "content_block_stop",
            json!({"type": "content_block_stop", "index": index}),
        )
    };
    let mut s = event(
        "message_start",
        json!({"type": "message_start", "message": {"id": "m", "role": "assistant",
            "content": [], "usage": {"input_tokens": 10, "output_tokens": 1}}}),
    );
    s += &start(0, json!({"type": "compaction", "content": null}));
    s += &event(
        "content_block_delta",
        json!({"type": "content_block_delta", "index": 0,
            "delta": {"type": "compaction_delta", "content": "Summary: the parser is fixed."}}),
    );
    s += &stop(0);
    s += &start(1, json!({"type": "text", "text": ""}));
    s += &event(
        "content_block_delta",
        json!({"type": "content_block_delta", "index": 1,
            "delta": {"type": "text_delta", "text": "Continuing."}}),
    );
    s += &stop(1);
    s += &event(
        "message_delta",
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"},
            "usage": delta_usage}),
    );
    s + &event("message_stop", json!({"type": "message_stop"}))
}

fn stream(server: &Server, messages: Vec<Value>) -> Vec<StreamEvent> {
    let mut config = config();
    config.endpoint = server.endpoint.clone();
    let mut events = Vec::new();
    let request = request("claude-opus-5-5", messages);
    Anthropic::new(config).stream(&request, &Cancel::default(), &mut |e| events.push(e));
    events
}

#[test]
fn the_compaction_block_is_kept_as_received_and_sent_back_unchanged() {
    let body = compacting_response(json!({"output_tokens": 5}));
    for split in [1, 9, 0] {
        let server = Server::start(vec![Reply::stream(&body, split), Reply::stream(&body, 0)]);
        let hi = vec![json!({"role": "user", "content": "hi"})];
        let events = stream(&server, hi.clone());
        let Some(StreamEvent::Completed(done)) = events.last() else {
            panic!("{events:?}")
        };
        let block = json!({"type": "compaction", "content": "Summary: the parser is fixed."});
        assert_eq!(done.message["content"][0], block, "split {split}");
        assert_eq!(done.message["content"][1]["text"], "Continuing.");
        assert_eq!(done.stop, "end_turn");

        let mut next = hi;
        next.push(done.message.clone());
        next.push(json!({"role": "user", "content": "go on"}));
        stream(&server, next);
        let sent = &server.requests()[1];
        assert_eq!(sent.body["messages"][1]["content"][0], block, "verbatim");
        assert!(
            sent.body["context_management"].is_object(),
            "the edit goes with it"
        );
    }
}

#[test]
fn another_providers_compaction_is_never_sent_to_anthropic() {
    let foreign = json!({"type": OPENAI_COMPACTION,
        "item": {"type": "compaction", "id": "cmp_1", "encrypted_content": "enc"}});
    let messages = vec![
        json!({"role": "user", "content": "hi"}),
        json!({"role": "assistant", "content": [foreign, {"type": "text", "text": "ok"}]}),
    ];
    let sent = body(&request("claude-opus-5-5", messages), &config());
    assert_eq!(
        sent["messages"][1]["content"],
        json!([{"type": "text", "text": "ok"}])
    );
}

#[test]
fn the_compaction_run_is_accounted_apart_from_the_responses_own_usage() {
    let usage = json!({"input_tokens": 23000, "output_tokens": 1000, "iterations": [
        {"type": "compaction", "input_tokens": 180000, "output_tokens": 3500},
        {"type": "message", "input_tokens": 23000, "output_tokens": 1000}]});
    let server = Server::start(vec![Reply::stream(&compacting_response(usage), 3)]);
    let events = stream(&server, vec![json!({"role": "user", "content": "hi"})]);
    let Some(StreamEvent::Completed(done)) = events.last() else {
        panic!("{events:?}")
    };
    let u = done.usage;
    assert_eq!(
        (u.input, u.output),
        (Some(23000), Some(1000)),
        "top level, as reported"
    );
    assert_eq!(
        (u.compaction_input, u.compaction_output),
        (Some(180000), Some(3500))
    );
}

#[test]
fn iterations_without_a_compaction_leave_it_unreported_and_later_reports_replace_earlier_ones() {
    use super::assemble::Assembler;
    use super::sse::SseEvent;
    let ev = |name: &str, data: Value| SseEvent {
        name: Some(name.into()),
        data: data.to_string(),
    };
    let mut a = Assembler::default();
    let start = json!({"message": {"usage": {"input_tokens": 5, "output_tokens": 1,
        "iterations": [{"type": "message", "input_tokens": 5, "output_tokens": 1}]}}});
    a.take(&ev("message_start", start)).unwrap();
    let delta = json!({"delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 4,
        "iterations": [{"type": "compaction", "input_tokens": 70, "output_tokens": 9},
                       {"type": "compaction", "input_tokens": 30, "output_tokens": 1}]}});
    a.take(&ev("message_delta", delta)).unwrap();
    let out = a.take(&ev("message_stop", json!({}))).unwrap();
    let Some(StreamEvent::Completed(done)) = out.last() else {
        panic!("{out:?}")
    };
    assert_eq!(
        (done.usage.compaction_input, done.usage.compaction_output),
        (Some(100), Some(10))
    );

    let mut none = Assembler::default();
    let start = json!({"message": {"usage": {"input_tokens": 5,
        "iterations": [{"type": "message", "input_tokens": 5, "output_tokens": 1}]}}});
    none.take(&ev("message_start", start)).unwrap();
    none.take(&ev(
        "message_delta",
        json!({"delta": {"stop_reason": "end_turn"}}),
    ))
    .unwrap();
    let out = none.take(&ev("message_stop", json!({}))).unwrap();
    let Some(StreamEvent::Completed(done)) = out.last() else {
        panic!("{out:?}")
    };
    assert_eq!(
        done.usage.compaction_input, None,
        "nothing ran: unreported, not zero"
    );
}

#[test]
fn every_compaction_iteration_counts_once_however_often_it_is_reported() {
    use super::assemble::Assembler;
    use super::sse::SseEvent;
    let ev = |name: &str, data: Value| SseEvent {
        name: Some(name.into()),
        data: data.to_string(),
    };
    let list = json!([
        {"type": "compaction", "input_tokens": 100, "output_tokens": 10},
        {"type": "message", "input_tokens": 7, "output_tokens": 3},
        {"type": "compaction", "input_tokens": 50, "output_tokens": 5},
        {"type": "compaction", "input_tokens": 25, "output_tokens": 2}]);
    let mut a = Assembler::default();
    let start = json!({"message": {"usage": {"input_tokens": 7, "iterations": list}}});
    a.take(&ev("message_start", start)).unwrap();
    // The same cumulative list again, then a later report that lists fewer entries.
    for iterations in [list.clone(), list.clone(), json!([list[0]])] {
        let delta = json!({"delta": {"stop_reason": "end_turn"}, "usage": {
            "output_tokens": 3, "iterations": iterations}});
        a.take(&ev("message_delta", delta)).unwrap();
    }
    let out = a.take(&ev("message_stop", json!({}))).unwrap();
    let Some(StreamEvent::Completed(done)) = out.last() else {
        panic!("{out:?}")
    };
    let u = done.usage;
    assert_eq!(
        (u.compaction_input, u.compaction_output),
        (Some(175), Some(17))
    );
    assert_eq!(
        (u.input, u.output),
        (Some(7), Some(3)),
        "the message's own usage is apart"
    );
}
