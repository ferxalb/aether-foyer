use serde_json::json;

use super::accounting::*;
use crate::work::turn_event::Usage;

fn usage(input: Option<u64>, read: Option<u64>, write: Option<u64>) -> Usage {
    Usage {
        input,
        cache_read: read,
        cache_write: write,
        ..Default::default()
    }
}

#[test]
fn providers_are_told_apart_by_name() {
    assert_eq!(Family::of("anthropic"), Some(Family::Anthropic));
    assert_eq!(Family::of("openai"), Some(Family::OpenAi));
    assert_eq!(Family::of("openai-compatible"), Some(Family::OpenAi));
    assert_eq!(Family::of("scripted"), None);
}

#[test]
fn an_unreported_input_is_not_a_prompt() {
    assert_eq!(prompt(Family::Anthropic, &Usage::default()), None);
    assert_eq!(compare(Family::OpenAi, 100, &Usage::default()), None);
}

#[test]
fn anthropic_prompt_is_exact_only_when_both_cache_counts_were_reported() {
    let p = prompt(Family::Anthropic, &usage(Some(20), Some(100), Some(0))).unwrap();
    assert_eq!((p.tokens(), p.exact), (120, true));
    let p = prompt(Family::Anthropic, &usage(Some(20), Some(100), None)).unwrap();
    assert_eq!((p.tokens(), p.exact), (120, false), "a lower bound");
    assert_eq!(p.cache_write, None, "missing stays missing, not zero");
}

#[test]
fn openai_prompt_is_the_servers_total_even_without_cache_details() {
    // Foyer kept prompt_tokens − cached as `input`; with no cache details it is the total.
    let p = prompt(Family::OpenAi, &usage(Some(220), None, None)).unwrap();
    assert_eq!((p.tokens(), p.exact), (220, true));
    let p = prompt(Family::OpenAi, &usage(Some(120), Some(100), None)).unwrap();
    assert_eq!((p.tokens(), p.exact), (220, true));
}

#[test]
fn non_reasoning_output_needs_both_counts() {
    let mut u = Usage {
        output: Some(100),
        ..Default::default()
    };
    assert_eq!(
        non_reasoning_output(&u),
        None,
        "Anthropic: thinking is not split out"
    );
    u.reasoning = Some(60);
    assert_eq!(non_reasoning_output(&u), Some(40));
    u.reasoning = Some(500);
    assert_eq!(non_reasoning_output(&u), Some(0), "never negative");
}

#[test]
fn an_estimate_is_compared_with_the_reported_figure_and_flagged_when_that_is_partial() {
    let a = compare(Family::Anthropic, 300, &usage(Some(100), Some(50), None)).unwrap();
    assert_eq!(
        (a.reported, a.delta(), a.reported_is_lower_bound),
        (150, 150, true)
    );
    assert_eq!(a.ratio(), Some(2.0));
    let a = compare(Family::OpenAi, 90, &usage(Some(100), None, None)).unwrap();
    assert_eq!((a.delta(), a.reported_is_lower_bound), (-10, false));
    let zero = compare(Family::OpenAi, 5, &usage(Some(0), None, None)).unwrap();
    assert_eq!(zero.ratio(), None);
}

#[test]
fn footprint_counts_projection_bytes_and_separates_opaque_payload() {
    let messages = vec![
        json!({"role": "user", "content": [{"type": "text", "text": "hi"}]}),
        json!({"role": "assistant", "content": [
            {"type": "thinking", "thinking": "hmm", "signature": "S".repeat(100)},
            {"type": "redacted_thinking", "data": "D".repeat(50)},
            {"type": "openai_reasoning", "item": {"id": "r", "encrypted_content": "E".repeat(30)}},
            {"type": "text", "text": "ok"},
        ]}),
    ];
    let f = footprint(&messages);
    assert_eq!(f.opaque_bytes, 180);
    assert_eq!(f.blocks, 5);
    assert_eq!(
        f.projection_bytes,
        serde_json::to_string(&messages).unwrap().len()
    );
    assert_eq!(
        footprint(&[]),
        Footprint {
            projection_bytes: 2,
            ..Default::default()
        }
    );
}

#[test]
fn the_benchmarks_copy_of_the_reasoning_block_name_matches_the_providers() {
    assert_eq!(
        super::footprint::OPENAI_REASONING,
        super::provider::OPENAI_REASONING
    );
}

#[test]
fn inconsistent_or_partial_usage_is_never_turned_into_a_number() {
    // Reasoning without an output count: no split.
    let u = Usage {
        reasoning: Some(5),
        ..Default::default()
    };
    assert_eq!(non_reasoning_output(&u), None);
    // Cache counts without an input count: no prompt (the sum would hide the missing part).
    assert_eq!(
        prompt(Family::Anthropic, &usage(None, Some(5), Some(1))),
        None
    );
    // An estimate is compared only with a reported prompt, and zero reports no ratio.
    assert_eq!(
        compare(Family::Anthropic, 9, &usage(None, Some(5), None)),
        None
    );
    // Absurd counts saturate instead of wrapping.
    let huge = prompt(Family::Anthropic, &usage(Some(u64::MAX), Some(1), Some(1))).unwrap();
    assert_eq!(huge.tokens(), u64::MAX);
    let a = compare(Family::OpenAi, u64::MAX, &usage(Some(1), None, None)).unwrap();
    assert_eq!(a.delta(), i64::MAX - 1);
}

#[test]
fn projection_bytes_are_not_the_provider_request_bytes() {
    use crate::harness::anthropic::{AnthropicConfig, ApiKey};
    use crate::harness::provider::ModelRequest;
    let messages = vec![
        json!({"role": "user", "content": [{"type": "text", "text": "hi"}]}),
        json!({"role": "assistant", "content": [
            {"type": "openai_reasoning", "item": {"id": "r", "encrypted_content": "E".repeat(500)}},
            {"type": "text", "text": "ok"}]}),
    ];
    let projection = footprint(&messages).projection_bytes;
    let request = ModelRequest {
        model: "m".into(),
        effort: None,
        system: "system".into(),
        tools: Vec::new(),
        messages,
        max_tokens: 10,
    };
    let key = ApiKey::new("k").unwrap();
    let body = crate::harness::anthropic::request::body(&request, &AnthropicConfig::new(key));
    let provider = body.to_string().len();
    assert_ne!(projection, provider, "two different measurements");
    // The Anthropic adapter leaves another provider's reasoning block out of the request.
    assert!(!body.to_string().contains("encrypted_content"));
    assert!(projection > 500);
}

#[test]
fn compaction_tokens_are_reported_apart_from_the_prompt_and_the_output() {
    let mut u = Usage {
        input: Some(23_000),
        output: Some(1_000),
        cache_read: Some(0),
        cache_write: Some(0),
        ..Default::default()
    };
    assert_eq!(compaction_tokens(&u), None, "never zero when nothing ran");
    u.compaction_input = Some(180_000);
    u.compaction_output = Some(3_500);
    assert_eq!(compaction_tokens(&u), Some(183_500));
    let p = prompt(Family::Anthropic, &u).unwrap();
    assert_eq!(
        p.tokens(),
        23_000,
        "the prompt does not include the compaction run"
    );
    let estimate = compare(Family::Anthropic, 23_000, &u).unwrap();
    assert_eq!(
        estimate.delta(),
        0,
        "so the estimate is compared with the prompt alone"
    );
}
