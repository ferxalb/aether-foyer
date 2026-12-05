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
fn visible_output_needs_both_counts() {
    let mut u = Usage {
        output: Some(100),
        ..Default::default()
    };
    assert_eq!(
        visible_output(&u),
        None,
        "Anthropic: thinking is not split out"
    );
    u.reasoning = Some(60);
    assert_eq!(visible_output(&u), Some(40));
    u.reasoning = Some(500);
    assert_eq!(visible_output(&u), Some(0), "never negative");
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
fn footprint_counts_wire_bytes_and_separates_opaque_payload() {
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
        f.wire_bytes,
        serde_json::to_string(&messages).unwrap().len()
    );
    assert_eq!(
        footprint(&[]),
        Footprint {
            wire_bytes: 2,
            ..Default::default()
        }
    );
}
