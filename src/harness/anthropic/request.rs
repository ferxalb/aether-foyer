//! The Messages API request body and the adapter's configuration.
//!
//! Consecutive requests of a turn differ only by messages appended at the end: tools and
//! system are identical and earlier messages are sent back unchanged. That is what prompt
//! caching needs (the API caches the prompt in its order: tools, system, messages), and
//! automatic caching (`cache_control` at the top level) moves the cache point forward as the
//! conversation grows.

use std::borrow::Cow;
use std::fmt;
use std::time::Duration;

use serde_json::{Value, json};

use crate::harness::provider::{
    ANTHROPIC_COMPACTION, ModelRequest, OPENAI_COMPACTION, OPENAI_REASONING,
};
use crate::harness::replay::native_compaction;

pub const DEFAULT_ENDPOINT: &str = "https://api.anthropic.com";
pub const API_VERSION: &str = "2026-10-21";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Models offered in the model picker. Any model id can be configured.
pub const MODELS: [&str; 4] = [
    "claude-fable-5-2",
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
];
/// Input tokens at which the API compacts the conversation by default (its minimum is 50,000).
pub const DEFAULT_COMPACTION: u64 = 100_000;
const MIN_COMPACTION: u64 = 50_000;
/// The trigger sent when compaction is turned off but a request still carries a compaction
/// block, so the edit the API requires cannot start a new compaction: the API's default
/// trigger is 150,000 input tokens, which would. No context window comes near this value.
const NEVER_COMPACT: u64 = 10_000_000;
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// An API key. Its `Debug` never shows it; it is never written to history or logs.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: impl Into<String>) -> Option<Self> {
        let key = key.into().trim().to_string();
        let printable = key.chars().all(|c| c.is_ascii_graphic());
        (!key.is_empty() && printable).then_some(Self(key))
    }

    pub(super) fn expose(&self) -> &str {
        &self.0
    }

    /// The bytes handed to the system credential store (the only place a key is kept).
    pub fn expose_for_storage(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

#[derive(Clone, Debug)]
pub struct AnthropicConfig {
    /// Scheme and host, without a path. `https` is required except for a loopback test server.
    pub endpoint: String,
    pub key: ApiKey,
    /// Ask the API to retry on a fallback model when the requested one is overloaded
    /// (`server-side-fallback-2026-07-01` beta). Off unless configured.
    pub fallbacks: bool,
    /// No byte for this long ends the request as stalled.
    pub stall: Duration,
    /// Retries of a request that failed before any output.
    pub max_retries: u32,
    /// Server-side compaction (`compact_20260112`, beta `compact-2026-01-12`): the input
    /// tokens at which the API summarizes the conversation so far, for the models documented
    /// to support it. `None` turns it off. Foyer's own context window stays the fallback.
    pub compaction: Option<u64>,
}

impl AnthropicConfig {
    pub fn new(key: ApiKey) -> Self {
        Self {
            endpoint: DEFAULT_ENDPOINT.into(),
            key,
            fallbacks: false,
            stall: Duration::from_secs(120),
            max_retries: 3,
            compaction: Some(DEFAULT_COMPACTION),
        }
    }

    /// The messages URL, or why the endpoint is not acceptable.
    pub fn url(&self) -> Result<String, String> {
        let endpoint = self.endpoint.trim_end_matches('/');
        if !endpoint.starts_with("https://") && !is_loopback_endpoint(endpoint) {
            return Err(format!("{endpoint} is not an https endpoint"));
        }
        Ok(format!("{endpoint}/v1/messages"))
    }

    /// True only for a plain-http loopback test server (never for a remote host).
    pub fn is_loopback(&self) -> bool {
        is_loopback_endpoint(self.endpoint.trim_end_matches('/'))
    }
}

/// `http://` + loopback host + numeric port, and nothing that could change the real host.
/// A prefix check is not enough: `http://127.0.0.1:80@evil.test` has the host `evil.test`.
fn is_loopback_endpoint(endpoint: &str) -> bool {
    let Some(rest) = endpoint.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let Some((host, port)) = authority.rsplit_once(':') else {
        return false;
    };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
        && !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
}

pub fn body(request: &ModelRequest, config: &AnthropicConfig) -> Value {
    let tools: Vec<Value> = request
        .tools
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "input_schema": t.schema,
                "eager_input_streaming": true,
            })
        })
        .collect();
    let mut body = json!({
        "model": request.model,
        "max_tokens": request.max_tokens,
        "stream": true,
        "tools": tools,
        "tool_choice": { "type": "auto" },
        "system": [{ "type": "text", "text": request.system }],
        "messages": portable(&request.messages),
        "cache_control": { "type": "ephemeral" },
    });
    if let Some(effort) = &request.effort {
        body["output_config"] = json!({ "effort": effort });
    }
    if config.fallbacks {
        body["fallbacks"] = json!("default");
    }
    let holds = request.messages.iter().any(holds_compaction);
    let wanted = config.compaction.is_some() && native_compaction("anthropic", &request.model);
    // The documentation requires the edit on every request that carries a compaction block,
    // whatever the setting says now. The API compacts at its own default trigger when none is
    // sent, so a disabled setting sends one that is never reached.
    if wanted || holds {
        let value = match config.compaction {
            Some(trigger) if wanted => trigger.max(MIN_COMPACTION),
            _ => NEVER_COMPACT,
        };
        body["context_management"] = json!({ "edits": [{
            "type": "compact_20260112",
            "trigger": { "type": "input_tokens", "value": value },
        }]});
    }
    body
}

fn holds_compaction(message: &Value) -> bool {
    let blocks = message["content"].as_array();
    blocks.is_some_and(|c| c.iter().any(|b| b["type"] == ANTHROPIC_COMPACTION))
}

/// Whether a serialized request body carries the compaction edit (an unescaped key, which no
/// message text can produce).
pub fn has_edit(payload: &str) -> bool {
    payload.contains("\"context_management\":{\"edits\"")
}

/// The messages as this API takes them. The transcript is shared by every provider, and the
/// OpenAI adapter keeps its reasoning items in it; they mean nothing here and are left out
/// (nothing is copied when there are none). A message left without content says so.
fn portable(messages: &[Value]) -> Cow<'_, [Value]> {
    let foreign =
        |block: &Value| block["type"] == OPENAI_REASONING || block["type"] == OPENAI_COMPACTION;
    let holds = |m: &Value| {
        m["content"]
            .as_array()
            .is_some_and(|c| c.iter().any(foreign))
    };
    if !messages.iter().any(holds) {
        return Cow::Borrowed(messages);
    }
    let strip = |m: &Value| {
        let mut m = m.clone();
        if let Some(content) = m["content"].as_array_mut() {
            content.retain(|b| !foreign(b));
            if content.is_empty() {
                content.push(json!({"type": "text",
                    "text": "[Foyer: this response had no visible content.]"}));
            }
        }
        m
    };
    Cow::Owned(
        messages
            .iter()
            .map(|m| if holds(m) { strip(m) } else { m.clone() })
            .collect(),
    )
}

/// `edit`: the body carries the compaction edit (see [`has_edit`]).
pub fn headers(config: &AnthropicConfig, edit: bool) -> Vec<(&'static str, String)> {
    let mut headers = vec![
        ("content-type", "application/json".to_string()),
        ("anthropic-version", API_VERSION.to_string()),
        ("x-api-key", config.key.expose().to_string()),
    ];
    let mut betas = Vec::new();
    if config.fallbacks {
        betas.push("server-side-fallback-2026-07-01");
    }
    if config.compaction.is_some() || edit {
        betas.push("compact-2026-01-12");
    }
    if !betas.is_empty() {
        headers.push(("anthropic-beta", betas.join(",")));
    }
    headers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::provider::ToolSpec;

    #[test]
    fn the_body_keeps_a_stable_prefix_and_never_holds_the_key() {
        let config = AnthropicConfig::new(ApiKey::new("sk-test-secret").unwrap());
        let mut request = ModelRequest {
            model: DEFAULT_MODEL.into(),
            effort: Some("high".into()),
            system: "system".into(),
            tools: vec![ToolSpec {
                name: "read_file",
                description: "Read",
                schema: json!({"type": "object"}),
            }],
            messages: vec![json!({"role": "user", "content": "hi"})],
            max_tokens: 1000,
        };
        let first = body(&request, &config).to_string();
        request
            .messages
            .push(json!({"role": "assistant", "content": "ok"}));
        let second = body(&request, &config).to_string();
        let prefix = first.find("\"messages\"").unwrap();
        assert_eq!(first[..prefix], second[..prefix]);
        assert!(!second.contains("sk-test-secret"));
        assert_eq!(format!("{:?}", config.key), "ApiKey(<redacted>)");
        assert!(!format!("{config:?}").contains("secret"));
    }

    #[test]
    fn another_providers_reasoning_is_left_out_of_the_messages() {
        let reasoning = json!({"type": OPENAI_REASONING, "item": {"type": "reasoning"}});
        let text = json!({"type": "text", "text": "ok"});
        let plain = vec![json!({"role": "user", "content": "hi"})];
        assert!(matches!(portable(&plain), Cow::Borrowed(_)));
        let mixed = vec![
            json!({"role": "assistant", "content": [reasoning.clone(), text.clone()]}),
            json!({"role": "assistant", "content": [reasoning]}),
        ];
        let out = portable(&mixed);
        assert_eq!(out[0]["content"], json!([text]));
        assert_eq!(out[1]["content"][0]["type"], "text");
        assert!(
            !serde_json::to_string(&*out)
                .unwrap()
                .contains(OPENAI_REASONING)
        );
    }

    #[test]
    fn only_https_or_loopback_endpoints_are_used() {
        let mut config = AnthropicConfig::new(ApiKey::new("k").unwrap());
        assert_eq!(
            config.url().unwrap(),
            "https://api.anthropic.com/v1/messages"
        );
        config.endpoint = "http://example.com".into();
        assert!(config.url().is_err());
        for hostile in [
            "http://127.0.0.1:80@evil.test",
            "http://localhost:1@evil.test/x",
            "http://127.0.0.1:9.evil.test",
            "http://127.0.0.1:",
            "http://127.0.0.1",
        ] {
            config.endpoint = hostile.into();
            assert!(config.url().is_err(), "{hostile}");
            assert!(!config.is_loopback(), "{hostile}");
        }
        config.endpoint = "http://127.0.0.1:9/".into();
        assert_eq!(config.url().unwrap(), "http://127.0.0.1:9/v1/messages");
        assert!(ApiKey::new("  ").is_none());
        assert!(ApiKey::new("a\nb").is_none());
    }
}
