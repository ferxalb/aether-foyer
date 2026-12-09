//! JSON encoding of agent-turn events (milestone 003). Same rules as [`super::codec`]: every
//! line carries `v`, `at`, `type` and `step`; decoding never guesses, and a known type with a
//! missing or invalid field is reported, not applied. Optional fields may be absent.

use serde_json::{Map, Value, json};

use super::codec::Unsupported;
use super::event::{Event, Origin, StepId};
use super::turn_event::{Authority, Outcome, TurnEvent, Usage};

pub(super) fn encode_turn(event: &TurnEvent) -> Value {
    use TurnEvent as E;
    match event {
        E::ValueChanged {
            call,
            component,
            value,
            ..
        } => json!({"call":call,"component":component,"value":value}),
        E::Submitted {
            text,
            provider,
            model,
            ..
        } => json!({ "text": text, "provider": provider, "model": model }),
        E::ContextAttached {
            kind,
            path,
            text,
            truncated,
            ..
        } => json!({ "kind": kind, "path": path, "text": text, "truncated": truncated }),
        E::ImageAttached {
            sha256,
            media_type,
            bytes,
            width,
            height,
            name,
            ..
        } => json!({
            "sha256": sha256, "media_type": media_type, "bytes": bytes,
            "width": width, "height": height, "name": name,
        }),
        E::ModelRequested {
            request, estimate, ..
        } => json!({ "request": request, "estimate": estimate }),
        E::ModelText {
            request,
            index,
            text,
            ..
        } => json!({ "request": request, "index": index, "text": text }),
        E::ModelCompleted {
            request,
            stop,
            usage,
            message,
            ..
        } => json!({
            "request": request, "stop": stop, "usage": encode_usage(usage), "message": message,
        }),
        E::ModelFailed {
            request,
            kind,
            message,
            partial,
            ..
        } => json!({ "request": request, "kind": kind, "message": message, "partial": partial }),
        E::ToolProposed {
            call,
            request,
            index,
            id,
            name,
            input,
            ..
        } => json!({
            "call": call, "request": request, "index": index, "id": id, "name": name,
            "input": input,
        }),
        E::ToolRejected { call, reason, .. } => json!({ "call": call, "reason": reason }),
        E::ToolApprovalRequested {
            call,
            binding,
            preview,
            ..
        } => json!({ "call": call, "binding": binding, "preview": preview }),
        E::ToolApproved { call, binding, .. } => json!({ "call": call, "binding": binding }),
        E::ToolDeclined { call, .. } => json!({ "call": call }),
        E::ToolStarted {
            call,
            authority,
            command,
            ..
        } => json!({
            "call": call,
            "authority": match authority { Authority::Policy => "policy", Authority::User => "user", Authority::Auto => "auto" },
            "command": command,
        }),
        E::ToolCompleted {
            call, ok, result, ..
        } => json!({ "call": call, "ok": ok, "result": result }),
        E::ToolUnknown { call, reason, .. } => json!({ "call": call, "reason": reason }),
        E::AgentSpawned {
            agent,
            parent,
            depth,
            call,
            task,
            model,
            ..
        } => json!({
            "agent": agent, "parent": parent, "depth": depth, "call": call, "task": task,
            "model": model,
        }),
        E::AgentEnded {
            agent,
            outcome,
            reason,
            result,
            requests,
            calls,
            output_tokens,
            usage,
            ..
        } => json!({
            "agent": agent, "outcome": outcome.name(), "reason": reason, "result": result,
            "requests": requests, "calls": calls, "output_tokens": output_tokens,
            "usage": encode_usage(usage),
        }),
        E::Ended {
            outcome, reason, ..
        } => json!({ "outcome": outcome.name(), "reason": reason }),
    }
}

fn encode_usage(usage: &Usage) -> Value {
    let mut value = json!({
        "input": usage.input, "output": usage.output,
        "cache_read": usage.cache_read, "cache_write": usage.cache_write,
    });
    // Written only when reported, so logs of providers without it stay byte-identical.
    if let Some(reasoning) = usage.reasoning {
        value["reasoning"] = json!(reasoning);
    }
    for (key, tokens) in [
        ("total_input", usage.total_input),
        ("cache_write_30m", usage.cache_write_30m),
        ("cache_write_12h", usage.cache_write_12h),
        ("compaction_input", usage.compaction_input),
        ("compaction_output", usage.compaction_output),
    ] {
        if let Some(tokens) = tokens {
            value[key] = json!(tokens);
        }
    }
    value
}

/// Decodes a turn event of `kind`, or `None` if `kind` is not one.
pub(super) fn decode_turn(
    kind: &str,
    step: StepId,
    map: &Map<String, Value>,
) -> Option<Result<Event, Unsupported>> {
    let known = matches!(
        kind,
        "render.value_changed"
            | "turn.submitted"
            | "context.attached"
            | "image.attached"
            | "model.requested"
            | "model.text"
            | "model.completed"
            | "model.failed"
            | "tool.proposed"
            | "tool.rejected"
            | "tool.approval_requested"
            | "tool.approved"
            | "tool.declined"
            | "tool.started"
            | "tool.completed"
            | "tool.unknown"
            | "agent.spawned"
            | "agent.ended"
            | "turn.ended"
    );
    known.then(|| decode_known(kind, step, &Fields(map)).map(Event::Turn))
}

struct Fields<'a>(&'a Map<String, Value>);

impl Fields<'_> {
    fn str(&self, key: &'static str) -> Result<String, Unsupported> {
        self.0
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or(Unsupported::InvalidFields(key))
    }

    fn u32(&self, key: &'static str) -> Result<u32, Unsupported> {
        self.0
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0 || key == "index")
            .ok_or(Unsupported::InvalidFields(key))
    }

    /// Like [`Self::u32`], but zero is allowed.
    fn count(&self, key: &'static str) -> Result<u32, Unsupported> {
        self.0
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Unsupported::InvalidFields(key))
    }

    fn bool(&self, key: &'static str) -> Result<bool, Unsupported> {
        self.0
            .get(key)
            .and_then(Value::as_bool)
            .ok_or(Unsupported::InvalidFields(key))
    }

    fn value(&self, key: &'static str) -> Result<Value, Unsupported> {
        self.0
            .get(key)
            .cloned()
            .ok_or(Unsupported::InvalidFields(key))
    }

    fn usage(&self) -> Usage {
        let get = |key| {
            self.0
                .get("usage")
                .and_then(|u| u.get(key))
                .and_then(Value::as_u64)
        };
        Usage {
            input: get("input"),
            output: get("output"),
            cache_read: get("cache_read"),
            cache_write: get("cache_write"),
            total_input: get("total_input"),
            cache_write_30m: get("cache_write_30m"),
            cache_write_12h: get("cache_write_12h"),
            reasoning: get("reasoning"),
            compaction_input: get("compaction_input"),
            compaction_output: get("compaction_output"),
        }
    }
}

fn decode_known(kind: &str, step: StepId, f: &Fields) -> Result<TurnEvent, Unsupported> {
    use TurnEvent as E;
    Ok(match kind {
        "render.value_changed" => E::ValueChanged {
            step,
            call: f.u32("call")?,
            component: f.str("component")?,
            value: f
                .0
                .get("value")
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
                .ok_or(Unsupported::InvalidFields("value"))?,
        },
        "turn.submitted" => E::Submitted {
            step,
            text: f.str("text")?,
            provider: f.str("provider")?,
            model: f.str("model")?,
        },
        "context.attached" => E::ContextAttached {
            step,
            kind: f.str("kind")?,
            path: f.str("path")?,
            text: f.str("text")?,
            truncated: f.bool("truncated").unwrap_or(false),
        },
        "image.attached" => {
            let sha256 = f.str("sha256")?;
            let media_type = f.str("media_type")?;
            let valid = crate::work::image::is_sha256(&sha256)
                && crate::work::image::Format::from_media_type(&media_type).is_some();
            if !valid {
                return Err(Unsupported::InvalidFields("sha256 or media_type"));
            }
            E::ImageAttached {
                step,
                sha256,
                media_type,
                bytes: f
                    .value("bytes")?
                    .as_u64()
                    .ok_or(Unsupported::InvalidFields("bytes"))?,
                width: f.u32("width")?,
                height: f.u32("height")?,
                name: f.str("name")?,
            }
        }
        "model.requested" => E::ModelRequested {
            step,
            request: f.u32("request")?,
            estimate: f.0.get("estimate").and_then(Value::as_u64).unwrap_or(0),
        },
        "model.text" => E::ModelText {
            step,
            request: f.u32("request")?,
            index: f.u32("index")?,
            text: f.str("text")?,
        },
        "model.completed" => E::ModelCompleted {
            step,
            request: f.u32("request")?,
            stop: f.str("stop")?,
            usage: f.usage(),
            message: f.value("message")?,
        },
        "model.failed" => E::ModelFailed {
            step,
            request: f.u32("request")?,
            kind: f.str("kind")?,
            message: f.str("message")?,
            partial: f.bool("partial").unwrap_or(false),
        },
        "tool.proposed" => E::ToolProposed {
            step,
            call: f.u32("call")?,
            request: f.u32("request")?,
            index: f.u32("index")?,
            id: f.str("id")?,
            name: f.str("name")?,
            input: f.value("input")?,
        },
        "tool.rejected" => E::ToolRejected {
            step,
            call: f.u32("call")?,
            reason: f.str("reason")?,
        },
        "tool.approval_requested" => E::ToolApprovalRequested {
            step,
            call: f.u32("call")?,
            binding: f.str("binding")?,
            preview: f.str("preview").unwrap_or_default(),
        },
        "tool.approved" => E::ToolApproved {
            step,
            call: f.u32("call")?,
            binding: f.str("binding")?,
        },
        "tool.declined" => E::ToolDeclined {
            step,
            call: f.u32("call")?,
        },
        "tool.started" => E::ToolStarted {
            step,
            call: f.u32("call")?,
            authority: match f.str("authority")?.as_str() {
                "policy" => Authority::Policy,
                "user" => Authority::User,
                "auto" => Authority::Auto,
                _ => return Err(Unsupported::InvalidFields("authority")),
            },
            command: match f.0.get("command") {
                None | Some(Value::Null) => None,
                Some(_) => Some(f.u32("command")?),
            },
        },
        "tool.completed" => E::ToolCompleted {
            step,
            call: f.u32("call")?,
            ok: f.bool("ok")?,
            result: f.str("result")?,
        },
        "tool.unknown" => E::ToolUnknown {
            step,
            call: f.u32("call")?,
            reason: f.str("reason")?,
        },
        "agent.spawned" => E::AgentSpawned {
            step,
            agent: f.u32("agent")?,
            parent: f.count("parent")?,
            depth: f.u32("depth")?,
            call: f.u32("call")?,
            task: f.str("task")?,
            model: f.str("model").unwrap_or_default(),
        },
        "agent.ended" => E::AgentEnded {
            step,
            agent: f.u32("agent")?,
            outcome: Outcome::from_name(&f.str("outcome")?)
                .ok_or(Unsupported::InvalidFields("outcome"))?,
            reason: f.str("reason").unwrap_or_default(),
            result: f.str("result").unwrap_or_default(),
            requests: f.count("requests")?,
            calls: f.count("calls")?,
            output_tokens: f
                .0
                .get("output_tokens")
                .and_then(Value::as_u64)
                .ok_or(Unsupported::InvalidFields("output_tokens"))?,
            usage: f.usage(),
        },
        _ => E::Ended {
            step,
            outcome: Outcome::from_name(&f.str("outcome")?)
                .ok_or(Unsupported::InvalidFields("outcome"))?,
            reason: f.str("reason").unwrap_or_default(),
        },
    })
}

/// `origin` with its optional agent link: `"agent"` with `turn` and `call`.
pub(super) fn encode_origin(origin: Origin, fields: &mut Value) {
    match origin {
        Origin::User => fields["origin"] = "user".into(),
        Origin::Agent { turn, call } => {
            fields["origin"] = "agent".into();
            fields["turn"] = turn.into();
            fields["call"] = call.into();
        }
    }
}

pub(super) fn decode_origin(map: &Map<String, Value>) -> Result<Origin, Unsupported> {
    let f = Fields(map);
    match map.get("origin").and_then(Value::as_str) {
        Some("user") => Ok(Origin::User),
        Some("agent") => Ok(Origin::Agent {
            turn: f.u32("turn")?,
            call: f.u32("call")?,
        }),
        _ => Err(Unsupported::InvalidFields("origin")),
    }
}
