//! Structured proposals from descendants. A proposal changes nothing: it records the exact
//! replacement (checked against the file as it was) or the exact command, who made it and what it
//! assumed. Only the turn's own agent can apply one, through the ordinary approval, and only
//! while its assumptions still hold:
//!
//! * an edit assumed the file's fingerprint; any other change to the file makes it stale, so of
//!   two proposals on one file at most one can ever be applied;
//! * a command assumed the project as it was, plus the proposals listed in its `after`; applying
//!   anything else first makes it stale.
//!
//! What was applied is learned from the outcome of the root's own call ([`Book::settle`]), so
//! mutations are serialized by that turn's loop and recorded in its journal.

use std::collections::HashMap;

use crate::harness::agents::{AgentId, name};
use crate::harness::tools::bounded;
use crate::harness::tools::coord::MAX_PROPOSALS;
use crate::harness::tools::edit::PreparedEdit;
use crate::work::turn::CallState;

#[derive(Debug)]
pub enum Body {
    Edit {
        path: String,
        old_text: String,
        new_text: String,
        /// The file's fingerprint when proposed (`None`: it did not exist).
        base: Option<String>,
        diff: String,
    },
    Command {
        command: String,
        timeout_secs: u32,
        after: Vec<u32>,
        /// How many proposals had been applied when this was made.
        seen: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Pending,
    Applied,
    Declined,
    /// Started, but its outcome was not recorded: it may have partly run.
    Unknown,
    Rejected(String),
}

impl Status {
    fn label(&self) -> String {
        match self {
            Self::Pending => "pending".into(),
            Self::Applied => "applied".into(),
            Self::Declined => "declined by the user".into(),
            Self::Unknown => "outcome unknown".into(),
            Self::Rejected(why) => format!("rejected ({why})"),
        }
    }
}

#[derive(Debug)]
pub struct Proposal {
    pub id: u32,
    pub author: AgentId,
    pub note: String,
    pub body: Body,
    pub status: Status,
    /// It ran and succeeded (an edit written, a command that exited 0), as the root's record shows.
    pub succeeded: bool,
}

/// The current fingerprint of each file named by a pending edit, read outside the tree's lock.
pub type Prints = HashMap<String, Result<Option<String>, String>>;

#[derive(Default)]
pub struct Book {
    items: Vec<Proposal>,
    /// Proposals applied, in order.
    applied: Vec<u32>,
}

impl Book {
    fn room(&self) -> Result<(), String> {
        if self.items.len() >= MAX_PROPOSALS {
            return Err(format!("the tree holds at most {MAX_PROPOSALS} proposals"));
        }
        Ok(())
    }

    pub fn get(&self, id: u32) -> Result<&Proposal, String> {
        (id as usize)
            .checked_sub(1)
            .and_then(|i| self.items.get(i))
            .ok_or_else(|| format!("There is no proposal p{id}."))
    }

    fn get_mut(&mut self, id: u32) -> Result<&mut Proposal, String> {
        (id as usize)
            .checked_sub(1)
            .and_then(|i| self.items.get_mut(i))
            .ok_or_else(|| format!("There is no proposal p{id}."))
    }

    fn push(&mut self, author: AgentId, note: &str, body: Body) -> u32 {
        let id = self.items.len() as u32 + 1;
        self.items.push(Proposal {
            id,
            author,
            note: note.into(),
            body,
            status: Status::Pending,
            succeeded: false,
        });
        id
    }

    /// Records an edit prepared against the file as it is now. Returns its id and the pending
    /// proposals on the same file, of which at most one can be applied.
    pub fn submit_edit(
        &mut self,
        author: AgentId,
        note: &str,
        edit: &PreparedEdit,
        (old, new): (&str, &str),
    ) -> Result<(u32, Vec<u32>), String> {
        self.room()?;
        let mut clash = Vec::new();
        for p in self.items.iter().filter(|p| p.status == Status::Pending) {
            if let Body::Edit {
                path,
                old_text,
                new_text,
                ..
            } = &p.body
                && *path == edit.path
            {
                if old_text == old && new_text == new {
                    return Err(format!("this exact edit is already proposed as p{}", p.id));
                }
                clash.push(p.id);
            }
        }
        let body = Body::Edit {
            path: edit.path.clone(),
            old_text: old.into(),
            new_text: new.into(),
            base: edit.before.clone(),
            diff: edit.diff.clone(),
        };
        Ok((self.push(author, note, body), clash))
    }

    /// Records a command that runs after the proposals in `after` (which must exist and not be
    /// rejected, declined or unknown).
    pub fn submit_command(
        &mut self,
        author: AgentId,
        note: &str,
        (command, timeout_secs): (&str, u32),
        after: &[u32],
    ) -> Result<u32, String> {
        self.room()?;
        for id in after {
            let p = self.get(*id)?;
            if !matches!(p.status, Status::Pending | Status::Applied) {
                return Err(format!(
                    "p{id} is {}; it cannot be waited for",
                    p.status.label()
                ));
            }
        }
        let mut after = after.to_vec();
        after.dedup();
        let body = Body::Command {
            command: command.into(),
            timeout_secs,
            after,
            seen: self.applied.len(),
        };
        Ok(self.push(author, note, body))
    }

    /// Paths of the pending edits (the files whose fingerprints a reader needs).
    pub fn pending_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .items
            .iter()
            .filter(|p| p.status == Status::Pending)
            .filter_map(|p| match &p.body {
                Body::Edit { path, .. } => Some(path.clone()),
                Body::Command { .. } => None,
            })
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    /// Why `p` can no longer be applied, if it cannot.
    fn stale_reason(&self, p: &Proposal, prints: &Prints) -> Option<String> {
        match &p.body {
            Body::Edit { path, base, .. } => match prints.get(path) {
                Some(Ok(now)) if now == base => None,
                Some(Ok(_)) => Some(match self.last_applied_on(path) {
                    Some(by) => format!("p{by} changed {path} after p{} was proposed", p.id),
                    None => format!("{path} changed after p{} was proposed", p.id),
                }),
                Some(Err(why)) => Some(format!("{path} cannot be read ({why})")),
                None => Some(format!("{path} was not checked")),
            },
            Body::Command { after, seen, .. } => self.applied[*seen..]
                .iter()
                .find(|done| !after.contains(done))
                .map(|done| {
                    format!(
                        "p{done} was applied after p{} was proposed and is not in its `after`",
                        p.id
                    )
                }),
        }
    }

    fn last_applied_on(&self, file: &str) -> Option<u32> {
        self.applied.iter().rev().copied().find(|id| {
            matches!(self.get(*id).map(|p| &p.body), Ok(Body::Edit { path, .. }) if path == file)
        })
    }

    /// The proposal `id` if it may be applied now: pending, and not stale.
    pub fn check(&self, id: u32, prints: &Prints) -> Result<&Proposal, String> {
        let p = self.get(id)?;
        if p.status != Status::Pending {
            return Err(format!(
                "p{id} is {}; only a pending proposal can be applied",
                p.status.label()
            ));
        }
        match self.stale_reason(p, prints) {
            Some(why) => Err(format!(
                "p{id} is stale: {why}. It was not applied; ask for a new proposal against the \
                 current state."
            )),
            None => Ok(p),
        }
    }

    /// Learns what became of the root's call that applied `id`.
    pub fn settle(&mut self, id: u32, state: &CallState) {
        let Ok(p) = self.get_mut(id) else { return };
        let command = matches!(p.body, Body::Command { .. });
        let ran = match state {
            CallState::Done { ok: true, .. } => true,
            CallState::Done { ok: false, .. } => command,
            CallState::Declined => {
                p.status = Status::Declined;
                return;
            }
            // Never started: nothing happened, so it stays pending.
            CallState::Proposed
            | CallState::Rejected(_)
            | CallState::AwaitingApproval { .. }
            | CallState::Approved { .. }
            | CallState::NotRun => return,
            // Started without a recorded end: it may have partly run.
            CallState::Running { .. } | CallState::Unknown(_) => {
                p.status = Status::Unknown;
                return;
            }
        };
        if ran {
            p.status = Status::Applied;
            p.succeeded = matches!(state, CallState::Done { ok: true, .. });
            self.applied.push(id);
        }
    }

    /// Whether proposal `id` was applied and succeeded: the only proof a task may cite.
    pub fn confirmed(&self, id: u32) -> Result<(), String> {
        let p = self.get(id)?;
        if p.status == Status::Applied && p.succeeded {
            Ok(())
        } else {
            Err(format!(
                "p{id} is {}, not applied and successful",
                p.status.label()
            ))
        }
    }

    pub fn reject(&mut self, id: u32, reason: &str) -> Result<(), String> {
        let p = self.get_mut(id)?;
        if p.status != Status::Pending {
            return Err(format!(
                "p{id} is {}; only a pending proposal can be rejected",
                p.status.label()
            ));
        }
        p.status = Status::Rejected(reason.into());
        Ok(())
    }

    fn what(p: &Proposal) -> String {
        match &p.body {
            Body::Edit { path, .. } => format!("edit {path}"),
            Body::Command { command, .. } => {
                format!(
                    "command {}",
                    serde_json::to_string(command).unwrap_or_default()
                )
            }
        }
    }

    fn state(&self, p: &Proposal, prints: &Prints) -> String {
        match (&p.status, self.stale_reason(p, prints)) {
            (Status::Pending, Some(why)) => format!("STALE: {why}"),
            (status, _) => status.label(),
        }
    }

    pub fn render(&self, prints: &Prints) -> String {
        if self.items.is_empty() {
            return "No proposals.".into();
        }
        let lines: Vec<String> = self
            .items
            .iter()
            .map(|p| {
                let note = if p.note.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", serde_json::to_string(&p.note).unwrap_or_default())
                };
                format!(
                    "p{} · {} · by {} · {}{note}",
                    p.id,
                    self.state(p, prints),
                    name(p.author),
                    Self::what(p)
                )
            })
            .collect();
        lines.join("\n")
    }

    pub fn show(&self, id: u32, prints: &Prints) -> Result<String, String> {
        let p = self.get(id)?;
        let head = format!("p{id} · {} · by {}", self.state(p, prints), name(p.author));
        Ok(match &p.body {
            Body::Edit { diff, .. } => bounded(&format!("{head}\n{diff}")),
            Body::Command {
                command,
                timeout_secs,
                after,
                ..
            } => {
                let after: Vec<String> = after.iter().map(|a| format!("p{a}")).collect();
                let after = if after.is_empty() {
                    String::new()
                } else {
                    format!("\nruns after {}", after.join(", "))
                };
                format!("{head}\n$ {command}\nstops after {timeout_secs}s{after}")
            }
        })
    }
}
