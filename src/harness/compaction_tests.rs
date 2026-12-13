//! Native compaction through the projection: a provider's own compaction, recorded exactly as
//! received, covers what precedes it for the model that wrote it; Foyer's journal digest
//! follows it; and everything else (another model, an empty compaction, a session that still
//! does not fit) falls back to the window.

use serde_json::{Value, json};

use super::context::{self, Projector};
use super::openai::responses::wire;
use super::provider::{OPENAI_COMPACTION, OPENAI_REASONING};
use super::replay::native_compaction;
use super::retention_tests::{call, done, eventful, session};
use crate::work::turn::{Request, Turn};
use crate::work::turn_event::Usage;

const MODEL: &str = "claude-opus-5-5";
const DIGEST: &str = "Kept from the turns the provider compacted";

fn native(mut turn: Turn) -> Turn {
    turn.model = MODEL.into();
    turn
}

/// `n` earlier turns by the same model; turn `at` carries a compaction in its first response.
fn history(n: usize, at: Option<(usize, Option<&str>)>) -> Vec<Turn> {
    let mut turns: Vec<Turn> = session(eventful(), n - 2).into_iter().map(native).collect();
    if let Some((k, summary)) = at {
        let message = turns[k].requests[0].message.as_mut().unwrap();
        let block = json!({"type": "compaction", "content": summary});
        message["content"].as_array_mut().unwrap().insert(0, block);
    }
    turns
}

fn ask(turns: &[Turn], current: &Turn, budget: u64) -> (Vec<Value>, u64) {
    let earlier: Vec<&Turn> = turns.iter().collect();
    context::messages(&earlier, current, 0, budget).expect("fits")
}

fn now(model: &str) -> Turn {
    Turn::new("now".into(), "anthropic".into(), model.into())
}

fn text(message: &Value, block: usize) -> &str {
    message["content"][block]["text"]
        .as_str()
        .unwrap_or_default()
}

fn blocks(messages: &[Value]) -> Vec<&Value> {
    messages
        .iter()
        .flat_map(|m| m["content"].as_array().into_iter().flatten())
        .collect()
}

fn digest(messages: &[Value]) -> Option<String> {
    blocks(messages)
        .into_iter()
        .filter_map(|b| b["text"].as_str())
        .find(|t| t.starts_with(DIGEST))
        .map(str::to_string)
}

fn has_compaction(messages: &[Value]) -> bool {
    blocks(messages)
        .into_iter()
        .any(|b| b["type"] == "compaction")
}

fn everything(messages: &[Value]) -> String {
    serde_json::to_string(messages).unwrap()
}

#[test]
fn a_compaction_covers_what_precedes_it_and_the_journal_digest_follows_it() {
    let turns = history(12, Some((6, Some("SUMMARY-6"))));
    let (messages, _) = ask(&turns, &now(MODEL), 100_000);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(
        text(&messages[0], 0),
        "task 6",
        "the turn's own words are kept"
    );
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(
        messages[1]["content"][0],
        json!({"type": "compaction", "content": "SUMMARY-6"}),
        "exactly as the provider wrote it"
    );
    let all = everything(&messages);
    assert!(
        !all.contains("task 2") && !all.contains("task 5"),
        "covered turns are not sent"
    );
    assert!(all.contains("task 7") && all.contains("task 11"));
    assert!(
        !all.contains("[Foyer: "),
        "no omission note: nothing was left out"
    );

    let kept = digest(&messages).expect("a digest");
    assert_eq!(
        text(&messages[2], 0),
        kept,
        "right after the compaction's message"
    );
    for expected in [
        "rm -rf build",
        "1 failed",
        "src/a.rs: applied",
        "src/b.rs",
        "partly run",
        "all 12 checks passed",
        "never touch vendor/",
    ] {
        assert!(kept.contains(expected), "{expected}: {kept}");
    }
    assert!(kept.contains("[turn 1, call 1]"), "provenance: {kept}");
    assert!(kept.contains("the journal is right"), "{kept}");
    assert!(
        kept.contains("picked by keyword"),
        "keywords are only a hint: {kept}"
    );
    assert!(kept.len() <= super::retention::CAP_BYTES);
}

#[test]
fn what_is_sent_after_a_compaction_is_replayed_untouched() {
    let turns = history(12, Some((6, Some("SUMMARY-6"))));
    let (messages, _) = ask(&turns, &now(MODEL), 100_000);
    assert_eq!(
        messages[1]["content"],
        turns[6].requests[0].message.as_ref().unwrap()["content"],
        "compaction block and signed thinking, byte for byte"
    );
    let recorded: Vec<&Value> = turns
        .iter()
        .flat_map(|t| t.requests.iter())
        .filter_map(|r| r.message.as_ref())
        .flat_map(|m| m["content"].as_array().unwrap())
        .collect();
    for message in messages.iter().filter(|m| m["role"] == "assistant") {
        for block in message["content"].as_array().unwrap() {
            assert!(recorded.contains(&block), "edited block: {block}");
        }
    }
    let kept = digest(&messages).unwrap();
    assert!(!kept.contains("secret plan"), "reasoning is never quoted");
}

#[test]
fn a_compaction_is_sent_only_to_the_model_that_wrote_it() {
    let turns = history(12, Some((6, Some("SUMMARY-6"))));
    let (messages, _) = ask(&turns, &now("claude-sonnet-5-5"), 100_000);
    assert!(!has_compaction(&messages), "another model cannot read it");
    assert!(
        everything(&messages).contains("task 2"),
        "so nothing is treated as covered"
    );
    assert!(digest(&messages).is_none());
    // A model without native compaction behaves the same, and the window still applies.
    let (messages, _) = ask(&turns, &now("some-model"), 3_300);
    assert!(!has_compaction(&messages));
    assert!(
        text(&messages[0], 0).starts_with("[Foyer: "),
        "the window is the fallback"
    );
}

#[test]
fn a_compaction_without_a_summary_covers_nothing() {
    let turns = history(12, Some((6, None)));
    let (messages, _) = ask(&turns, &now(MODEL), 100_000);
    assert!(
        !has_compaction(&messages),
        "the empty block is not replayed"
    );
    assert!(
        everything(&messages).contains("Fix the parser"),
        "every turn is still sent"
    );
    assert!(digest(&messages).is_none());
}

#[test]
fn a_compaction_avoids_the_window_omission_it_would_have_needed() {
    let budget = 3_300;
    let now = now(MODEL);
    let (plain, _) = ask(&history(12, None), &now, budget);
    assert!(
        text(&plain[0], 0).starts_with("[Foyer: "),
        "without it the window omits turns"
    );
    let (messages, size) = ask(&history(12, Some((6, Some("S")))), &now, budget);
    assert!(!text(&messages[0], 0).starts_with("[Foyer: "));
    assert!(size <= budget, "{size} within {budget}");
}

#[test]
fn a_session_that_still_does_not_fit_falls_back_to_the_window() {
    let turns = history(20, Some((2, Some("SUMMARY-2"))));
    let (messages, _) = ask(&turns, &now(MODEL), 3_000);
    let first = text(&messages[0], 0);
    assert!(first.starts_with("[Foyer: "), "{first}");
    assert!(
        !has_compaction(&messages),
        "the compaction is among the omitted turns"
    );
    assert!(
        digest(&messages).is_none(),
        "the window digest has its own heading"
    );
}

fn response(n: u32, content: Value) -> Request {
    Request {
        request: n,
        started_ms: 0,
        ended_ms: Some(1),
        estimate: 0,
        items: Vec::new(),
        stop: Some("end_turn".into()),
        usage: Usage::default(),
        message: Some(json!({"role": "assistant", "content": content})),
        failure: None,
    }
}

#[test]
fn a_compaction_inside_the_current_turn_covers_the_turns_before_and_its_own_first_requests() {
    let earlier = history(4, None);
    let mut current = native(now(MODEL));
    let tool = json!({"type": "tool_use", "id": "c1", "name": "run_command",
        "input": {"command": "make"}});
    current.requests.push(response(
        1,
        json!([{"type": "text", "text": "Running."}, tool]),
    ));
    let input = json!({"command": "make"});
    let mut failed = call("run_command", input, done(false), "boom: link error");
    failed.provider_id = "c1".into();
    current.calls.push(failed);
    let block = json!({"type": "compaction", "content": "SUMMARY-now"});
    let tail = json!([block, {"type": "text", "text": "Carrying on."}]);
    current.requests.push(response(2, tail));

    let (messages, _) = ask(&earlier, &current, 100_000);
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert_eq!(text(&messages[0], 0), "now");
    assert_eq!(messages[1]["content"][0], block);
    let all = everything(&messages);
    assert!(
        !all.contains("task 3") && !all.contains("Running."),
        "covered"
    );
    let kept = digest(&messages).expect("a digest");
    assert!(
        kept.contains("link error") && kept.contains("[turn 5, call 1]"),
        "{kept}"
    );
    assert!(
        kept.contains("rm -rf build") && kept.contains("[turn 1, call 1]"),
        "{kept}"
    );
}

#[test]
fn every_request_of_a_turn_projects_alike_live_incrementally_and_restored() {
    let turns = history(12, Some((6, Some("SUMMARY-6"))));
    let earlier: Vec<&Turn> = turns.iter().collect();
    let mut projector = Projector::new(&earlier);
    let mut current = native(now(MODEL));
    let mut previous: Option<Vec<Value>> = None;
    for n in 1..=4 {
        let (messages, size) = projector.messages(&current, 0, 100_000).unwrap();
        let once = context::messages(&earlier, &current, 0, 100_000).unwrap();
        assert_eq!((&messages, size), (&once.0, once.1), "request {n}");
        let restored: Vec<Turn> = turns.to_vec();
        let again: Vec<&Turn> = restored.iter().collect();
        assert_eq!(
            context::messages(&again, &current, 0, 100_000).unwrap(),
            once
        );
        if let Some(p) = &previous {
            let shared = p.len() - 1;
            assert_eq!(
                messages[..shared],
                p[..shared],
                "request {n} keeps the prefix"
            );
        }
        previous = Some(messages);
        let more = json!([{"type": "text", "text": "more"}]);
        current.requests.push(response(n, more));
    }
    assert_eq!(projector.renders, 1, "the covered turns are rendered once");
}

#[test]
fn only_documented_models_take_part_in_native_compaction() {
    let yes = [
        ("anthropic", "claude-opus-5-5"),
        ("anthropic", "claude-sonnet-5-5"),
        ("anthropic", "claude-haiku-5-5"),
        ("anthropic", "claude-fable-5-2"),
        ("anthropic", "claude-mythos-preview"),
        ("anthropic", "claude-opus-4-8"),
        ("anthropic", "claude-sonnet-4-6"),
        ("openai", "gpt-6.2-astra"),
        ("openai", "gpt-6-astra"),
        ("openai", "gpt-7"),
    ];
    let no = [
        ("anthropic", "claude-opus-4-5"),
        ("anthropic", "claude-sonnet-4-5"),
        ("anthropic", "claude-haiku-4-5-20251001"),
        ("anthropic", "claude-3-7-sonnet"),
        ("openai", "gpt-5.5"),
        ("openai", "gpt-4o"),
        ("openai", "o3"),
        ("openrouter", "claude-opus-5-5"),
        ("anthropic", "gpt-6.2-astra"),
        ("openai", "claude-opus-5-5"),
        ("", ""),
    ];
    for (provider, model) in yes {
        assert!(native_compaction(provider, model), "{provider} {model}");
    }
    for (provider, model) in no {
        assert!(!native_compaction(provider, model), "{provider} {model}");
    }
}

#[test]
fn a_model_that_cannot_compact_never_cuts_even_with_a_compaction_in_the_log() {
    // The session switched from a model that compacted to one that cannot: its own turns
    // carry the block, but it is not asked to compact and nothing is treated as covered.
    let mut turns = history(12, Some((6, Some("SUMMARY-6"))));
    for turn in &mut turns {
        turn.model = "claude-3-7-sonnet".into();
    }
    let (messages, _) = ask(&turns, &now("claude-3-7-sonnet"), 100_000);
    assert!(
        everything(&messages).contains("Fix the parser"),
        "the whole history is sent"
    );
    assert!(digest(&messages).is_none());
}

#[test]
fn openai_items_keep_their_native_order_and_the_digest_comes_last() {
    let mut turns = session(eventful(), 6);
    for turn in &mut turns {
        turn.provider = "openai".into();
        turn.model = "gpt-6.2-astra".into();
    }
    let item = json!({"type": "compaction", "id": "cmp_1", "encrypted_content": "opaque"});
    let reasoning = json!({"type": "reasoning", "id": "rs_1", "summary": [],
        "encrypted_content": "enc"});
    let tool = json!({"type": "tool_use", "id": "t1", "name": "read_file",
        "input": {"path": "a"}});
    turns[3].requests[0].message = Some(json!({"role": "assistant", "content": [
        {"type": OPENAI_COMPACTION, "item": item},
        {"type": OPENAI_REASONING, "item": reasoning},
        {"type": "text", "text": "Reading."},
        tool,
    ]}));
    let mut read = call("read_file", json!({"path": "a"}), done(true), "file body");
    read.provider_id = "t1".into();
    turns[3].calls.push(read);
    let current = Turn::new("now".into(), "openai".into(), "gpt-6.2-astra".into());
    let (messages, _) = ask(&turns, &current, 100_000);

    let input = wire::input(&messages);
    assert_eq!(input[0], json!({"role": "user", "content": "task 3"}));
    assert_eq!(input[1], item, "the compaction item first, as received");
    assert_eq!(
        input[2], reasoning,
        "then the response's items in the order produced"
    );
    assert_eq!(input[3]["content"], "Reading.");
    assert_eq!(input[4]["type"], "function_call");
    assert_eq!(input[5]["type"], "function_call_output");
    assert_eq!(input[5]["output"], "file body");
    let last = input[6]["content"].as_str().unwrap();
    assert!(
        last.starts_with(DIGEST),
        "the digest follows the results: {last}"
    );
    assert!(last.contains("task 4"), "and the next turn comes after it");
}

#[test]
fn anthropic_results_stay_first_in_their_message_and_the_digest_follows_them() {
    let mut turns = history(12, Some((6, Some("SUMMARY-6"))));
    let tool = json!({"type": "tool_use", "id": "t1", "name": "read_file", "input": {}});
    let content = turns[6].requests[0].message.as_mut().unwrap()["content"]
        .as_array_mut()
        .unwrap();
    content.push(tool);
    let mut read = call("read_file", json!({}), done(true), "file body");
    read.provider_id = "t1".into();
    turns[6].calls.push(read);
    let (messages, _) = ask(&turns, &now(MODEL), 100_000);
    assert_eq!(messages[1]["role"], "assistant");
    let user = &messages[2]["content"];
    assert_eq!(user[0]["type"], "tool_result", "results first");
    assert_eq!(user[0]["tool_use_id"], "t1");
    assert!(
        user[1]["text"].as_str().unwrap().starts_with(DIGEST),
        "then the digest"
    );
}
