//! How the Messages API's usage fields are read: partial, repeated, missing or malformed.

use serde_json::{Value, json};

use super::*;
use crate::harness::accounting::{Family, prompt};
use crate::harness::anthropic::sse::SseEvent;

fn usage(start: Value, delta: Value) -> Usage {
    let mut a = Assembler::default();
    let event = |name: &str, data: Value| SseEvent {
        name: Some(name.into()),
        data: data.to_string(),
    };
    let mut done = None;
    for e in [
        event("message_start", json!({"message": {"usage": start}})),
        event(
            "message_delta",
            json!({"delta": {"stop_reason": "end_turn"}, "usage": delta}),
        ),
        event("message_stop", json!({})),
    ] {
        for out in a.take(&e).unwrap() {
            if let StreamEvent::Completed(c) = out {
                done = Some(c.usage);
            }
        }
    }
    done.expect("a completion")
}

#[test]
fn input_and_cache_counts_are_disjoint_and_sum_to_the_prompt() {
    let u = usage(
        json!({"input_tokens": 20, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 5}),
        json!({"output_tokens": 42}),
    );
    assert_eq!(
        (u.input, u.cache_read, u.cache_write),
        (Some(20), Some(100), Some(5))
    );
    assert_eq!(
        (u.output, u.reasoning),
        (Some(42), None),
        "thinking is not split out"
    );
    let p = prompt(Family::Anthropic, &u).unwrap();
    assert_eq!((p.tokens(), p.exact), (125, true));
}

#[test]
fn missing_cache_fields_stay_missing_and_make_the_prompt_a_lower_bound() {
    let u = usage(json!({"input_tokens": 20}), json!({"output_tokens": 1}));
    assert_eq!((u.cache_read, u.cache_write), (None, None));
    let p = prompt(Family::Anthropic, &u).unwrap();
    assert_eq!((p.tokens(), p.exact), (20, false));
    let none = usage(json!({}), json!({}));
    assert_eq!(none, Usage::default());
    assert_eq!(prompt(Family::Anthropic, &none), None);
}

#[test]
fn a_later_event_updates_what_it_reports_and_never_erases_what_it_omits() {
    let u = usage(
        json!({"input_tokens": 20, "cache_read_input_tokens": 100, "output_tokens": 1}),
        json!({"output_tokens": 42, "input_tokens": null, "cache_read_input_tokens": 90}),
    );
    assert_eq!(
        (u.input, u.cache_read, u.output),
        (Some(20), Some(90), Some(42))
    );
}

#[test]
fn malformed_counts_are_unreported_not_zero() {
    let u = usage(
        json!({"input_tokens": -3, "cache_read_input_tokens": "9", "cache_creation_input_tokens": 1.5}),
        json!({"output_tokens": null}),
    );
    assert_eq!(u, Usage::default());
}
