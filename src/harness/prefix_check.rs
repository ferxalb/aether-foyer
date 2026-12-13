//! A stand-in for the provider's preserved-thinking check, for tests only.
//!
//! Every response carries a thinking block whose signature records the conversation before it
//! (system prompt, the tools as a set, every earlier message and earlier blocks of the same
//! message, thinking blocks excluded) and the signature of the thinking block before it. A
//! request that replays a block whose conversation changed, or that removes a block from the
//! middle of the chain, is refused like an enforced account refuses it: an invalid request
//! before any output. Removing a leading run of blocks is accepted. This models the documented
//! rule; it is not the provider's implementation and says nothing about live behavior.
//!
//! A block is also bound to the model that produced it: another model refuses it, and the chain
//! of removed blocks is kept per model (blocks of another model are not part of it).

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use serde_json::{Value, json};

use super::provider::{Cancel, ErrorKind, ModelRequest, Provider, ProviderError, StreamEvent};
use super::scripted::{Reply, Scripted};

pub struct PrefixChecked {
    inner: Scripted,
    /// Per request: the thinking blocks it replayed, or why it was refused.
    pub log: Mutex<Vec<Result<usize, String>>>,
}

impl PrefixChecked {
    pub fn new(replies: Vec<Reply>) -> Self {
        Self {
            inner: Scripted::new(replies),
            log: Mutex::new(Vec::new()),
        }
    }

    /// Every request received, in order.
    pub fn requests(&self) -> Vec<ModelRequest> {
        self.inner.requests()
    }

    pub fn verdicts(&self) -> Vec<Result<usize, String>> {
        self.log.lock().unwrap().clone()
    }
}

fn is_thinking(block: &Value) -> bool {
    matches!(
        block["type"].as_str(),
        Some("thinking" | "redacted_thinking")
    )
}

fn visible(blocks: &[Value]) -> Vec<Value> {
    blocks.iter().filter(|b| !is_thinking(b)).cloned().collect()
}

/// The conversation a block at `messages[..i]` + `partial` is bound to.
fn digest(request: &ModelRequest, messages: &[Value], partial: &[Value]) -> String {
    let mut tools: Vec<String> = request
        .tools
        .iter()
        .map(|t| format!("{}\u{1}{}\u{1}{}", t.name, t.description, t.schema))
        .collect();
    tools.sort();
    let messages: Vec<Value> = messages
        .iter()
        .map(|m| {
            let content = m["content"].as_array().map_or_else(Vec::new, |c| visible(c));
            json!({"role": m["role"], "content": content})
        })
        .collect();
    let mut h = DefaultHasher::new();
    request.system.hash(&mut h);
    request.model.hash(&mut h);
    tools.hash(&mut h);
    json!([messages, visible(partial)]).to_string().hash(&mut h);
    format!("{:016x}", h.finish())
}

/// The check: `Ok(blocks replayed)` or the refusal.
pub fn check(request: &ModelRequest) -> Result<usize, String> {
    let mut previous: HashMap<&str, &str> = HashMap::new();
    let mut replayed = 0;
    for (i, message) in request.messages.iter().enumerate() {
        let Some(content) = message["content"].as_array() else {
            continue;
        };
        for (c, block) in content.iter().enumerate().filter(|(_, b)| is_thinking(b)) {
            let signature = block["signature"].as_str().unwrap_or_default();
            let (model, signed) = signature.split_once('#').unwrap_or(("", signature));
            let (bound, before) = signed.split_once('|').unwrap_or((signed, ""));
            if bound != digest(request, &request.messages[..i], &content[..c]) {
                return Err(format!(
                    "messages.{i}.content.{c}: Invalid `signature` in `thinking` block. \
                     The block is bound to a different conversation."
                ));
            }
            if previous.get(model).is_some_and(|p| *p != before) {
                return Err(format!(
                    "messages.{i}.content.{c}: a thinking block before it was removed."
                ));
            }
            previous.insert(model, signed);
            replayed += 1;
        }
    }
    Ok(replayed)
}

/// The signature of a block produced for `request` (it opens the response).
fn sign(request: &ModelRequest) -> String {
    let own = format!("{}#", request.model);
    let last = request
        .messages
        .iter()
        .filter_map(|m| m["content"].as_array())
        .flatten()
        .filter(|b| is_thinking(b))
        .filter_map(|b| b["signature"].as_str())
        .filter_map(|s| s.strip_prefix(own.as_str()))
        .next_back()
        .unwrap_or("-");
    format!("{own}{}|{last}", digest(request, &request.messages, &[]))
}

impl Provider for PrefixChecked {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        let verdict = check(request);
        self.log.lock().unwrap().push(verdict.clone());
        if let Err(why) = verdict {
            return out(StreamEvent::Failed(ProviderError::new(
                ErrorKind::InvalidRequest,
                why,
            )));
        }
        let thinking = json!({"type": "thinking", "thinking": "", "signature": sign(request)});
        self.inner.stream(request, cancel, &mut |event| {
            out(match event {
                StreamEvent::Text { index, text } => StreamEvent::Text {
                    index: index + 1,
                    text,
                },
                StreamEvent::ToolCall(mut call) => {
                    call.index += 1;
                    StreamEvent::ToolCall(call)
                }
                StreamEvent::Completed(mut done) => {
                    if let Some(content) = done.message["content"].as_array_mut() {
                        content.insert(0, thinking.clone());
                    }
                    StreamEvent::Completed(done)
                }
                other => other,
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::provider::ToolSpec;

    fn request(messages: Vec<Value>) -> ModelRequest {
        ModelRequest {
            model: "fixture".into(),
            effort: None,
            system: "system".into(),
            tools: vec![ToolSpec {
                name: "read_file",
                description: "Read",
                schema: json!({"type": "object"}),
            }],
            messages,
            max_tokens: 100,
        }
    }

    fn user(t: &str) -> Value {
        json!({"role": "user", "content": [{"type": "text", "text": t}]})
    }

    /// An assistant reply to `messages`, as the stand-in would produce it.
    fn reply(messages: &[Value], t: &str) -> Value {
        let thinking = json!({"type": "thinking", "thinking": "", "signature": sign(&request(messages.to_vec()))});
        json!({"role": "assistant", "content": [thinking, {"type": "text", "text": t}]})
    }

    fn strip(message: &Value) -> Value {
        json!({"role": message["role"], "content": visible(message["content"].as_array().unwrap())})
    }

    #[test]
    fn edits_before_a_block_are_refused_and_leading_removals_are_not() {
        let mut m = vec![user("one")];
        m.push(reply(&m, "a"));
        m.push(user("two"));
        m.push(reply(&m, "b"));
        m.push(user("three"));
        assert_eq!(check(&request(m.clone())), Ok(2), "append-only history");

        let dropped_first_turn = m[2..].to_vec();
        let err = check(&request(dropped_first_turn.clone())).unwrap_err();
        assert!(err.contains("bound to a different conversation"), "{err}");

        let mut noted = vec![user("[2 earlier turns not included]")];
        noted.extend(dropped_first_turn);
        assert!(check(&request(noted)).is_err(), "a note at the front is an edit too");

        let mut leading = m.clone();
        leading[1] = strip(&leading[1]);
        assert_eq!(check(&request(leading)), Ok(1), "a leading run may go");

        let mut middle = m.clone();
        middle.push(reply(&m, "c"));
        middle[3] = strip(&middle[3]);
        let err = check(&request(middle)).unwrap_err();
        assert!(err.contains("removed"), "{err}");

        let mut tools = request(m.clone());
        tools.system = "changed".into();
        assert!(check(&tools).is_err(), "a changed system prompt");
    }
}
