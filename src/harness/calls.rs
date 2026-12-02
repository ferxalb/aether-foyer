//! One proposed tool call, from proposal to result: validate, apply the policy, ask the user
//! when the policy says so, run, record. Every path ends the call with a recorded state
//! (rejected, declined, completed) or stops the turn, which records the rest as not run.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::execute::{self, CommandCall};
use super::journal::Recorder;
use super::policy::{self, Scope, Verdict};
use super::provider::{Cancel, ProposedCall};
use super::tools::{self, Invocation, bounded, paths::Root};
use super::turn_loop::{Ask, Decider, Decision};
use crate::work::event::StepId;
use crate::work::turn::{CallState, ToolCall, Turn};
use crate::work::turn_event::{Authority, TurnEvent as T};

const REPEATED: &str = "Not run: this exact call (same tool and input) already ran";

pub enum CallOutcome {
    Done,
    Declined,
    Stop,
    /// The turn cannot continue safely (the record of an action could not be confirmed).
    Failed(String),
}

pub struct CallEnv<'a> {
    pub session: String,
    pub turn: StepId,
    pub root: &'a Root,
    pub shell: &'a Path,
    pub max_repeats: u32,
}

/// Records a complete proposal. Input that could not be parsed is rejected at once.
pub fn propose(rec: &mut Recorder, request: u32, p: ProposedCall) -> Result<(), String> {
    let call = rec.turn().calls.len() as u32 + 1;
    let (input, invalid) = match p.input {
        Ok(v) => (v, None),
        Err(e) => (json!({}), Some(e)),
    };
    let step = rec.step();
    rec.turn_event(T::ToolProposed {
        step,
        call,
        request,
        index: p.index,
        id: p.id,
        name: p.name,
        input,
    })?;
    match invalid {
        Some(e) => reject(
            rec,
            call,
            &format!("Not run: {e}. Send the call again with valid JSON input."),
        ),
        None => Ok(()),
    }
}

pub fn reject(rec: &mut Recorder, call: u32, reason: &str) -> Result<(), String> {
    let open = rec
        .turn()
        .call(call)
        .is_some_and(|c| c.state == CallState::Proposed);
    if !open {
        return Ok(());
    }
    let step = rec.step();
    rec.turn_event(T::ToolRejected {
        step,
        call,
        reason: reason.into(),
    })
}

pub fn reject_all(rec: &mut Recorder, calls: &[u32], reason: &str) -> Result<(), String> {
    calls.iter().try_for_each(|c| reject(rec, *c, reason))
}

fn same(a: &ToolCall, b: &ToolCall) -> bool {
    a.name == b.name && a.input == b.input
}

pub fn handle(
    rec: &mut Recorder,
    env: &CallEnv,
    call: u32,
    decider: &mut dyn Decider,
    cancel: &Cancel,
) -> Result<CallOutcome, String> {
    let Some(c) = rec.turn().call(call).cloned() else {
        return Ok(CallOutcome::Done);
    };
    if c.state != CallState::Proposed {
        return Ok(CallOutcome::Done);
    }
    if cancel.requested() {
        return Ok(CallOutcome::Stop);
    }
    let invocation = match tools::parse(&c.name, &c.input) {
        Ok(i) => i,
        Err(e) => return reject(rec, call, &format!("Not run: {e}")).map(|_| CallOutcome::Done),
    };
    let ran = rec
        .turn()
        .calls
        .iter()
        .filter(|o| matches!(o.state, CallState::Done { .. }) && same(o, &c))
        .count();
    if ran >= env.max_repeats as usize {
        let reason = format!(
            "{REPEATED} {ran} times in this turn. Use its earlier result or try something else."
        );
        return reject(rec, call, &reason).map(|_| CallOutcome::Done);
    }
    let declined: Vec<String> = rec
        .turn()
        .calls
        .iter()
        .filter(|o| o.state == CallState::Declined)
        .map(|o| policy::action_key(&o.name, &o.input))
        .collect();
    let scope = Scope {
        session: env.session.clone(),
        turn: env.turn,
        call,
        environment: "local",
        root: env.root,
    };
    match policy::decide(&scope, &c.name, &c.input, &invocation, &declined) {
        Verdict::Allow => {
            let step = rec.step();
            rec.turn_event(T::ToolStarted {
                step,
                call,
                authority: Authority::Policy,
                command: None,
            })?;
            let (ok, result) = match execute::read_only(env.root, &invocation) {
                Ok(text) => (true, text),
                Err(e) => (false, e),
            };
            complete(rec, call, ok, &result)?;
            Ok(CallOutcome::Done)
        }
        Verdict::Deny(reason) => {
            reject(rec, call, &format!("Not run: {reason}")).map(|_| CallOutcome::Done)
        }
        Verdict::Ask {
            binding,
            preview,
            edit,
        } => {
            let step = rec.step();
            rec.turn_event(T::ToolApprovalRequested {
                step,
                call,
                binding: binding.clone(),
                preview: preview.clone(),
            })?;
            let ask = Ask {
                call,
                binding: &binding,
                tool: &c.name,
                input: &c.input,
                preview: &preview,
            };
            match decider.decide(&ask, cancel) {
                Decision::Allow(shown) if shown == binding => {
                    rec.turn_event(T::ToolApproved {
                        step,
                        call,
                        binding,
                    })?;
                    authorized(rec, env, call, &invocation, edit, cancel)
                }
                Decision::Allow(_) | Decision::Decline => {
                    rec.turn_event(T::ToolDeclined { step, call })?;
                    Ok(CallOutcome::Declined)
                }
                Decision::Stop => Ok(CallOutcome::Stop),
            }
        }
    }
}

fn complete(rec: &mut Recorder, call: u32, ok: bool, result: &str) -> Result<(), String> {
    let step = rec.step();
    rec.turn_event(T::ToolCompleted {
        step,
        call,
        ok,
        result: bounded(result),
    })
}

/// Runs a call the user allowed, after its start is durably recorded.
fn authorized(
    rec: &mut Recorder,
    env: &CallEnv,
    call: u32,
    invocation: &Invocation,
    edit: Option<tools::edit::PreparedEdit>,
    cancel: &Cancel,
) -> Result<CallOutcome, String> {
    let step = rec.step();
    let command =
        matches!(invocation, Invocation::RunCommand { .. }).then(|| rec.journal().next_step());
    rec.turn_event(T::ToolStarted {
        step,
        call,
        authority: Authority::User,
        command,
    })?;
    if let Err(e) = rec.journal().durable() {
        let reason =
            format!("Not run: Foyer could not confirm that the session record was saved ({e}).");
        complete(rec, call, false, &reason)?;
        return Ok(CallOutcome::Failed(reason));
    }
    let (ok, result) = match (invocation, edit, command) {
        (Invocation::EditFile { .. }, Some(change), _) => {
            match execute::apply_edit(env.root, &change) {
                Ok(text) => (true, text),
                Err(e) => (false, e),
            }
        }
        (
            Invocation::RunCommand {
                command: line,
                timeout_secs,
            },
            _,
            Some(cmd_step),
        ) => {
            let c = CommandCall {
                turn: env.turn,
                call,
                step: cmd_step,
                shell: env.shell,
                root: env.root,
                line,
                timeout: Duration::from_secs(u64::from(*timeout_secs)),
            };
            execute::command(rec, &c, cancel)?
        }
        _ => (
            false,
            "Not run: Foyer had nothing prepared for this call.".into(),
        ),
    };
    complete(rec, call, ok, &result)?;
    Ok(CallOutcome::Done)
}

/// Whether the last two requests that proposed calls had every call refused as a repeat.
pub fn repeating(turn: &Turn, request: u32) -> bool {
    let refused = |r: u32| {
        let calls: Vec<&ToolCall> = turn.calls.iter().filter(|c| c.request == r).collect();
        !calls.is_empty()
            && calls.iter().all(|c| {
                matches!(&c.state, CallState::Rejected(why)
                if why.starts_with(REPEATED) || why.contains("declined this exact action"))
            })
    };
    request >= 2 && refused(request) && refused(request - 1)
}
