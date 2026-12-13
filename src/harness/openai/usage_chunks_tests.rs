//! Chat Completions usage normalization: provider variants, missing and inconsistent fields.

use super::*;
use crate::harness::accounting::{Family, prompt};
use crate::work::turn_event::Usage;

fn usage_of(chunks: &[Value]) -> Usage {
    let mut payloads = vec![data(json!({"content": "x"}), Some("stop"))];
    payloads.extend(
        chunks
            .iter()
            .map(|u| json!({"choices": [], "usage": u}).to_string()),
    );
    payloads.push("[DONE]".into());
    done(&run(&payloads).unwrap()).usage
}

#[test]
fn the_prompt_is_restored_to_the_servers_total_for_every_variant() {
    for (usage, total) in [
        (
            json!({"prompt_tokens": 220, "prompt_tokens_details": {"cached_tokens": 100, "cache_write_tokens": 20}}),
            220,
        ),
        (
            json!({"prompt_tokens": 50, "prompt_cache_hit_tokens": 30}),
            50,
        ),
        (json!({"prompt_tokens": 7}), 7),
    ] {
        let u = usage_of(&[usage]);
        let p = prompt(Family::OpenAi, &u).unwrap();
        assert_eq!((p.tokens(), p.exact), (total, true), "{u:?}");
    }
}

#[test]
fn a_missing_prompt_count_is_unreported_even_when_cache_counts_exist() {
    let u =
        usage_of(&[json!({"prompt_tokens_details": {"cached_tokens": 9}, "completion_tokens": 4})]);
    assert_eq!((u.input, u.cache_read, u.output), (None, Some(9), Some(4)));
    assert_eq!(prompt(Family::OpenAi, &u), None);
}

#[test]
fn inconsistent_counts_never_go_negative_and_malformed_ones_are_ignored() {
    let u = usage_of(&[json!({"prompt_tokens": 5, "prompt_tokens_details": {"cached_tokens": 9}})]);
    assert_eq!(
        (u.input, u.cache_read),
        (Some(0), Some(9)),
        "cached exceeds the prompt"
    );
    let bad = usage_of(&[json!({"prompt_tokens": -5, "completion_tokens": "7",
        "prompt_tokens_details": {"cached_tokens": 1.5},
        "completion_tokens_details": {"reasoning_tokens": -1}})]);
    assert_eq!(bad, Usage::default());
    let split = usage_of(&[json!({"completion_tokens": 10,
        "completion_tokens_details": {"reasoning_tokens": 40}})]);
    assert_eq!(
        (split.output, split.reasoning),
        (Some(10), Some(40)),
        "kept as reported"
    );
}

#[test]
fn a_second_usage_chunk_updates_and_does_not_erase() {
    let u = usage_of(&[
        json!({"prompt_tokens": 100, "completion_tokens": 1,
            "completion_tokens_details": {"reasoning_tokens": 1}}),
        json!({"completion_tokens": 30}),
    ]);
    assert_eq!(
        (u.input, u.output, u.reasoning),
        (Some(100), Some(30), Some(1))
    );
}
