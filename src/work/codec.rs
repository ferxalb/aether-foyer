//! JSON Lines encoding of the event contract and of the session header line.
//!
//! Decoding never guesses: a line is a known event of a supported version, the session header,
//! or [`Unsupported`] with the reason. Unsupported lines are never applied and never rewritten,
//! so a newer Foyer can still read what an older one could not.

use serde_json::{Map, Value, json};

use super::event::{EVENT_VERSION, Event, ExitFacts, Interruption, Origin, StepId, Stream};
use super::ids::{ProjectUid, SessionId};
use super::session::ProjectRef;

/// The first line of a stored session.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionHeader {
    pub id: SessionId,
    pub created_ms: u64,
    pub project: ProjectRef,
}

#[derive(Debug, PartialEq)]
pub enum Decoded {
    Header(SessionHeader),
    Event { at: u64, event: Event },
    Unsupported(Unsupported),
}

/// Why a record is not applied. The record itself stays on disk unchanged.
#[derive(Clone, Debug, PartialEq)]
pub enum Unsupported {
    /// Not a JSON object, or no version: a damaged or partially written line.
    Malformed,
    /// Written by a newer event contract.
    NewerVersion(u64),
    /// A record type this version does not know (added by a newer build within v1).
    UnknownType(String),
    /// A known type with a missing or invalid field.
    InvalidFields(&'static str),
}

pub fn encode_header(header: &SessionHeader, title: Option<&str>) -> Value {
    let mut value = json!({
        "v": EVENT_VERSION,
        "type": "session",
        "session": header.id.hex(),
        "created": header.created_ms,
        "project": {
            "id": header.project.uid.as_str(),
            "name": header.project.name,
            "path": header.project.path,
        },
    });
    if let Some(title) = title {
        value["title"] = title.into();
    }
    value
}

/// One JSON object per event: `{"v", "at", "type", "step", ...fields}`.
pub fn encode(event: &Event, at_ms: u64) -> Value {
    let mut value = json!({
        "v": EVENT_VERSION,
        "at": at_ms,
        "type": event.kind(),
        "step": event.step(),
    });
    let fields = match event {
        Event::InstructionRecorded { text, .. } => json!({ "text": text, "provider": null }),
        Event::CommandStarted {
            line,
            cwd,
            environment,
            origin,
            pid,
            ..
        } => {
            let mut fields = json!({
                "line": line, "cwd": cwd, "environment": environment, "pid": pid,
            });
            super::codec_turn::encode_origin(*origin, &mut fields);
            fields
        }
        Event::CommandSpawnFailed {
            line,
            cwd,
            environment,
            origin,
            error,
            ..
        } => {
            let mut fields = json!({
                "line": line, "cwd": cwd, "environment": environment, "error": error,
            });
            super::codec_turn::encode_origin(*origin, &mut fields);
            fields
        }
        Event::Output { stream, text, .. } => json!({
            "stream": match stream { Stream::Stdout => "stdout", Stream::Stderr => "stderr" },
            "text": text,
        }),
        Event::OutputElided { bytes, .. } => json!({ "bytes": bytes }),
        Event::CancelRequested { .. } => json!({}),
        Event::CommandExited { exit, .. } => {
            let mut fields = json!({ "code": exit.code, "signal": exit.signal });
            if exit.forced {
                fields["forced"] = true.into();
            }
            if exit.lingering {
                fields["lingering"] = true.into();
            }
            fields
        }
        Event::CommandInterrupted { reason, .. } => json!({ "reason": reason.name() }),
        Event::Turn(turn) => super::codec_turn::encode_turn(turn),
    };
    if let (Value::Object(target), Value::Object(extra)) = (&mut value, fields) {
        target.extend(extra);
    }
    // Saved history never holds recognizable secrets (see `redact`).
    super::redact::value(&mut value);
    value
}

pub fn decode(line: &str) -> Decoded {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(line) else {
        return Decoded::Unsupported(Unsupported::Malformed);
    };
    let Some(version) = map.get("v").and_then(Value::as_u64) else {
        return Decoded::Unsupported(Unsupported::Malformed);
    };
    if version > u64::from(EVENT_VERSION) || version == 0 {
        return Decoded::Unsupported(Unsupported::NewerVersion(version));
    }
    let kind = map.get("type").and_then(Value::as_str).unwrap_or_default();
    let result = if kind == "session" {
        decode_header(&map).map(Decoded::Header)
    } else {
        decode_event(kind, &map)
    };
    result.unwrap_or_else(Decoded::Unsupported)
}

fn decode_header(map: &Map<String, Value>) -> Result<SessionHeader, Unsupported> {
    let bad = Unsupported::InvalidFields;
    let id = str_field(map, "session")
        .and_then(SessionId::parse)
        .ok_or(bad("session"))?;
    let created_ms = map
        .get("created")
        .and_then(Value::as_u64)
        .ok_or(bad("created"))?;
    let project = map
        .get("project")
        .and_then(Value::as_object)
        .ok_or(bad("project"))?;
    let uid = str_field(project, "id")
        .and_then(ProjectUid::parse)
        .ok_or(bad("project.id"))?;
    let project = ProjectRef {
        uid,
        name: str_field(project, "name").unwrap_or_default().to_string(),
        path: str_field(project, "path").map(str::to_string),
    };
    Ok(SessionHeader {
        id,
        created_ms,
        project,
    })
}

fn decode_event(kind: &str, map: &Map<String, Value>) -> Result<Decoded, Unsupported> {
    let bad = Unsupported::InvalidFields;
    let at = map.get("at").and_then(Value::as_u64).ok_or(bad("at"))?;
    let step = map
        .get("step")
        .and_then(Value::as_u64)
        .and_then(|s| StepId::try_from(s).ok())
        .ok_or(bad("step"))?;
    let text = |key: &'static str| str_field(map, key).map(str::to_string).ok_or(bad(key));
    let event = match kind {
        "instruction.recorded" => Event::InstructionRecorded {
            step,
            text: text("text")?,
        },
        "command.started" => Event::CommandStarted {
            step,
            line: text("line")?,
            cwd: text("cwd")?,
            environment: text("environment")?,
            origin: origin(map)?,
            pid: map
                .get("pid")
                .and_then(Value::as_u64)
                .and_then(|p| u32::try_from(p).ok())
                .ok_or(bad("pid"))?,
        },
        "command.spawn_failed" => Event::CommandSpawnFailed {
            step,
            line: text("line")?,
            cwd: text("cwd")?,
            environment: text("environment")?,
            origin: origin(map)?,
            error: text("error")?,
        },
        "output" => Event::Output {
            step,
            stream: match str_field(map, "stream") {
                Some("stdout") => Stream::Stdout,
                Some("stderr") => Stream::Stderr,
                _ => return Err(bad("stream")),
            },
            text: text("text")?,
        },
        "output.elided" => Event::OutputElided {
            step,
            bytes: map
                .get("bytes")
                .and_then(Value::as_u64)
                .ok_or(bad("bytes"))?,
        },
        "cancel.requested" => Event::CancelRequested { step },
        "command.exited" => Event::CommandExited {
            step,
            exit: exit_facts(map)?,
        },
        "command.interrupted" => Event::CommandInterrupted {
            step,
            reason: str_field(map, "reason")
                .and_then(Interruption::from_name)
                .ok_or(bad("reason"))?,
        },
        other => {
            return match super::codec_turn::decode_turn(other, step, map) {
                Some(Ok(event)) => Ok(Decoded::Event { at, event }),
                Some(Err(e)) => Err(e),
                None => Err(Unsupported::UnknownType(other.to_string())),
            };
        }
    };
    Ok(Decoded::Event { at, event })
}

fn exit_facts(map: &Map<String, Value>) -> Result<ExitFacts, Unsupported> {
    let int = |key: &'static str| match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .map(Some)
            .ok_or(Unsupported::InvalidFields(key)),
    };
    Ok(ExitFacts {
        code: int("code")?,
        signal: int("signal")?,
        forced: map.get("forced").and_then(Value::as_bool).unwrap_or(false),
        lingering: map
            .get("lingering")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn origin(map: &Map<String, Value>) -> Result<Origin, Unsupported> {
    super::codec_turn::decode_origin(map)
}

fn str_field<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key).and_then(Value::as_str)
}

#[cfg(test)]
#[path = "codec_tests.rs"]
mod tests;
