//! One proposed tool call, from proposal to result: validate, apply the policy, ask the user
//! when the policy says so, run, record. Every path ends the call with a recorded state
//! (rejected, declined, completed) or stops the turn, which records the rest as not run.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::agents::{self, Scope as AgentScope};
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
    /// The calling agent's place in its tree, if the turn runs agents (cut 005.4.1).
    pub scope: Option<&'a AgentScope>,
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

/// How often `c` already ran in this turn, counting identical calls in `in_flight`.
fn runs(turn: &Turn, c: &ToolCall, in_flight: &[u32]) -> usize {
    turn.calls
        .iter()
        .filter(|o| {
            (matches!(o.state, CallState::Done { .. }) || in_flight.contains(&o.call)) && same(o, c)
        })
        .count()
}

fn declined_keys(turn: &Turn) -> Vec<String> {
    turn.calls
        .iter()
        .filter(|o| o.state == CallState::Declined)
        .map(|o| policy::action_key(&o.name, &o.input))
        .collect()
}

fn scope<'a>(env: &'a CallEnv, call: u32) -> Scope<'a> {
    Scope {
        session: env.session.clone(),
        turn: env.turn,
        call,
        environment: "local",
        root: env.root,
    }
}

/// The invocation of a proposed call that may run beside others (cut 005.3.2): it parses, its
/// tool is parallel-safe, it is not one repeat too many (counting `in_flight`) and the policy
/// allows it on its own authority. Records nothing; any other call goes through [`handle`].
pub fn screen(turn: &Turn, env: &CallEnv, call: u32, in_flight: &[u32]) -> Option<Invocation> {
    let c = turn.call(call).filter(|c| c.state == CallState::Proposed)?;
    let invocation = tools::parse(&c.name, &c.input).ok()?;
    if !invocation.parallel_safe() || runs(turn, c, in_flight) >= env.max_repeats as usize {
        return None;
    }
    agents::permits(env.scope, &c.name, &invocation).ok()?;
    let verdict = policy::decide(
        &scope(env, call),
        &c.name,
        &c.input,
        &invocation,
        &declined_keys(turn),
    );
    (verdict == Verdict::Allow).then_some(invocation)
}

/// Records that a call runs on the policy's authority.
pub fn start_read(rec: &mut Recorder, call: u32) -> Result<(), String> {
    let step = rec.step();
    rec.turn_event(T::ToolStarted {
        step,
        call,
        authority: Authority::Policy,
        command: None,
    })
}

pub fn handle(
    rec: &mut Recorder,
    env: &CallEnv,
    call: u32,
    decider: &mut dyn Decider,
    cancel: &Cancel,
) -> Result<CallOutcome, String> {
    let outcome = handle_call(rec, env, call, decider, cancel)?;
    // If the call applied a proposal, the tree learns what became of it from the record.
    agents::note_outcome(env.scope, rec.turn(), call);
    Ok(outcome)
}

fn handle_call(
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
    if cancel.stop().is_some() {
        return Ok(CallOutcome::Stop);
    }
    let invocation = match tools::parse(&c.name, &c.input) {
        Ok(i) => i,
        Err(e) => return reject(rec, call, &format!("Not run: {e}")).map(|_| CallOutcome::Done),
    };
    // Authority is checked here, where the call runs, whatever the agent was shown.
    if let Err(why) = agents::permits(env.scope, &c.name, &invocation) {
        return reject(rec, call, &why).map(|_| CallOutcome::Done);
    }
    // Applying a proposal is the ordinary edit or command it stands for, with the ordinary
    // approval; a stale or unknown proposal is refused here.
    let invocation = match agents::resolve_apply(env.scope, &invocation) {
        Ok(Some(applied)) => applied,
        Ok(None) => invocation,
        Err(why) => return reject(rec, call, &why).map(|_| CallOutcome::Done),
    };
    let ran = runs(rec.turn(), &c, &[]);
    if ran >= env.max_repeats as usize {
        let reason = format!(
            "{REPEATED} {ran} times in this turn. Use its earlier result or try something else."
        );
        return reject(rec, call, &reason).map(|_| CallOutcome::Done);
    }
    let declined = declined_keys(rec.turn());
    let verdict = policy::decide(&scope(env, call), &c.name, &c.input, &invocation, &declined);
    if cancel.stop().is_some() {
        return Ok(CallOutcome::Stop);
    }
    match verdict {
        Verdict::Allow => {
            start_read(rec, call)?;
            let result = match env.scope {
                Some(scope) if invocation.delegation() || invocation.coordination() => {
                    agents::run(scope, call, &invocation, rec, cancel)?
                }
                _ => execute::read_only(env.root, &invocation, cancel),
            };
            let (ok, result) = tool_result(result);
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
            if cancel.stop().is_some() {
                return Ok(CallOutcome::Stop);
            }
            let decision = decider.decide(&ask, cancel);
            if cancel.stop().is_some() {
                return Ok(CallOutcome::Stop);
            }
            match decision {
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

pub fn complete(rec: &mut Recorder, call: u32, ok: bool, result: &str) -> Result<(), String> {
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
    let command = if matches!(invocation, Invocation::RunCommand { .. }) {
        match rec.journal().next_step(cancel) {
            _ if cancel.stop().is_some() => return Ok(CallOutcome::Stop),
            Ok(id) if id != 0 => Some(id),
            Ok(_) => {
                return Ok(CallOutcome::Failed(
                    "The command step could not be reserved.".into(),
                ));
            }
            Err(reason) => return Ok(CallOutcome::Failed(reason)),
        }
    } else {
        None
    };
    if cancel.stop().is_some() {
        return Ok(CallOutcome::Stop);
    }
    rec.turn_event(T::ToolStarted {
        step,
        call,
        authority: Authority::User,
        command,
    })?;
    let durable = if let Some(stop) = cancel.stop() {
        Err(stop.reason().into())
    } else {
        rec.journal().durable(cancel)
    };
    if let Some(stop) = cancel.stop() {
        complete(rec, call, false, &format!("Not run: {}", stop.reason()))?;
        return Ok(CallOutcome::Stop);
    }
    if let Err(e) = durable {
        let reason =
            format!("Not run: Foyer could not confirm that the session record was saved ({e}).");
        complete(rec, call, false, &reason)?;
        return Ok(CallOutcome::Failed(reason));
    }
    let (ok, result) = run_authorized(rec, env, call, invocation, edit, command, cancel)?;
    complete(rec, call, ok, &result)?;
    Ok(CallOutcome::Done)
}

pub fn tool_result(result: Result<String, String>) -> (bool, String) {
    match result {
        Ok(text) => (true, text),
        Err(error) => (false, error),
    }
}

fn run_authorized(
    rec: &mut Recorder,
    env: &CallEnv,
    call: u32,
    invocation: &Invocation,
    edit: Option<tools::edit::PreparedEdit>,
    command: Option<StepId>,
    cancel: &Cancel,
) -> Result<(bool, String), String> {
    Ok(match (invocation, edit, command) {
        (Invocation::EditFile { .. }, Some(change), _) => {
            tool_result(tools::edit::apply(env.root, &change, cancel))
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
    })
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
