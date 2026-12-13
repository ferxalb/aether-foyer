//! First-party prompt layout and cache options, gated to documented models.

use serde_json::{Value, json};

use super::config::{OpenAiConfig, PromptCache};
use crate::harness::provider::{ModelRequest, OPENAI_COMPACTION, OPENAI_REASONING};

const DEVELOPER_PREFIX: &str = "foyer_developer_prefix";

pub(super) fn legacy(body: &mut Value, request: &ModelRequest, config: &OpenAiConfig) {
    if config.name() != "openai" || config.prompt_cache == PromptCache::Baseline {
        return;
    }
    match request.model.as_str() {
        "gpt-5.5" | "gpt-5.5-pro" | "gpt-5.4" | "gpt-5.4-mini" => {
            body["prompt_cache_key"] = json!("aether-foyer");
        }
        _ => return,
    }
    if config.prompt_cache == PromptCache::Extended && request.model != "gpt-5.4-mini" {
        body["prompt_cache_retention"] = json!("24h");
    }
}

pub(super) fn responses(body: &mut Value, request: &ModelRequest, config: &OpenAiConfig) {
    legacy(body, request, config);
    if config.name() != "openai" || config.prompt_cache == PromptCache::Baseline {
        return;
    }
    let model = request.model.as_str();
    let tail_instructions = matches!(model, "gpt-6.2-sol" | "gpt-6.2-astra");
    let experiment = matches!(
        config.prompt_cache,
        PromptCache::Breakpoint | PromptCache::ExplicitOnly | PromptCache::Extended
    ) && matches!(
        model,
        "gpt-6.2-sol" | "gpt-6.2-astra" | "gpt-6.1-terra" | "gpt-6-luna"
    );
    if !(tail_instructions || experiment) || request.system.is_empty() || has_legacy_state(request)
    {
        return;
    }

    let mut block = json!({"type": "input_text", "text": request.system});
    if experiment {
        let mode = if config.prompt_cache == PromptCache::ExplicitOnly {
            "explicit"
        } else {
            "implicit"
        };
        body["prompt_cache_options"] = json!({"mode": mode});
        block["prompt_cache_breakpoint"] = json!({"mode": "explicit"});
        if config.prompt_cache == PromptCache::Extended {
            block["prompt_cache_breakpoint"]["ttl"] = json!("12h");
        }
    }
    body.as_object_mut().unwrap().remove("instructions");
    body["input"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"role": "developer", "content": [block]}));
}

fn is_opaque(block: &Value) -> bool {
    matches!(
        block["type"].as_str(),
        Some(OPENAI_REASONING | OPENAI_COMPACTION)
    )
}

/// Saved opaque reasoning and compaction may depend on the original prompt layout.
fn has_legacy_state(request: &ModelRequest) -> bool {
    request
        .messages
        .iter()
        .filter_map(|message| message["content"].as_array())
        .flatten()
        .any(|block| is_opaque(block) && block[DEVELOPER_PREFIX] != true)
}

/// Mark the local wrapper, leaving the provider item byte-for-byte intact on replay.
pub(super) fn mark_developer_prefix(message: &mut Value) {
    if let Some(blocks) = message["content"].as_array_mut() {
        for block in blocks.iter_mut().filter(|block| is_opaque(block)) {
            block[DEVELOPER_PREFIX] = json!(true);
        }
    }
}
