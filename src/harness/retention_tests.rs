//! Evidence-aware retention through the real projection: what the omission note keeps of the
//! turns that were left out, that it is bounded, derived from the recorded turns alone, and
//! that it never touches what is replayed from the turns that stay.

use serde_json::{Value, json};

use super::context::{self, Projector, estimate};
use crate::work::turn::{CallState, Request, ToolCall, Turn};
use crate::work::turn_event::{Authority, Outcome, Usage};

pub(super) fn call(name: &str, input: Value, state: CallState, result: &str) -> ToolCall {
    ToolCall {
        call: 1,
        request: 1,
        provider_id: "t".into(),
        name: name.into(),
        input,
        state,
        command: None,
        preview: None,
        result: Some(result.into()),
        proposed_ms: 0,
        ended_ms: None,
        surface: None,
    }
}

pub(super) fn done(ok: bool) -> CallState {
    CallState::Done {
        authority: Authority::User,
        ok,
    }
}

/// A finished turn with signed thinking, padding to make it count against a budget, and calls.
pub(super) fn turn(i: usize, text: &str, calls: Vec<ToolCall>, outcome: Outcome) -> Turn {
    let mut t = Turn::new(text.into(), "anthropic".into(), "m".into());
    let content = json!([
        {"type": "thinking", "thinking": format!("secret plan {i}"), "signature": format!("sig-{i}")},
        {"type": "text", "text": format!("answer {i} {}", "y".repeat(700))},
    ]);
    t.requests.push(Request {
        request: 1,
        started_ms: 0,
        ended_ms: Some(1),
        estimate: 0,
        items: Vec::new(),
        stop: Some("end_turn".into()),
        usage: Usage::default(),
        message: Some(json!({"role": "assistant", "content": content})),
        failure: None,
    });
    t.calls = calls;
    t.outcome = Some((outcome, String::new()));
    t
}

pub(super) fn plain(i: usize) -> Turn {
    turn(i, &format!("task {i}"), Vec::new(), Outcome::Completed)
}

/// The earlier turns of a session: the interesting ones first, then enough plain ones that the
/// window has to leave the first turns out.
pub(super) fn session(first: Vec<Turn>, plain_turns: usize) -> Vec<Turn> {
    let n = first.len();
    first
        .into_iter()
        .chain((n..n + plain_turns).map(plain))
        .collect()
}

const BUDGET: u64 = 4_200;

fn ask(turns: &[Turn], budget: u64) -> (Vec<Value>, u64) {
    let earlier: Vec<&Turn> = turns.iter().collect();
    let now = Turn::new("now".into(), "anthropic".into(), "m".into());
    context::messages(&earlier, &now, 0, budget).expect("fits")
}

/// The retained facts: the second block of the opening message, after the omission note.
fn note(messages: &[Value]) -> String {
    let blocks = messages[0]["content"].as_array().expect("blocks");
    assert!(blocks[0]["text"].as_str().unwrap().starts_with("[Foyer: "));
    let kept = blocks[1]["text"].as_str().unwrap_or_default();
    if kept.starts_with("Kept from the omitted turns") {
        kept.to_string()
    } else {
        String::new()
    }
}

pub(super) fn eventful() -> Vec<Turn> {
    vec![
        turn(
            0,
            "Fix the parser. You must never touch vendor/. Thanks",
            vec![
                call(
                    "run_command",
                    json!({"command": "rm -rf build"}),
                    CallState::Declined,
                    "",
                ),
                call("edit_file", json!({"path": "src/a.rs"}), done(true), "ok"),
                call(
                    "run_command",
                    json!({"command": "cargo test"}),
                    done(false),
                    "running 3 tests\ntest parse::nested ... FAILED\n1 failed",
                ),
                call(
                    "edit_file",
                    json!({"path": "src/b.rs"}),
                    CallState::Unknown("the app quit".into()),
                    "",
                ),
            ],
            Outcome::Completed,
        ),
        turn(
            1,
            "Now go on",
            vec![
                call(
                    "run_command",
                    json!({"command": "sh check.sh"}),
                    done(true),
                    "checking\nall 12 checks passed",
                ),
                call(
                    "read_file",
                    json!({"path": "src/a.rs"}),
                    done(true),
                    "fn main() {}",
                ),
            ],
            Outcome::Completed,
        ),
    ]
}

#[test]
fn the_note_keeps_what_the_omitted_turns_established() {
    let turns = session(eventful(), 12);
    let (messages, _) = ask(&turns, BUDGET);
    let kept = note(&messages);
    assert!(kept.contains("never touch vendor/"), "constraint: {kept}");
    assert!(!kept.contains("Thanks"), "only the constraint sentence");
    assert!(
        kept.contains("rm -rf build") && kept.contains("declined"),
        "{kept}"
    );
    assert!(
        kept.contains("cargo test") && kept.contains("1 failed"),
        "failure: {kept}"
    );
    assert!(kept.contains("src/a.rs: applied"), "mutation: {kept}");
    assert!(
        kept.contains("src/b.rs") && kept.contains("partly run"),
        "unknown: {kept}"
    );
    assert!(kept.contains("all 12 checks passed"), "evidence: {kept}");
    assert!(!kept.contains("fn main"), "plain reads are not retained");
    assert!(!kept.contains("secret plan"), "reasoning is never quoted");
}

#[test]
fn a_failure_or_rejection_that_was_later_fixed_is_no_longer_retained() {
    let fix = vec![
        turn(
            0,
            "Run it",
            vec![
                call(
                    "run_command",
                    json!({"command": "make"}),
                    done(false),
                    "boom",
                ),
                call(
                    "run_command",
                    json!({"command": "rm x"}),
                    CallState::Declined,
                    "",
                ),
            ],
            Outcome::Failed,
        ),
        turn(
            1,
            "Again",
            vec![
                call(
                    "run_command",
                    json!({"command": "make"}),
                    done(true),
                    "built",
                ),
                call("run_command", json!({"command": "rm x"}), done(true), ""),
            ],
            Outcome::Completed,
        ),
    ];
    let (messages, _) = ask(&session(fix, 12), BUDGET);
    let kept = note(&messages);
    assert!(
        !kept.contains("boom") && !kept.contains("declined"),
        "{kept}"
    );
    assert!(!kept.contains("a turn ended as failed"), "{kept}");
    assert!(kept.contains("make: succeeded (built)"), "{kept}");
}

#[test]
fn a_session_with_nothing_to_retain_projects_as_before() {
    let turns: Vec<Turn> = (0..14).map(plain).collect();
    let (messages, _) = ask(&turns, BUDGET);
    assert_eq!(
        note(&messages),
        "",
        "only the omission note, nothing retained"
    );
}

#[test]
fn nothing_is_retained_while_nothing_is_left_out() {
    let (messages, _) = ask(&session(eventful(), 1), u64::MAX);
    let all = serde_json::to_string(&messages).unwrap();
    assert!(!all.contains("Kept from the omitted turns"));
    assert!(all.contains("Fix the parser"), "the turns are sent whole");
}

#[test]
fn the_digest_is_bounded_and_the_request_still_fits_the_budget() {
    let noisy: Vec<Turn> = (0..40)
        .map(|i| {
            let calls = (0..6)
                .map(|c| {
                    let input = json!({"command": format!("run-{i}-{c} {}", "z".repeat(150))});
                    call("run_command", input, done(false), &"e".repeat(600))
                })
                .collect();
            let text = format!(
                "Always do thing {i}. Never skip step {i}. Only {i} {}",
                "w".repeat(300)
            );
            turn(i, &text, calls, Outcome::Failed)
        })
        .collect();
    let turns = session(noisy, 10);
    let (messages, size) = ask(&turns, 12_000);
    let kept = note(&messages);
    assert!(
        kept.len() <= super::retention::CAP_BYTES,
        "{} bytes",
        kept.len()
    );
    assert!(kept.contains("Unresolved failures"), "{kept}");
    assert!(
        size <= 12_000,
        "the estimate {size} stays within the budget"
    );
    let sent = serde_json::to_string(&messages).unwrap().len();
    assert_eq!(size, estimate(sent), "and is what was measured");
}

#[test]
fn kept_turns_replay_exactly_as_without_retention() {
    let turns = session(eventful(), 12);
    let (messages, _) = ask(&turns, BUDGET);
    let recorded: Vec<&Value> = turns
        .iter()
        .flat_map(|t| t.requests.iter())
        .filter_map(|r| r.message.as_ref())
        .flat_map(|m| m["content"].as_array().unwrap())
        .collect();
    let mut replayed = 0;
    for message in messages.iter().filter(|m| m["role"] == "assistant") {
        for block in message["content"].as_array().unwrap() {
            assert!(recorded.contains(&block), "edited block: {block}");
            replayed += 1;
        }
    }
    assert!(replayed > 0, "some assistant messages are sent");
    assert!(
        !note(&messages).contains("sig-"),
        "no signature in the note"
    );
}

#[test]
fn a_restored_session_and_every_request_of_a_turn_retain_the_same_facts() {
    let turns = session(eventful(), 12);
    let earlier: Vec<&Turn> = turns.iter().collect();
    let live = ask(&turns, BUDGET);
    // A restore rebuilds the turns from the log: here, from clones, in a new projector.
    let restored: Vec<Turn> = turns.to_vec();
    assert_eq!(live, ask(&restored, BUDGET));
    let mut projector = Projector::new(&earlier);
    let mut now = Turn::new("now".into(), "anthropic".into(), "m".into());
    let first = projector.messages(&now, 0, BUDGET).unwrap().0;
    now.requests.push(
        turn(99, "more", Vec::new(), Outcome::Completed)
            .requests
            .remove(0),
    );
    let second = projector.messages(&now, 0, BUDGET).unwrap().0;
    assert_eq!(
        first[0], second[0],
        "the note, digest included, does not change"
    );
    assert_eq!(
        projector.renders, 1,
        "and the earlier turns are rendered once"
    );
}
