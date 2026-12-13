//! The coordination tools of an agent tree (cut 005.4.2): bounded messages between agents, a
//! task board with owners and dependencies, shared evidence, and structured proposals of edits
//! and commands. They exist only inside a tree; a turn without agents rejects them.
//!
//! Everything an agent writes through them is data for the others: it carries no authority.
//! Nothing here changes a file or runs a command. A proposal is applied only by the turn's own
//! agent, through the ordinary edit and command approval (see `agents::coordinate`).
//!
//! This file holds the validated input of each tool and its limits; the schemas are in
//! `coord_specs`.

use serde_json::{Map, Value};

/// The names of the coordination tools.
pub const NAMES: [&str; 6] = [
    "agent_message",
    "agent_inbox",
    "agent_tasks",
    "agent_evidence",
    "agent_propose",
    "agent_proposals",
];

/// Bytes in one message, claim, result or note. Longer input is refused, never cut.
pub const MAX_MESSAGE_BYTES: usize = 2048;
/// Unread messages one agent may have waiting.
pub const MAX_INBOX: usize = 8;
/// Messages over the tree's life.
pub const MAX_MESSAGES: u32 = 64;
pub const MAX_TASKS: usize = 32;
pub const MAX_TITLE: usize = 200;
/// Dependencies one task may have, and entries in any id list.
pub const MAX_DEPS: usize = 8;
pub const MAX_EVIDENCE: usize = 32;
/// Lines one piece of evidence may cite.
pub const MAX_CITED_LINES: u32 = 200;
pub const MAX_QUOTE: usize = 400;
pub const MAX_PROPOSALS: usize = 16;
/// Bytes of `old_text` or `new_text` in one edit proposal.
pub const MAX_EDIT_BYTES: usize = 16 * 1024;
pub const MAX_COMMAND: usize = 2048;

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Message { to: String, text: String },
    Inbox,
    Tasks(TaskOp),
    Evidence(EvidenceOp),
    Propose(Submit),
    Proposals(ProposalOp),
}

#[derive(Clone, Debug, PartialEq)]
pub enum TaskOp {
    Add {
        title: String,
        after: Vec<String>,
    },
    Depend {
        task: String,
        on: String,
    },
    Claim {
        task: String,
    },
    Complete {
        task: String,
        result: String,
    },
    /// Root only: confirm a reported task against an applied, successful proposal.
    Verify {
        task: String,
        proof: String,
    },
    List,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EvidenceOp {
    Post {
        path: String,
        start: u32,
        end: u32,
        claim: String,
        quote: Option<String>,
    },
    List,
}

/// What a descendant proposes. Proposing changes nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Submit {
    Edit {
        path: String,
        old_text: String,
        new_text: String,
        note: String,
    },
    Command {
        command: String,
        timeout_secs: u32,
        after: Vec<String>,
        note: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProposalOp {
    List,
    Show { id: String },
    Reject { id: String, reason: String },
    Apply { id: String },
}

impl Op {
    /// The project paths this call names (each must resolve inside the project).
    pub fn paths(&self) -> Vec<&str> {
        match self {
            Self::Evidence(EvidenceOp::Post { path, .. })
            | Self::Propose(Submit::Edit { path, .. }) => vec![path],
            _ => Vec::new(),
        }
    }

    /// Whether only the turn's own agent may make this call.
    pub fn root_only(&self) -> bool {
        matches!(
            self,
            Self::Proposals(ProposalOp::Apply { .. } | ProposalOp::Reject { .. })
                | Self::Tasks(TaskOp::Verify { .. })
        )
    }

    /// Whether only a descendant may make this call (the turn's own agent edits directly).
    pub fn descendant_only(&self) -> bool {
        matches!(self, Self::Propose(_))
    }
}

struct In<'a> {
    tool: &'a str,
    map: &'a Map<String, Value>,
}

impl In<'_> {
    fn only(&self, allowed: &[&str]) -> Result<(), String> {
        match self.map.keys().find(|k| !allowed.contains(&k.as_str())) {
            Some(k) => Err(format!("{}: unknown field `{k}`", self.tool)),
            None => Ok(()),
        }
    }

    fn raw(&self, key: &str, max: usize) -> Result<String, String> {
        match self.map.get(key) {
            Some(Value::String(s)) if s.len() <= max => Ok(s.clone()),
            Some(Value::String(_)) => Err(format!(
                "{}: `{key}` is over {max} bytes; shorten it",
                self.tool
            )),
            Some(_) => Err(format!("{}: `{key}` must be a string", self.tool)),
            None => Err(format!("{}: `{key}` is required", self.tool)),
        }
    }

    fn text(&self, key: &str, max: usize) -> Result<String, String> {
        let s = self.raw(key, max)?;
        if s.trim().is_empty() || s.contains('\0') {
            return Err(format!("{}: `{key}` must not be empty", self.tool));
        }
        Ok(s)
    }

    fn optional(&self, key: &str, max: usize) -> Result<Option<String>, String> {
        if self.map.contains_key(key) {
            self.text(key, max).map(Some)
        } else {
            Ok(None)
        }
    }

    fn int(&self, key: &str, default: Option<u32>, range: (u32, u32)) -> Result<u32, String> {
        let value = match (self.map.get(key), default) {
            (None, Some(d)) => return Ok(d),
            (None, None) => return Err(format!("{}: `{key}` is required", self.tool)),
            (Some(v), _) => v.as_u64().and_then(|n| u32::try_from(n).ok()),
        };
        value
            .filter(|n| (range.0..=range.1).contains(n))
            .ok_or_else(|| {
                format!(
                    "{}: `{key}` must be an integer from {} to {}",
                    self.tool, range.0, range.1
                )
            })
    }

    fn list(&self, key: &str) -> Result<Vec<String>, String> {
        let bad = || {
            format!(
                "{}: `{key}` must be a list of up to {MAX_DEPS} ids",
                self.tool
            )
        };
        match self.map.get(key) {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) if items.len() <= MAX_DEPS => items
                .iter()
                .map(|v| v.as_str().filter(|s| s.len() <= 16).map(str::to_string))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(bad),
            Some(_) => Err(bad()),
        }
    }
}

/// `None` when `tool` is not a coordination tool.
pub fn parse(tool: &str, input: &Value) -> Option<Result<Op, String>> {
    NAMES.contains(&tool).then(|| parse_known(tool, input))
}

fn parse_known(tool: &str, input: &Value) -> Result<Op, String> {
    let Value::Object(map) = input else {
        return Err(format!("{tool}: the input must be a JSON object"));
    };
    let i = In { tool, map };
    match tool {
        "agent_message" => {
            i.only(&["to", "text"])?;
            Ok(Op::Message {
                to: i.text("to", 16)?,
                text: i.text("text", MAX_MESSAGE_BYTES)?,
            })
        }
        "agent_inbox" => {
            i.only(&[])?;
            Ok(Op::Inbox)
        }
        "agent_tasks" => tasks(&i).map(Op::Tasks),
        "agent_evidence" => evidence(&i).map(Op::Evidence),
        "agent_propose" => submit(&i).map(Op::Propose),
        _ => proposals(&i).map(Op::Proposals),
    }
}

fn unknown(tool: &str, action: &str, known: &str) -> String {
    format!("{tool}: unknown action `{action}` ({known})")
}

fn tasks(i: &In) -> Result<TaskOp, String> {
    let action = i.text("action", 16)?;
    Ok(match action.as_str() {
        "add" => {
            i.only(&["action", "title", "after"])?;
            TaskOp::Add {
                title: i.text("title", MAX_TITLE)?,
                after: i.list("after")?,
            }
        }
        "depend" => {
            i.only(&["action", "task", "on"])?;
            TaskOp::Depend {
                task: i.text("task", 16)?,
                on: i.text("on", 16)?,
            }
        }
        "claim" => {
            i.only(&["action", "task"])?;
            TaskOp::Claim {
                task: i.text("task", 16)?,
            }
        }
        "complete" => {
            i.only(&["action", "task", "result"])?;
            TaskOp::Complete {
                task: i.text("task", 16)?,
                result: i.text("result", MAX_MESSAGE_BYTES)?,
            }
        }
        "verify" => {
            i.only(&["action", "task", "proof"])?;
            TaskOp::Verify {
                task: i.text("task", 16)?,
                proof: i.text("proof", 16)?,
            }
        }
        "list" => {
            i.only(&["action"])?;
            TaskOp::List
        }
        other => {
            return Err(unknown(
                i.tool,
                other,
                "add, depend, claim, complete, verify, list",
            ));
        }
    })
}

fn evidence(i: &In) -> Result<EvidenceOp, String> {
    let action = i.text("action", 16)?;
    Ok(match action.as_str() {
        "post" => {
            i.only(&["action", "path", "start", "end", "claim", "quote"])?;
            let start = i.int("start", None, (1, u32::MAX))?;
            let end = i.int("end", Some(start), (start, u32::MAX))?;
            if end - start + 1 > MAX_CITED_LINES {
                return Err(format!("{}: cite at most {MAX_CITED_LINES} lines", i.tool));
            }
            EvidenceOp::Post {
                path: i.text("path", 1024)?,
                start,
                end,
                claim: i.text("claim", MAX_MESSAGE_BYTES)?,
                quote: i.optional("quote", MAX_QUOTE)?,
            }
        }
        "list" => {
            i.only(&["action"])?;
            EvidenceOp::List
        }
        other => return Err(unknown(i.tool, other, "post, list")),
    })
}

fn submit(i: &In) -> Result<Submit, String> {
    let kind = i.text("kind", 16)?;
    let note = |i: &In| Ok::<_, String>(i.optional("note", MAX_QUOTE)?.unwrap_or_default());
    Ok(match kind.as_str() {
        "edit" => {
            i.only(&["kind", "path", "old_text", "new_text", "note"])?;
            Submit::Edit {
                path: i.text("path", 1024)?,
                old_text: i.raw("old_text", MAX_EDIT_BYTES)?,
                new_text: i.raw("new_text", MAX_EDIT_BYTES)?,
                note: note(i)?,
            }
        }
        "command" => {
            i.only(&["kind", "command", "timeout_secs", "after", "note"])?;
            Submit::Command {
                command: i.text("command", MAX_COMMAND)?,
                timeout_secs: i.int("timeout_secs", Some(120), (1, 600))?,
                after: i.list("after")?,
                note: note(i)?,
            }
        }
        other => return Err(unknown(i.tool, other, "edit, command")),
    })
}

fn proposals(i: &In) -> Result<ProposalOp, String> {
    let action = i.text("action", 16)?;
    Ok(match action.as_str() {
        "list" => {
            i.only(&["action"])?;
            ProposalOp::List
        }
        "show" => {
            i.only(&["action", "proposal"])?;
            ProposalOp::Show {
                id: i.text("proposal", 16)?,
            }
        }
        "reject" => {
            i.only(&["action", "proposal", "reason"])?;
            ProposalOp::Reject {
                id: i.text("proposal", 16)?,
                reason: i.text("reason", MAX_QUOTE)?,
            }
        }
        "apply" => {
            i.only(&["action", "proposal"])?;
            ProposalOp::Apply {
                id: i.text("proposal", 16)?,
            }
        }
        other => return Err(unknown(i.tool, other, "list, show, reject, apply")),
    })
}

pub use super::coord_specs::specs;
