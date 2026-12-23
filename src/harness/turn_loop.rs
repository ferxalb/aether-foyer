//! The agent loop for one turn: request, stream, decide each proposed call, execute it,
//! continue, until the model ends its response or a bound stops it. Independent of the UI; it
//! runs on its own thread and blocks only on the provider, a tool, or the user's decision.
//!
//! Tool calls run in the order the model proposed them, and only after the response that
//! proposed them completed with `tool_use` (a response cut off by the output limit or a
//! refusal runs nothing). Independent reads may run side by side, bounded and recorded in
//! order; every other call runs alone after them ([`super::parallel`]). A non-idempotent
//! call (edit, command) runs only after its `tool.started` record is confirmed durable; if
//! that cannot be confirmed, it does not run.
//! The model finishing its response is recorded as `completed`, which is not proof that the
//! work succeeded.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::agents::{self, Scope};
use super::calls;
use super::context;
use super::images::{Images, Staged};
use super::journal::{Journal, Recorder};
use super::parallel::{self, Flow};
use super::provider::{Cancel, ModelRequest, Provider, Stop};
use super::response::{guard, not_run_reason, stop_reason_end, stream_event};
use super::tools::paths::Root;
use crate::work::blobs::Blobs;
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
    /// Parallel-safe reads that may run at once; 1 runs every call serially.
    pub read_width: usize,
    /// Auto mode: fixed local rules answer approval requests ([`super::auto`]). Off by default.
    pub auto: bool,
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
            read_width: parallel::READ_WIDTH,
            auto: false,
        }
    }
}

/// Images the user attached to the turn (never to a sub-agent) and where they are kept.
#[derive(Clone, Debug, Default)]
pub struct Attached {
    pub images: Vec<Staged>,
    /// The image store. `None` for a session with no store: the images then live only as long
    /// as this process, and a restored session says they are unavailable.
    pub blobs: Option<Blobs>,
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
    /// Earlier turns of the session, oldest first (their projections), shared cheaply via `Arc`.
    pub earlier: Vec<Arc<Turn>>,
    pub instructions: Vec<Instructions>,
    pub attachments: Attached,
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

/// One approval request, as the user is shown it.
pub struct Ask<'a> {
    pub call: u32,
    pub binding: &'a str,
    pub tool: &'a str,
    pub input: &'a serde_json::Value,
    pub preview: &'a str,
}

pub trait Decider: Send {
    /// Waits for the user or a stop. The approval request is already recorded.
    fn decide(&mut self, ask: &Ask, cancel: &Cancel) -> Decision;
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
    run_turn_with(setup, None, journal, decider, cancel)
}

/// [`run_turn`] as one agent of a tree (`scope`, cut 005.4.1). The turn's own agent records
/// the tree's agents in its journal; every agent returns only after its descendants ended.
pub fn run_turn_with(
    setup: TurnSetup,
    scope: Option<Scope>,
    journal: &mut dyn Journal,
    decider: &mut dyn Decider,
    cancel: &Cancel,
) -> Result<Ended, String> {
    let cancel = &cancel.with_budget(setup.limits.wall_clock);
    // Stored before anything is recorded: the log never names an image that is not on disk.
    if let Some(blobs) = &setup.attachments.blobs {
        for staged in &setup.attachments.images {
            blobs
                .put(&staged.data)
                .map_err(|e| format!("could not keep the attached image {}: {e}", staged.name))?;
        }
    }
    let mut rec = Recorder::new(journal, setup.session, setup.project.clone(), setup.step);
    rec.turn_event(T::Submitted {
        step: setup.step,
        text: setup.text.clone(),
        provider: setup.provider.name().into(),
        model: setup.model.clone(),
    })?;
    for staged in &setup.attachments.images {
        rec.turn_event(T::ImageAttached {
            step: setup.step,
            sha256: staged.info.sha256.clone(),
            media_type: staged.info.format.media_type().into(),
            bytes: staged.info.bytes as u64,
            width: staged.info.width,
            height: staged.info.height,
            name: staged.name.clone(),
        })?;
    }
    for i in &setup.instructions {
        rec.turn_event(T::ContextAttached {
            step: setup.step,
            kind: "instructions".into(),
            path: i.path.clone(),
            text: i.text.clone(),
            truncated: i.truncated,
        })?;
    }
    let ended = if let Some(stop) = cancel.stop() {
        Ok(stopped(stop))
    } else {
        run_in_root(&setup, scope.clone(), &mut rec, decider, cancel)
    };
    if let Some(scope) = &scope {
        scope.wind_down();
        agents::sync(scope, &mut rec)?;
    }
    let ended = ended?;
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

fn run_in_root(
    setup: &TurnSetup,
    scope: Option<Scope>,
    rec: &mut Recorder,
    decider: &mut dyn Decider,
    cancel: &Cancel,
) -> Result<Ended, String> {
    let root = Root::new(&setup.root);
    if let Some(stop) = cancel.stop() {
        return Ok(stopped(stop));
    }
    match root {
        Ok(root) => {
            let earlier: Vec<&Turn> = setup.earlier.iter().map(Arc::as_ref).collect();
            Loop {
                setup,
                root,
                declines: 0,
                scope,
                projector: context::Projector::with_images(
                    &earlier,
                    Images::select(
                        setup.attachments.blobs.as_ref(),
                        &earlier,
                        &setup.attachments.images,
                    ),
                ),
            }
            .run(rec, decider, cancel)
        }
        Err(reason) => Ok(end(Outcome::Failed, reason)),
    }
}

struct Loop<'a> {
    setup: &'a TurnSetup,
    root: Root,
    declines: u32,
    /// This agent's place in its tree, if the turn runs agents.
    scope: Option<Scope>,
    /// The earlier turns' projection, derived once and reused by every request of the turn.
    projector: context::Projector,
}

pub(super) fn end(outcome: Outcome, reason: impl Into<String>) -> Ended {
    Ended {
        outcome,
        reason: reason.into(),
    }
}

fn stopped(stop: Stop) -> Ended {
    let outcome = match stop {
        Stop::User => Outcome::Cancelled,
        Stop::Deadline => Outcome::BudgetExhausted,
    };
    end(outcome, stop.reason())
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
            let exhausted = match &self.scope {
                Some(scope) => scope.charge(rec, &calls)?,
                None => false,
            };
            let bounds = (limits.max_calls, limits.read_width);
            match parallel::run_calls(rec, &self.call_env(), &calls, bounds, decider, cancel)? {
                Flow::Next { declined } => self.declines += declined,
                Flow::Stop => return Ok(stopped(cancel.stop().unwrap_or(Stop::User))),
                Flow::Failed(reason) => return Ok(end(Outcome::Failed, reason)),
            }
            if let Some(scope) = &self.scope {
                agents::sync(scope, rec)?;
            }
            if let Some(stop) = cancel.stop() {
                return Ok(stopped(stop));
            }
            if exhausted {
                return Ok(end(
                    Outcome::BudgetExhausted,
                    "The agent tree reached its limit of tool calls.",
                ));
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
            scope: self.scope.as_ref(),
            auto: self.setup.limits.auto,
        }
    }

    fn bounds(&self, request: u32, cancel: &Cancel) -> Option<Ended> {
        let limits = &self.setup.limits;
        if let Some(stop) = cancel.stop() {
            return Some(stopped(stop));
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
        None
    }

    /// Sends request `n`; `Ok(Ok(stop))` when it completed, `Ok(Err(ended))` when it did not.
    fn request(
        &mut self,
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
        let specs = agents::visible(self.scope.as_ref());
        let fixed = context::estimate(
            system.len()
                + json!(specs.iter().map(|s| &s.schema).collect::<Vec<_>>())
                    .to_string()
                    .len()
                + 2000,
        );
        let (messages, estimate) =
            match self.projector.messages(rec.turn(), fixed, setup.limits.context_budget) {
                Ok(m) => m,
                Err(reason) => return Ok(Err(end(Outcome::BudgetExhausted, reason))),
            };
        if let Some(stop) = cancel.stop() {
            return Ok(Err(stopped(stop)));
        }
        let mut max_tokens = setup.limits.max_tokens;
        if let Some(scope) = &self.scope {
            match scope.tree.reserve_request(scope.me, max_tokens) {
                Ok(reserved) => max_tokens = reserved,
                Err(reason) => return Ok(Err(end(Outcome::BudgetExhausted, reason))),
            }
        }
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
            max_tokens,
        };
        let result = self.stream(rec, n, cancel, &request);
        if let Some(scope) = &self.scope {
            scope.settle(rec.turn(), n, max_tokens);
        }
        result
    }

    fn stream(
        &self,
        rec: &mut Recorder,
        n: u32,
        cancel: &Cancel,
        request: &ModelRequest,
    ) -> Result<Result<String, Ended>, String> {
        if let Some(stop) = cancel.stop() {
            return Ok(Err(stopped(stop)));
        }
        let mut error = None;
        let mut outcome = None;
        let mut broken = None;
        self.setup.provider.stream(request, cancel, &mut |event| {
            if error.is_some() || outcome.is_some() || cancel.stop().is_some() {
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
        if let Some(stop) = cancel.stop() {
            return Ok(Err(stopped(stop)));
        }
        Ok(outcome.unwrap_or_else(|| {
            Err(end(
                Outcome::Failed,
                "The provider ended without a response.",
            ))
        }))
    }
}
