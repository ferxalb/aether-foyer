//! The Chat Completions request: body and headers.
//!
//! Consecutive requests of a turn differ only by messages appended at the end; the tools, their
//! order and every earlier message are byte-identical, which is what OpenAI's automatic prompt
//! caching needs (it matches the longest common prefix of the prompt, at no extra cost).

use serde_json::{Value, json};

use super::config::{Auth, OpenAiConfig, TokenParam, WIRE_EFFORTS};
use super::wire;
use crate::harness::provider::ModelRequest;

pub fn body(request: &ModelRequest, config: &OpenAiConfig) -> Value {
    let dialect = &config.dialect;
    let mut body = json!({
        "model": request.model,
        "messages": wire::messages(&request.system, &request.messages),
        "stream": true,
    });
    match dialect.token_param {
        TokenParam::MaxCompletionTokens => {
            body["max_completion_tokens"] = json!(request.max_tokens)
        }
        TokenParam::MaxTokens => body["max_tokens"] = json!(request.max_tokens),
    }
    if dialect.include_usage {
        body["stream_options"] = json!({ "include_usage": true });
    }
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.schema,
                    },
                })
            })
            .collect();
        body["tools"] = Value::Array(tools);
        body["tool_choice"] = json!("auto");
    }
    if dialect.reasoning_effort
        && let Some(effort) = request.effort.as_deref()
        && WIRE_EFFORTS.contains(&effort)
    {
        body["reasoning_effort"] = json!(effort);
    }
    if dialect.store_false {
        body["store"] = json!(false);
    }
    body
}

pub fn headers(config: &OpenAiConfig) -> Vec<(String, String)> {
    let mut headers = vec![
        ("content-type".to_string(), "application/json".to_string()),
        ("accept".to_string(), "text/event-stream".to_string()),
        (
            "user-agent".to_string(),
            format!("aether-foyer/{}", env!("CARGO_PKG_VERSION")),
        ),
    ];
    if let Some(key) = &config.key {
        let key = String::from_utf8_lossy(key.expose_for_storage()).into_owned();
        match &config.auth {
            Auth::Bearer => headers.push(("authorization".into(), format!("Bearer {key}"))),
            Auth::Header(name) => headers.push((name.to_ascii_lowercase(), key)),
            Auth::None => {}
        }
    }
    if let Some(org) = &config.organization {
        headers.push(("openai-organization".into(), org.clone()));
    }
    if let Some(project) = &config.project {
        headers.push(("openai-project".into(), project.clone()));
    }
    for (name, value) in &config.headers {
        headers.push((name.to_ascii_lowercase(), value.clone()));
    }
    headers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::anthropic::ApiKey;
    use crate::harness::provider::ToolSpec;

    fn request() -> ModelRequest {
        ModelRequest {
            model: "gpt-5.5".into(),
            effort: Some("high".into()),
            system: "system".into(),
            tools: vec![ToolSpec {
                name: "read_file",
                description: "Read",
                schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
            }],
            messages: vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})],
            max_tokens: 1000,
        }
    }

    fn key() -> ApiKey {
        ApiKey::new("sk-test-secret").unwrap()
    }

    #[test]
    fn openai_gets_its_documented_fields() {
        let body = body(&request(), &OpenAiConfig::openai(key()));
        assert_eq!(body["model"], "gpt-5.5");
        assert_eq!(body["stream"], true);
        assert_eq!(body["stream_options"], json!({"include_usage": true}));
        assert_eq!(body["max_completion_tokens"], 1000);
        assert!(body.get("max_tokens").is_none());
        assert_eq!(body["reasoning_effort"], "high");
        assert_eq!(body["store"], false);
        assert_eq!(body["tool_choice"], "auto");
        assert_eq!(
            body["messages"][0],
            json!({"role": "system", "content": "system"})
        );
        assert_eq!(
            body["messages"][1],
            json!({"role": "user", "content": "hi"})
        );
        assert_eq!(
            body["tools"][0],
            json!({"type": "function", "function": {
                "name": "read_file", "description": "Read",
                "parameters": {"type": "object", "properties": {"path": {"type": "string"}}}}})
        );
    }

    #[test]
    fn a_compatible_server_gets_only_the_common_core() {
        let config = OpenAiConfig::compatible("http://127.0.0.1:11434/v1", None);
        let body = body(&request(), &config);
        assert_eq!(body["max_tokens"], 1000);
        for absent in ["max_completion_tokens", "reasoning_effort", "store"] {
            assert!(body.get(absent).is_none(), "{absent}");
        }
        assert_eq!(body["stream_options"], json!({"include_usage": true}));
        let mut config = config;
        config.dialect.include_usage = false;
        assert!(
            super::body(&request(), &config)
                .get("stream_options")
                .is_none()
        );
    }

    #[test]
    fn only_documented_efforts_are_sent_and_no_tools_means_no_tool_choice() {
        let mut r = request();
        r.effort = Some("turbo".into());
        r.tools.clear();
        let body = body(&r, &OpenAiConfig::openai(key()));
        assert!(body.get("reasoning_effort").is_none());
        assert!(body.get("tools").is_none() && body.get("tool_choice").is_none());
        for effort in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
            r.effort = Some(effort.into());
            assert_eq!(
                super::body(&r, &OpenAiConfig::openai(key()))["reasoning_effort"],
                effort
            );
        }
        r.effort = None;
        assert!(
            super::body(&r, &OpenAiConfig::openai(key()))
                .get("reasoning_effort")
                .is_none()
        );
    }

    #[test]
    fn the_prefix_of_the_messages_is_stable_and_the_body_never_holds_the_key() {
        let config = OpenAiConfig::openai(key());
        let mut r = request();
        let first = body(&r, &config);
        r.messages
            .push(json!({"role": "assistant", "content": [{"type": "text", "text": "ok"}]}));
        let second = body(&r, &config);
        assert_eq!(first["tools"], second["tools"]);
        let (before, after) = (
            first["messages"].as_array().unwrap(),
            second["messages"].as_array().unwrap(),
        );
        assert_eq!(before[..], after[..before.len()]);
        assert_eq!(after.len(), before.len() + 1);
        assert!(!second.to_string().contains("sk-test-secret"));
        assert!(!format!("{config:?}").contains("secret"));
    }

    #[test]
    fn headers_carry_the_key_only_as_configured() {
        let mut config = OpenAiConfig::openai(key());
        config.organization = Some("org-1".into());
        config.project = Some("proj-1".into());
        config
            .headers
            .push(("HTTP-Referer".into(), "https://example.test".into()));
        let h = headers(&config);
        let get = |n: &str| h.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("authorization"), Some("Bearer sk-test-secret"));
        assert_eq!(get("openai-organization"), Some("org-1"));
        assert_eq!(get("openai-project"), Some("proj-1"));
        assert_eq!(get("http-referer"), Some("https://example.test"));
        assert_eq!(get("accept"), Some("text/event-stream"));
        assert!(get("user-agent").unwrap().starts_with("aether-foyer/"));

        config.auth = Auth::Header("api-key".into());
        let h = headers(&config);
        assert!(h.iter().all(|(k, _)| k != "authorization"));
        assert!(
            h.iter()
                .any(|(k, v)| k == "api-key" && v == "sk-test-secret")
        );

        config.auth = Auth::None;
        assert!(
            !headers(&config)
                .iter()
                .any(|(_, v)| v.contains("sk-test-secret"))
        );
        let keyless = OpenAiConfig::compatible("http://localhost:1/v1", None);
        assert!(headers(&keyless).iter().all(|(k, _)| k != "authorization"));
    }
}
