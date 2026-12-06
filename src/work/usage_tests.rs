//! Usage in the journal and in a turn's totals: old logs, missing and malformed fields.

use serde_json::{Value, json};

use super::codec::{Decoded, decode, encode};
use super::event::Event;
use super::turn::{Request, Turn};
use super::turn_event::{TurnEvent as T, Usage};

fn completed(usage: Usage) -> Event {
    Event::Turn(T::ModelCompleted {
        step: 1,
        request: 1,
        stop: "end_turn".into(),
        usage,
        message: json!({"role": "assistant", "content": []}),
    })
}

/// The line as an older Foyer wrote it: `usage` holds exactly `usage_fields`.
fn line_with(usage_fields: Value) -> String {
    let mut line = encode(&completed(Usage::default()), 5);
    line["usage"] = usage_fields;
    line.to_string()
}

fn decoded(line: &str) -> Usage {
    match decode(line) {
        Decoded::Event {
            event: Event::Turn(T::ModelCompleted { usage, .. }),
            ..
        } => usage,
        other => panic!("{line}: {other:?}"),
    }
}

#[test]
fn a_log_written_before_reasoning_existed_decodes_with_it_unreported() {
    let old = line_with(json!({"input": 10, "output": 5, "cache_read": null, "cache_write": 2}));
    assert_eq!(
        decoded(&old),
        Usage {
            input: Some(10),
            output: Some(5),
            cache_read: None,
            cache_write: Some(2),
            reasoning: None,
            ..Default::default()
        }
    );
    let bare = line_with(json!({}));
    assert_eq!(decoded(&bare), Usage::default());
}

#[test]
fn a_usage_without_reasoning_is_written_in_the_old_shape() {
    let line = encode(&completed(Usage::default()), 5);
    let mut keys: Vec<&str> = line["usage"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["cache_read", "cache_write", "input", "output"]);
    let with = encode(
        &completed(Usage {
            reasoning: Some(3),
            ..Default::default()
        }),
        5,
    );
    assert_eq!(with["usage"]["reasoning"], 3);
}

#[test]
fn malformed_and_future_fields_are_unreported_not_zero_and_do_not_fail_the_line() {
    let odd = line_with(json!({"input": "10", "output": -4, "cache_read": 1.5,
        "cache_write": [], "reasoning": "many", "future_field": 9}));
    assert_eq!(decoded(&odd), Usage::default());
    let not_an_object = line_with(json!("none"));
    assert_eq!(decoded(&not_an_object), Usage::default());
}

fn request(n: u32, usage: Usage) -> Request {
    Request {
        request: n,
        started_ms: 0,
        ended_ms: Some(1),
        estimate: 0,
        items: Vec::new(),
        stop: None,
        usage,
        message: None,
        failure: None,
    }
}

#[test]
fn a_turns_totals_skip_unreported_values_and_stay_unreported_when_none_exist() {
    let mut turn = Turn::new(String::new(), "openai".into(), "m".into());
    assert_eq!(turn.usage(), Usage::default());
    turn.requests.push(request(
        1,
        Usage {
            input: Some(10),
            reasoning: Some(4),
            ..Default::default()
        },
    ));
    turn.requests.push(request(
        2,
        Usage {
            input: Some(5),
            output: Some(7),
            ..Default::default()
        },
    ));
    turn.requests.push(request(3, Usage::default()));
    assert_eq!(
        turn.usage(),
        Usage {
            input: Some(15),
            output: Some(7),
            cache_read: None,
            cache_write: None,
            reasoning: Some(4),
            ..Default::default()
        }
    );
}

#[test]
fn compaction_usage_is_written_only_when_reported_and_summed_over_a_turn() {
    let line = encode(&completed(Usage::default()), 5);
    assert!(
        line["usage"].get("compaction_input").is_none(),
        "old shape when absent"
    );
    let ran = Usage {
        compaction_input: Some(180_000),
        compaction_output: Some(3_500),
        ..Default::default()
    };
    let line = encode(&completed(ran), 5);
    assert_eq!(line["usage"]["compaction_input"], 180_000);
    assert_eq!(decoded(&line.to_string()), ran, "and it comes back");
    let odd = line_with(json!({"compaction_input": "many", "compaction_output": -1}));
    assert_eq!(
        decoded(&odd),
        Usage::default(),
        "malformed is unreported, not zero"
    );

    let mut turn = Turn::new(String::new(), "anthropic".into(), "m".into());
    turn.requests.push(request(1, ran));
    turn.requests.push(request(2, Usage::default()));
    turn.requests.push(request(3, ran));
    let total = turn.usage();
    assert_eq!(
        (total.compaction_input, total.compaction_output),
        (Some(360_000), Some(7_000))
    );
    assert_eq!(total.input, None);
}

#[test]
fn openai_cache_write_lifetimes_survive_the_journal_round_trip() {
    let usage = Usage {
        input: Some(1000),
        total_input: Some(12000),
        cache_read: Some(4000),
        cache_write: Some(7000),
        cache_write_30m: Some(3000),
        cache_write_12h: Some(4000),
        ..Default::default()
    };
    let line = encode(&completed(usage), 5).to_string();
    assert_eq!(decoded(&line), usage);
}
