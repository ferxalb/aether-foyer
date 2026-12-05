//! Preserved reasoning through the context projection alone (no provider): a moving context
//! window strips Anthropic's signed thinking but not OpenAI's encrypted reasoning, and a
//! projection holds only the reasoning of the provider and model that is asking, leaving the
//! visible history and the recorded turns as they are.

use serde_json::{Value, json};

use super::context;
use super::provider::OPENAI_REASONING;
use super::reasoning_tests::{ALL, REASONING, THINKING, blocks, recorded, visible};
use crate::work::turn::{Request, Turn};
use crate::work::turn_event::{Outcome, Usage};

/// A completed turn whose every request opened with preserved reasoning of its provider.
fn made(i: usize, provider: &str, model: &str, requests: u32) -> Turn {
    let text = format!("task {i} {}", "x".repeat(60));
    let mut turn = Turn::new(text, provider.into(), model.into());
    for r in 1..=requests {
        let state = if provider == "openai" {
            json!({"type": OPENAI_REASONING, "item": {"type": "reasoning", "id": format!("rs_{i}_{r}"),
                "summary": [], "encrypted_content": format!("enc-{i}-{r}")}})
        } else {
            json!({"type": "thinking", "thinking": "plan", "signature": format!("sig-{i}-{r}")})
        };
        let content = json!([
            state,
            {"type": "text", "text": "Reading. ".repeat(10)},
            {"type": "tool_use", "id": format!("t{i}-{r}"), "name": "read_file", "input": {}},
        ]);
        turn.requests.push(Request {
            request: r,
            started_ms: 0,
            ended_ms: Some(1),
            estimate: 0,
            items: Vec::new(),
            stop: Some("tool_use".into()),
            usage: Usage::default(),
            message: Some(json!({"role": "assistant", "content": content})),
            failure: None,
        });
    }
    turn.outcome = Some((Outcome::Completed, String::new()));
    turn
}

/// How many earlier turns a projection left out (from its leading note).
fn omitted(messages: &[Value]) -> usize {
    let first = messages[0]["content"][0]["text"].as_str().unwrap_or("");
    first
        .strip_prefix("[Foyer: ")
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

#[test]
fn a_moving_window_strips_signed_thinking_but_not_encrypted_reasoning() {
    let openai: Vec<Turn> = (0..24).map(|i| made(i, "openai", "gpt-a", 3)).collect();
    let claude: Vec<Turn> = (0..24)
        .map(|i| made(i, "anthropic", "claude-a", 3))
        .collect();
    let ask = |turns: &[Turn], provider: &str, model: &str, budget: u64| {
        let earlier: Vec<&Turn> = turns.iter().collect();
        let next = Turn::new("now".into(), provider.into(), model.into());
        context::messages(&earlier, &next, 0, budget).map(|(m, _)| m)
    };
    let (mut moved, mut stripped) = (0, 0);
    for budget in (400..9_000).step_by(150) {
        let (Ok(o), Ok(c)) = (
            ask(&openai, "openai", "gpt-a", budget),
            ask(&claude, "anthropic", "claude-a", budget),
        ) else {
            continue;
        };
        let kept: Vec<Value> = openai[omitted(&o)..]
            .iter()
            .flat_map(|t| recorded(t, &REASONING))
            .collect();
        assert_eq!(
            blocks(&o, &REASONING),
            kept,
            "budget {budget}: every item of the turns that are sent"
        );
        let signed = claude[omitted(&c)..]
            .iter()
            .flat_map(|t| recorded(t, &THINKING))
            .count();
        let replayed = blocks(&c, &THINKING).len();
        assert!(replayed <= signed, "budget {budget}");
        if omitted(&c) == 0 {
            assert_eq!(
                replayed, signed,
                "budget {budget}: nothing moved, nothing stripped"
            );
        }
        moved += usize::from(omitted(&c) > 0);
        stripped += usize::from(replayed < signed);
    }
    assert!(
        moved > 0 && stripped > 0,
        "the sweep moved the window ({moved}) and stripped thinking ({stripped})"
    );
}

#[test]
fn a_projection_holds_only_the_askers_reasoning_and_never_changes_the_history() {
    let turns = vec![
        made(0, "openai", "gpt-a", 2),
        made(1, "openai", "gpt-b", 2),
        made(2, "anthropic", "claude-a", 2),
        made(3, "anthropic", "claude-b", 2),
        made(4, "openai", "gpt-a", 1),
    ];
    let before = turns.clone();
    let earlier: Vec<&Turn> = turns.iter().collect();
    let askers = [
        ("openai", "gpt-a"),
        ("openai", "gpt-b"),
        ("anthropic", "claude-a"),
        ("anthropic", "claude-b"),
        ("openai", "gpt-c"),
        ("other", "x"),
    ];
    let mut baseline: Option<Vec<Value>> = None;
    for (provider, model) in askers {
        let next = Turn::new("now".into(), provider.into(), model.into());
        let (messages, _) = context::messages(&earlier, &next, 0, u64::MAX).unwrap();
        let own = turns
            .iter()
            .filter(|t| t.provider == provider && t.model == model);
        let expected: Vec<Value> = own.flat_map(|t| recorded(t, &ALL)).collect();
        assert_eq!(blocks(&messages, &ALL), expected, "{provider}/{model}");
        let seen = visible(&messages);
        assert_eq!(
            *baseline.get_or_insert_with(|| seen.clone()),
            seen,
            "{provider}/{model}: the visible history is the same"
        );
    }
    assert_eq!(turns, before, "the recorded turns are never touched");
}
