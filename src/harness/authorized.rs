//! Runs a call that was authorized (by the user once, or by auto mode), after its start is
//! durably recorded, and records its result.

use std::time::Duration;

use super::calls::{CallEnv, CallOutcome, complete};
use super::execute::{self, CommandCall};
use super::journal::Recorder;
use super::provider::Cancel;
use super::tools::{self, Invocation};
use crate::work::event::StepId;
use crate::work::turn_event::{Authority, TurnEvent as T};

pub(super) fn run(
    rec: &mut Recorder,
    env: &CallEnv,
    call: u32,
    invocation: &Invocation,
    edit: Option<tools::edit::PreparedEdit>,
    authority: Authority,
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
        authority,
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
    let (ok, result) = perform(rec, env, call, invocation, edit, command, cancel)?;
    complete(rec, call, ok, &result)?;
    Ok(CallOutcome::Done)
}

fn perform(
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
            super::calls::tool_result(tools::edit::apply(env.root, &change, cancel))
        }
        (
            Invocation::RunCommand {
                command: line,
                timeout_secs,
                sandbox,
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
                sandbox: *sandbox,
            };
            execute::command(rec, &c, cancel)?
        }
        _ => (
            false,
            "Not run: Foyer had nothing prepared for this call.".into(),
        ),
    })
}
