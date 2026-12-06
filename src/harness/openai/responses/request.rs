//! The Responses request body.
//!
//! * `instructions` is the system prompt, `input` the conversation (see [`super::wire`]).
//! * Function tools are flat (`name` beside `type`), and `strict` is sent as `false`: the
//!   Responses API defaults it to `true`, which demands a closed schema (`additionalProperties:
//!   false`, every property required) that Foyer's tool schemas are not.
//! * `store: false` keeps the conversation off the provider's servers; the reasoning a model
//!   needs to continue after a tool call is then returned encrypted
//!   (`include: ["reasoning.encrypted_content"]`) and sent back by [`super::wire`].
//! * `reasoning.effort` only when the dialect takes it and the value is one the API documents.
//!
//! Consecutive requests of a turn differ only by items appended at the end, which is what the
//! provider's automatic prompt cache needs.

use serde_json::{Value, json};

use crate::harness::openai::config::{OpenAiConfig, WIRE_EFFORTS};
use crate::harness::provider::ModelRequest;
use crate::harness::replay::native_compaction;

pub fn body(request: &ModelRequest, config: &OpenAiConfig) -> Value {
    let dialect = &config.dialect;
    let mut body = json!({
        "model": request.model,
        "instructions": request.system,
        "input": super::wire::input(&request.messages),
        "stream": true,
        "max_output_tokens": request.max_tokens,
    });
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.schema,
                    "strict": false,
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
        body["reasoning"] = json!({ "effort": effort });
    }
    if dialect.store_false {
        body["store"] = json!(false);
        body["include"] = json!(["reasoning.encrypted_content"]);
    }
    // Only OpenAI's own API (`store_false` is its dialect) and the models documented to
    // compact; the item comes back in the stream and is replayed by `wire`.
    if dialect.store_false
        && let Some(threshold) = config.compaction
        && native_compaction("openai", &request.model)
    {
        body["context_management"] =
            json!([{ "type": "compaction", "compact_threshold": threshold }]);
    }
    body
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
                description: "Reads a file",
                schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
            }],
            messages: vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})],
            max_tokens: 4096,
        }
    }

    fn openai() -> OpenAiConfig {
        OpenAiConfig::openai(ApiKey::new("sk-test-secret").unwrap())
    }

    #[test]
    fn the_openai_request_has_every_documented_field() {
        let body = body(&request(), &openai());
        assert_eq!(
            body,
            json!({
                "model": "gpt-5.5",
                "instructions": "system",
                "input": [{"role": "user", "content": "hi"}],
                "stream": true,
                "max_output_tokens": 4096,
                "tools": [{
                    "type": "function", "name": "read_file", "description": "Reads a file",
                    "parameters": {"type": "object", "properties": {"path": {"type": "string"}}},
                    "strict": false,
                }],
                "tool_choice": "auto",
                "reasoning": {"effort": "high"},
                "store": false,
                "include": ["reasoning.encrypted_content"],
            })
        );
    }

    #[test]
    fn a_compatible_server_gets_the_conservative_core() {
        let config = OpenAiConfig::compatible("http://127.0.0.1:11434/v1", None);
        let body = body(&request(), &config);
        for field in ["reasoning", "store", "include", "max_tokens", "messages"] {
            assert!(body.get(field).is_none(), "{field}");
        }
        assert_eq!(body["max_output_tokens"], 4096);
    }

    #[test]
    fn an_unknown_effort_is_never_sent_and_no_tools_means_no_tool_fields() {
        let mut r = request();
        r.effort = Some("turbo".into());
        r.tools.clear();
        let body = body(&r, &openai());
        assert!(body.get("reasoning").is_none());
        assert!(body.get("tools").is_none() && body.get("tool_choice").is_none());
    }

    #[test]
    fn a_request_extends_the_previous_one_byte_for_byte() {
        let first = request();
        let mut second = first.clone();
        second
            .messages
            .push(json!({"role": "assistant", "content": [
            {"type": "text", "text": "ok"}]}));
        let (a, b) = (body(&first, &openai()), body(&second, &openai()));
        let (a, b) = (
            a["input"].as_array().unwrap(),
            b["input"].as_array().unwrap(),
        );
        assert_eq!(b[..a.len()], a[..]);
        assert_eq!(body(&first, &openai()), body(&first, &openai()));
    }
}
