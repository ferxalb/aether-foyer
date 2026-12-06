//! Responses API usage normalization: details present, absent, partial and inconsistent.

use super::*;
use crate::harness::accounting::{Family, non_reasoning_output, prompt};
use crate::work::turn_event::Usage;

fn usage_of(usage: Value) -> Usage {
    let events = run(&[completed(json!({"usage": usage}))]).unwrap();
    done(&events).usage
}

#[test]
fn the_prompt_is_restored_to_the_servers_total() {
    let u = usage_of(json!({"input_tokens": 300, "output_tokens": 50,
        "input_tokens_details": {"cached_tokens": 100, "cache_write_tokens": 50},
        "output_tokens_details": {"reasoning_tokens": 35}}));
    assert_eq!(
        (u.input, u.cache_read, u.cache_write),
        (Some(150), Some(100), Some(50))
    );
    assert_eq!(prompt(Family::OpenAi, &u).unwrap().tokens(), 300);
    assert_eq!(non_reasoning_output(&u), Some(15));
}

#[test]
fn absent_details_stay_unreported() {
    let u = usage_of(json!({"input_tokens": 10, "output_tokens": 5}));
    assert_eq!(
        (u.cache_read, u.cache_write, u.reasoning),
        (None, None, None)
    );
    assert_eq!(
        non_reasoning_output(&u),
        None,
        "no reasoning count, no split"
    );
    let only_output = usage_of(json!({"output_tokens": 5}));
    assert_eq!(
        (only_output.input, prompt(Family::OpenAi, &only_output)),
        (None, None)
    );
}

#[test]
fn inconsistent_and_malformed_counts_are_contained() {
    let over = usage_of(json!({"input_tokens": 5, "input_tokens_details": {"cached_tokens": 9}}));
    assert_eq!((over.input, over.cache_read), (Some(0), Some(9)));
    let bad = usage_of(json!({"input_tokens": "5", "output_tokens": -1,
        "output_tokens_details": {"reasoning_tokens": null}}));
    assert_eq!(bad, Usage::default());
    let wrong_shape = usage_of(json!({"input_tokens": 4, "input_tokens_details": 7,
        "output_tokens_details": []}));
    assert_eq!(
        (
            wrong_shape.input,
            wrong_shape.cache_read,
            wrong_shape.reasoning
        ),
        (Some(4), None, None)
    );
}

#[test]
fn reports_total_input_and_each_write_lifetime() {
    let usage = usage_of(json!({
        "input_tokens": 12000,
        "input_tokens_details": {
            "cached_tokens": 4000,
            "cache_write_tokens": 7000,
            "cache_write_tokens_details": {"ttl_30m_tokens": 3000, "ttl_12h_tokens": 4000}
        }
    }));
    assert_eq!(usage.total_input, Some(12000));
    assert_eq!(usage.input, Some(1000));
    assert_eq!(usage.cache_write_30m, Some(3000));
    assert_eq!(usage.cache_write_12h, Some(4000));
}
