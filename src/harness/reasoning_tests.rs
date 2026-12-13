//! Provider-native reasoning continuity: Anthropic's signed thinking and OpenAI's encrypted
//! reasoning items survive tool cycles and a restore from the log, are replayed only to the
//! provider and model that produced them, and only the blocks that cannot be replayed are
//! left out (the visible history, the calls and their results never change). Anthropic
//! thinking is checked by the conversation stand-in in `prefix_check`, which refuses a block
//! bound to another model or conversation; OpenAI items are checked through the real
//! Responses translation.

use serde_json::Value;

use super::journal::MemoryJournal;
use super::openai::responses::wire;
use super::provider::OPENAI_REASONING;
use super::reasoning_lab::{Fake, Lab, Who, project_for};
use crate::work::turn::Turn;

pub(super) const THINKING: [&str; 2] = ["thinking", "redacted_thinking"];
pub(super) const REASONING: [&str; 1] = [OPENAI_REASONING];
pub(super) const ALL: [&str; 3] = ["thinking", "redacted_thinking", OPENAI_REASONING];

/// The blocks of these kinds in `messages`, in order.
pub(super) fn blocks(messages: &[Value], kinds: &[&str]) -> Vec<Value> {
    let content = messages.iter().filter_map(|m| m["content"].as_array());
    let kind = |b: &&Value| b["type"].as_str().is_some_and(|t| kinds.contains(&t));
    content.flatten().filter(kind).cloned().collect()
}

/// The same blocks as the log recorded them, for every request of `turn`.
pub(super) fn recorded(turn: &Turn, kinds: &[&str]) -> Vec<Value> {
    let messages: Vec<Value> = turn
        .requests
        .iter()
        .filter_map(|r| r.message.clone())
        .collect();
    blocks(&messages, kinds)
}

/// `messages` without any preserved reasoning: what the user can read.
pub(super) fn visible(messages: &[Value]) -> Vec<Value> {
    let state = |b: &Value| {
        matches!(
            b["type"].as_str(),
            Some("thinking" | "redacted_thinking" | OPENAI_REASONING)
        )
    };
    let mut out = messages.to_vec();
    for message in &mut out {
        if let Some(content) = message["content"].as_array_mut() {
            content.retain(|b| !state(b));
        }
    }
    out
}

#[test]
fn signed_thinking_is_replayed_unchanged_across_tool_cycles_and_a_restore() {
    let mut lab = Lab::new("reasoning-signed");
    let claude = Who::Claude("claude-a");
    let first = lab.turn(claude, 2);
    let sent = first.requests();
    assert_eq!(sent.len(), 3);
    let signed = recorded(&lab.turns()[0], &THINKING);
    assert_eq!(signed.len(), 3, "every response carried a signed block");
    for (k, request) in sent.iter().enumerate() {
        assert_eq!(
            blocks(&request.messages, &THINKING),
            signed[..k].to_vec(),
            "request {}",
            k + 1
        );
    }
    assert_eq!(first.verdicts(), vec![Ok(0), Ok(1), Ok(2)]);

    // The log is restored; the next turn replays every block, byte for byte.
    lab.journal = Some(MemoryJournal::new(lab.restored()));
    let second = lab.turn(claude, 1);
    assert_eq!(second.verdicts(), vec![Ok(3), Ok(4)]);
    let sent = second.requests();
    assert_eq!(blocks(&sent[0].messages, &THINKING), signed);
    assert_eq!(blocks(&sent[1].messages, &THINKING)[..3].to_vec(), signed);
    lab.repo.remove();
}

#[test]
fn a_model_change_leaves_out_only_the_thinking_it_cannot_read() {
    let mut lab = Lab::new("reasoning-model");
    let (a, b) = (Who::Claude("claude-a"), Who::Claude("claude-b"));
    let t0 = lab.turn(a, 1);
    let t1 = lab.turn(b, 1);
    let t2 = lab.turn(a, 0);
    // The stand-in refuses a block bound to another model, so these verdicts mean the
    // blocks of the other model were not sent, and the model's own were.
    assert_eq!(t0.verdicts(), vec![Ok(0), Ok(1)]);
    assert_eq!(
        t1.verdicts(),
        vec![Ok(0), Ok(1)],
        "claude-a's blocks are not sent to claude-b"
    );
    assert_eq!(
        t2.verdicts(),
        vec![Ok(2)],
        "claude-b's are not sent back to claude-a"
    );
    let turns = lab.turns();
    assert_eq!(
        blocks(&t2.requests()[0].messages, &THINKING),
        recorded(&turns[0], &THINKING)
    );
    // Nothing visible changed: the history only grew.
    let (r4, r5) = (&t1.requests()[1], &t2.requests()[0]);
    assert!(visible(&r5.messages).starts_with(&visible(&r4.messages)));
    lab.repo.remove();
}

#[test]
fn encrypted_reasoning_is_replayed_to_its_own_model_through_tool_cycles_and_a_restore() {
    let mut lab = Lab::new("reasoning-openai");
    let gpt = Who::OpenAi("gpt-a");
    let first = lab.turn(gpt, 2);
    let sent = first.requests();
    let items = recorded(&lab.turns()[0], &REASONING);
    assert_eq!(items.len(), 3);
    for (k, request) in sent.iter().enumerate() {
        assert_eq!(
            blocks(&request.messages, &REASONING),
            items[..k].to_vec(),
            "request {}",
            k + 1
        );
    }
    lab.journal = Some(MemoryJournal::new(lab.restored()));
    let second = lab.turn(gpt, 0);
    let messages = second.requests()[0].messages.clone();
    assert_eq!(
        blocks(&messages, &REASONING),
        items,
        "restored items are the logged ones"
    );

    // The Responses translation sends each item exactly as received, ahead of what it belongs to.
    let input = wire::input(&messages);
    let sent: Vec<Value> = input
        .iter()
        .filter(|i| i["type"] == "reasoning")
        .cloned()
        .collect();
    assert_eq!(
        sent,
        items.iter().map(|b| b["item"].clone()).collect::<Vec<_>>()
    );
    for (k, item) in input
        .iter()
        .enumerate()
        .filter(|(_, i)| i["type"] == "reasoning")
    {
        let next = input[k + 1]["type"].as_str();
        assert!(
            matches!(next, Some("message" | "function_call")),
            "{item} is followed by {next:?}"
        );
    }
    lab.repo.remove();
}

#[test]
fn changing_provider_or_model_invalidates_only_what_the_new_one_cannot_read() {
    let mut lab = Lab::new("reasoning-switch");
    let (gpt_a, gpt_b, claude) = (
        Who::OpenAi("gpt-a"),
        Who::OpenAi("gpt-b"),
        Who::Claude("claude-a"),
    );
    let t0 = lab.turn(gpt_a, 1);
    let t1 = lab.turn(gpt_b, 1);
    let t2 = lab.turn(claude, 1);
    let t3 = lab.turn(gpt_a, 0);
    let count = |f: &Fake, kinds: &[&str]| -> Vec<usize> {
        f.requests()
            .iter()
            .map(|r| blocks(&r.messages, kinds).len())
            .collect()
    };
    assert_eq!(count(&t0, &REASONING), vec![0, 1]);
    assert_eq!(
        count(&t1, &REASONING),
        vec![0, 1],
        "gpt-a's items are not sent to gpt-b"
    );
    assert_eq!(
        count(&t2, &ALL),
        vec![0, 1],
        "no OpenAI item reaches Anthropic"
    );
    assert_eq!(t2.verdicts(), vec![Ok(0), Ok(1)]);
    let turns = lab.turns();
    let last = &t3.requests()[0].messages;
    assert_eq!(
        blocks(last, &ALL),
        recorded(&turns[0], &ALL),
        "back on gpt-a: only its own turn"
    );
    assert_eq!(blocks(last, &THINKING), Vec::<Value>::new());

    // A restored session projects exactly like the live one, for every next provider and model.
    let restored: Vec<Turn> = {
        let s = lab.restored();
        s.steps()
            .iter()
            .filter_map(|st| st.turn().cloned())
            .collect()
    };
    for who in [gpt_a, gpt_b, claude, Who::OpenAi("gpt-c")] {
        assert_eq!(
            project_for(&turns, who),
            project_for(&restored, who),
            "{}",
            who.model()
        );
    }
    lab.repo.remove();
}
