//! The agent loop for one turn: request, stream, decide each proposed call, execute it,
//! continue, until the model ends its response or a bound stops it. Independent of the UI; it
//! runs on its own thread and blocks only on the provider, a tool, or the user's decision.
//!
//! Tool calls run one at a time, in the order the model proposed them, and only after the
//! response that proposed them completed with `tool_use` (a response cut off by the output
//! limit or a refusal runs nothing). A non-idempotent call (edit, command) runs only after its
//! `tool.started` record is confirmed durable; if that cannot be confirmed, it does not run.
//! The model finishing its response is recorded as `completed`, which is not proof that the
//! work succeeded.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use super::calls::{self, CallOutcome};
use super::context;
use super::journal::{Journal, Recorder};
use super::provider::{Cancel, ModelRequest, Provider, StreamEvent};
use super::tools::{self, paths::Root};
use crate::work::event::{Event, StepId};
use crate::work::ids::SessionId;
use crate::work::session::ProjectRef;
use crate::work::turn::Turn;
use crate::work::turn_event::{Outcome, TurnEvent as T};

#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    pub max_requests: u32,
    pub max_calls: u32,
    /// Output tokens per response.
    pub max_tokens: u32,
    /// Estimated input tokens per request.
    pub context_budget: u64,
    pub wall_clock: Duration,
    /// Declined calls after which the turn stops.
    pub max_declines: u32,
    /// Identical calls (same tool and input) that may run in one turn.
    pub max_repeats: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_requests: 24,
            max_calls: 64,
            max_tokens: 16_000,
            context_budget: 150_000,
            wall_clock: Duration::from_secs(20 * 60),
            max_declines: 3,
            max_repeats: 3,
        }
    }
}

/// Repository instructions captured at submission.
#[derive(Clone, Debug)]
pub struct Instructions {
    pub path: String,
    pub text: String,
    pub truncated: bool,
}

pub struct TurnSetup {
    pub session: SessionId,
    pub project: ProjectRef,
    pub step: StepId,
    pub text: String,
    pub provider: Arc<dyn Provider>,
    pub model: String,
    pub effort: Option<String>,
    pub root: PathBuf,
    pub shell: PathBuf,
    /// Earlier turns of the session, oldest first (their projections).
    pub earlier: Vec<Turn>,
    pub instructions: Vec<Instructions>,
    pub limits: Limits,
}

/// The user's answer to an approval request.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    /// Allow once; carries the binding the user was shown.
    Allow(String),
    Decline,
    /// Stop the whole turn.
    Stop,
}

pub trait Decider: Send {
    /// Blocks until the user decides on call `call` (its request is already recorded).
    fn decide(&mut self, call: u32, binding: &str, cancel: &Cancel) -> Decision;
}

/// How the loop ended, for the caller (also recorded as `turn.ended`).
#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    pub outcome: Outcome,
    pub reason: String,
}

/// Runs a turn to its end. `Err` only if the journal refused a record (nothing more ran).
pub fn run_turn(
    setup: TurnSetup,
    journal: &mut dyn Journal,
    decider: &mut dyn Decider,
    cancel: &Cancel,
) -> Result<Ended, String> {
    let mut rec = Recorder::new(journal, setup.session, setup.project.clone(), setup.step);
    rec.turn_event(T::Submitted {
        step: setup.step,
        text: setup.text.clone(),
        provider: setup.provider.name().into(),
        model: setup.model.clone(),
    })?;
    for i in &setup.instructions {
        rec.turn_event(T::ContextAttached {
            step: setup.step,
            kind: "instructions".into(),
            path: i.path.clone(),
            text: i.text.clone(),
            truncated: i.truncated,
        })?;
    }
    let ended = match Root::new(&setup.root) {
        Ok(root) => Loop {
            setup: &setup,
            root,
            started: Instant::now(),
            declines: 0,
        }
        .run(&mut rec, decider, cancel)?,
        Err(reason) => Ended {
            outcome: Outcome::Failed,
            reason,
        },
    };
    if cancel.requested() && ended.outcome == Outcome::Cancelled && rec.turn().is_open() {
        rec.emit(Event::CancelRequested { step: setup.step })?;
    }
    rec.turn_event(T::Ended {
        step: setup.step,
        outcome: ended.outcome,
        reason: ended.reason.clone(),
    })?;
    Ok(ended)
}

struct Loop<'a> {
    setup: &'a TurnSetup,
    root: Root,
    started: Instant,
    declines: u32,
}

fn end(outcome: Outcome, reason: impl Into<String>) -> Ended {
    Ended {
        outcome,
        reason: reason.into(),
    }
}

impl Loop<'_> {
    fn run(
        &mut self,
        rec: &mut Recorder,
        decider: &mut dyn Decider,
        cancel: &Cancel,
    ) -> Result<Ended, String> {
        let limits = &self.setup.limits;
        for request in 1.. {
            if let Some(stop) = self.bounds(request, cancel) {
                return Ok(stop);
            }
            let completion = match self.request(rec, request, cancel)? {
                Ok(c) => c,
                Err(ended) => return Ok(ended),
            };
            let calls: Vec<u32> = rec
                .turn()
                .calls
                .iter()
                .filter(|c| c.request == request)
                .map(|c| c.call)
                .collect();
            if completion != "tool_use" && completion != "pause_turn" {
                calls::reject_all(rec, &calls, &not_run_reason(&completion))?;
                return Ok(stop_reason_end(&completion));
            }
            for call in calls {
                if call > limits.max_calls {
                    calls::reject(
                        rec,
                        call,
                        "Not run: the turn's tool-call limit was reached.",
                    )?;
                    continue;
                }
                match calls::handle(rec, &self.call_env(), call, decider, cancel)? {
                    CallOutcome::Done => {}
                    CallOutcome::Declined => self.declines += 1,
                    CallOutcome::Stop => return Ok(end(Outcome::Cancelled, "Stopped.")),
                    CallOutcome::Failed(reason) => return Ok(end(Outcome::Failed, reason)),
                }
            }
            if rec.turn().calls.len() as u32 > limits.max_calls {
                let reason = format!(
                    "The turn reached its limit of {} tool calls.",
                    limits.max_calls
                );
                return Ok(end(Outcome::BudgetExhausted, reason));
            }
            if self.declines >= limits.max_declines {
                return Ok(end(
                    Outcome::Cancelled,
                    format!("You declined {} actions; the turn stopped.", self.declines),
                ));
            }
            if calls::repeating(rec.turn(), request) {
                return Ok(end(
                    Outcome::BudgetExhausted,
                    "The model kept repeating calls that were not allowed to run again.",
                ));
            }
        }
        unreachable!("the request loop only ends by returning")
    }

    fn call_env(&self) -> calls::CallEnv<'_> {
        calls::CallEnv {
            session: self.setup.session.0.to_string(),
            turn: self.setup.step,
            root: &self.root,
            shell: &self.setup.shell,
            max_repeats: self.setup.limits.max_repeats,
        }
    }

    fn bounds(&self, request: u32, cancel: &Cancel) -> Option<Ended> {
        let limits = &self.setup.limits;
        if cancel.requested() {
            return Some(end(Outcome::Cancelled, "Stopped."));
        }
        if request > limits.max_requests {
            return Some(end(
                Outcome::BudgetExhausted,
                format!(
                    "The turn reached its limit of {} model requests.",
                    limits.max_requests
                ),
            ));
        }
        if self.started.elapsed() > limits.wall_clock {
            return Some(end(
                Outcome::BudgetExhausted,
                format!(
                    "The turn reached its time limit of {} minutes.",
                    limits.wall_clock.as_secs() / 60
                ),
            ));
        }
        None
    }

    /// Sends request `n`; `Ok(Ok(stop))` when it completed, `Ok(Err(ended))` when it did not.
    fn request(
        &self,
        rec: &mut Recorder,
        n: u32,
        cancel: &Cancel,
    ) -> Result<Result<String, Ended>, String> {
        let setup = self.setup;
        let system = context::system_prompt(&context::Project {
            name: &setup.project.name,
            root: &self.root.path().display().to_string(),
            environment: "local",
        });
        let specs = tools::specs();
        let fixed = context::estimate(
            system.len()
                + json!(specs.iter().map(|s| &s.schema).collect::<Vec<_>>())
                    .to_string()
                    .len()
                + 2000,
        );
        let earlier: Vec<&Turn> = setup.earlier.iter().collect();
        let (messages, estimate) =
            match context::messages(&earlier, rec.turn(), fixed, setup.limits.context_budget) {
                Ok(m) => m,
                Err(reason) => return Ok(Err(end(Outcome::BudgetExhausted, reason))),
            };
        rec.turn_event(T::ModelRequested {
            step: setup.step,
            request: n,
            estimate,
        })?;
        let request = ModelRequest {
            model: setup.model.clone(),
            effort: setup.effort.clone(),
            system,
            tools: specs,
            messages,
            max_tokens: setup.limits.max_tokens,
        };
        let mut error = None;
        let mut outcome = None;
        let mut broken = None;
        setup.provider.stream(&request, cancel, &mut |event| {
            if error.is_some() || outcome.is_some() {
                return;
            }
            let result = guard(rec, n, event, &mut broken)
                .and_then(|event| event.map_or(Ok(()), |e| stream_event(rec, n, e, &mut outcome)));
            if let Err(e) = result {
                error = Some(e);
            }
        });
        if let Some(e) = error {
            return Err(e);
        }
        Ok(outcome.unwrap_or_else(|| {
            Err(end(
                Outcome::Failed,
                "The provider ended without a response.",
            ))
        }))
    }
}

/// Turns a protocol violation by the provider (a repeated tool call id) into a failure of the
/// request: the rest of the response is ignored and nothing of it runs.
fn guard(
    rec: &Recorder,
    n: u32,
    event: StreamEvent,
    broken: &mut Option<String>,
) -> Result<Option<StreamEvent>, String> {
    if let StreamEvent::ToolCall(p) = &event
        && broken.is_none()
        && rec.turn().calls.iter().any(|c| c.provider_id == p.id)
    {
        *broken = Some(format!(
            "The provider repeated the tool call id `{}`.",
            p.id
        ));
    }
    let Some(why) = broken.clone() else {
        return Ok(Some(event));
    };
    Ok(match event {
        StreamEvent::Completed(_) | StreamEvent::Failed(_) => {
            let mut e =
                super::provider::ProviderError::new(super::provider::ErrorKind::Protocol, why);
            e.partial = rec
                .turn()
                .requests
                .iter()
                .any(|r| r.request == n && !r.items.is_empty());
            Some(StreamEvent::Failed(e))
        }
        _ => None,
    })
}

fn stream_event(
    rec: &mut Recorder,
    n: u32,
    event: StreamEvent,
    outcome: &mut Option<Result<String, Ended>>,
) -> Result<(), String> {
    let step = rec.step();
    match event {
        StreamEvent::Text { index, text } => rec.text(n, index, &text),
        StreamEvent::ToolCall(proposed) => calls::propose(rec, n, proposed),
        StreamEvent::Retrying { .. } => Ok(()),
        StreamEvent::Completed(done) => {
            *outcome = Some(Ok(done.stop.clone()));
            rec.turn_event(T::ModelCompleted {
                step,
                request: n,
                stop: done.stop,
                usage: done.usage,
                message: done.message,
            })
        }
        StreamEvent::Failed(e) => {
            let kind = e.kind;
            let message = match e.status {
                Some(status) => format!("{} (HTTP {status})", e.message),
                None => e.message.clone(),
            };
            let ended = match kind {
                super::provider::ErrorKind::Cancelled => end(Outcome::Cancelled, "Stopped."),
                _ => end(
                    Outcome::Failed,
                    format!("The model request failed: {message}"),
                ),
            };
            *outcome = Some(Err(ended));
            rec.turn_event(T::ModelFailed {
                step,
                request: n,
                kind: kind.name().into(),
                message,
                partial: e.partial,
            })
        }
    }
}

fn not_run_reason(stop: &str) -> String {
    match stop {
        "max_tokens" => "Not run: the response was cut off at the output limit.".into(),
        "refusal" => "Not run: the model declined to continue.".into(),
        "end_turn" | "stop_sequence" => {
            "Not run: the response ended without asking for tools.".into()
        }
        other => format!("Not run: the response ended with `{other}`."),
    }
}

fn stop_reason_end(stop: &str) -> Ended {
    match stop {
        "end_turn" | "stop_sequence" => end(Outcome::Completed, ""),
        "max_tokens" => end(
            Outcome::BudgetExhausted,
            "The response reached the output limit.",
        ),
        "model_context_window_exceeded" => end(
            Outcome::BudgetExhausted,
            "The conversation no longer fits the model's context.",
        ),
        "refusal" => end(Outcome::Failed, "The model declined to continue."),
        other => end(
            Outcome::Failed,
            format!("The response ended unexpectedly (`{other}`)."),
        ),
    }
}
