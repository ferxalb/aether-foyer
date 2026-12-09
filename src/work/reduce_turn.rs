//! Validation and projection of agent-turn events. Called by the session reducer
//! ([`super::reduce`]); like it, live and replayed events take the same path, and a rejected
//! event leaves the session unchanged.
//!
//! The rules (milestone 003, see `docs/ade/RUNTIME.md`):
//! * a turn opens with `turn.submitted` and takes events until `turn.ended`;
//! * requests are numbered 1, 2, ... and only one is in flight; a new one starts only when no
//!   tool call of the turn is still undecided or running;
//! * calls are numbered 1, 2, ... in proposal order, and a provider id is used once per turn;
//! * a call starts only from `proposed` (authority `policy`) or `approved` (authority `user`),
//!   only after the response that proposed it completed, and never after a cancel request;
//! * an approval is valid only with the binding that was requested;
//! * a result is recorded once, for a running call (a duplicate result is rejected);
//! * a turn ends only when no call is running (an unknown outcome is recorded first).

use super::event::StepId;
use super::reduce::Rejected;
use super::session::WorkSession;
use super::step::{Step, StepKind, StepState};
use super::turn::{
    Attachment, CallState, ImageAttachment, Item, ModelFailure, Request, ToolCall, Turn,
};
use super::turn_event::{Authority, TurnEvent};

impl WorkSession {
    pub(super) fn validate_turn(&self, event: &TurnEvent) -> Result<(), Rejected> {
        use TurnEvent as E;
        let step = event.step();
        if let E::Submitted { .. } = event {
            return Ok(()); // A new step; the caller checked the id.
        }
        let turn = self
            .step(step)
            .ok_or(Rejected::UnknownStep)?
            .turn()
            .ok_or(Rejected::NotATurn)?;
        if let E::ValueChanged {
            call,
            component,
            value,
            ..
        } = event
        {
            return turn
                .call(*call)
                .and_then(|c| c.surface.as_ref())
                .is_some_and(|s| s.accepts(component, *value))
                .then_some(())
                .ok_or(Rejected::OutOfOrder);
        }
        if !turn.is_open() {
            return Err(Rejected::NotRunning);
        }
        let last = turn.last_request();
        let in_flight = |request: u32| last.is_some_and(|r| r.request == request && r.in_flight());
        let call_state = |call| turn.call(call).map(|c| &c.state);
        let ok = match event {
            E::Submitted { .. } => true,
            E::ValueChanged { .. } => unreachable!(),
            E::ContextAttached { .. } => turn.requests.is_empty(),
            E::ImageAttached { .. } => turn.requests.is_empty() && image_fits(turn, event),
            E::ModelRequested { request, .. } => {
                *request as usize == turn.requests.len() + 1
                    && last.is_none_or(|r| !r.in_flight())
                    && turn.calls.iter().all(|c| {
                        !c.state.is_open() && !matches!(c.state, CallState::Running { .. })
                    })
            }
            E::ModelText { request, .. }
            | E::ModelCompleted { request, .. }
            | E::ModelFailed { request, .. } => in_flight(*request),
            E::ToolProposed {
                call, request, id, ..
            } => {
                last.is_some_and(|r| r.request == *request)
                    && *call as usize == turn.calls.len() + 1
                    && !turn.calls.iter().any(|c| &c.provider_id == id)
            }
            E::ToolRejected { call, .. } | E::ToolApprovalRequested { call, .. } => {
                matches!(call_state(*call), Some(CallState::Proposed))
            }
            E::ToolApproved { call, binding, .. } => match call_state(*call) {
                Some(CallState::AwaitingApproval { binding: asked }) if asked == binding => true,
                Some(CallState::AwaitingApproval { .. }) => {
                    return Err(Rejected::BindingMismatch);
                }
                _ => false,
            },
            E::ToolDeclined { call, .. } => {
                matches!(call_state(*call), Some(CallState::AwaitingApproval { .. }))
            }
            E::ToolStarted {
                call, authority, ..
            } => {
                let proposed_in = turn
                    .call(*call)
                    .and_then(|c| turn.requests.iter().find(|r| r.request == c.request));
                let completed = proposed_in.is_some_and(|r| !r.in_flight() && r.message.is_some());
                let from = matches!(
                    (call_state(*call), authority),
                    (Some(CallState::Proposed), Authority::Policy)
                        | (Some(CallState::Approved { .. }), Authority::User)
                        | (Some(CallState::Proposed), Authority::Auto)
                );
                completed && from && !turn.cancel_requested
            }
            E::ToolCompleted { call, .. } | E::ToolUnknown { call, .. } => {
                matches!(call_state(*call), Some(CallState::Running { .. }))
            }
            E::AgentSpawned { .. } | E::AgentEnded { .. } => super::reduce_agent::fits(turn, event),
            E::Ended { .. } => {
                !turn
                    .calls
                    .iter()
                    .any(|c| matches!(c.state, CallState::Running { .. }))
                    && turn.agents.iter().all(|a| !a.running())
            }
        };
        ok.then_some(()).ok_or(Rejected::OutOfOrder)
    }

    pub(super) fn project_turn(&mut self, at_ms: u64, event: &TurnEvent) {
        if let TurnEvent::Submitted {
            step,
            text,
            provider,
            model,
        } = event
        {
            let turn = Turn::new(text.clone(), provider.clone(), model.clone());
            let kind = StepKind::Turn(Box::new(turn));
            self.steps
                .push(Step::new(*step, kind, StepState::Running, at_ms));
            return;
        }
        let Some(step) = self.step_mut(event.step()) else {
            return;
        };
        if let TurnEvent::Ended { outcome, .. } = event {
            step.state = StepState::TurnEnded(*outcome);
            step.ended_ms = Some(at_ms);
        }
        if let Some(turn) = step.turn_mut() {
            apply(turn, at_ms, event);
        }
    }

    /// The command step a running tool call was given, for validating `command.started`.
    pub(super) fn agent_command_fits(&self, turn: StepId, call: u32, command: StepId) -> bool {
        self.step(turn)
            .and_then(Step::turn)
            .filter(|t| t.is_open())
            .and_then(|t| t.call(call))
            .is_some_and(|c| {
                matches!(c.state, CallState::Running { .. }) && c.command == Some(command)
            })
    }
}

/// An attached image is valid only before the first request, once per turn, within the
/// per-turn limits, and with metadata a provider would accept. A replayed log is held to the
/// same rules as a live one.
fn image_fits(turn: &Turn, event: &TurnEvent) -> bool {
    use crate::work::image::{self, Format};
    let TurnEvent::ImageAttached {
        sha256,
        media_type,
        bytes,
        width,
        height,
        ..
    } = event
    else {
        return false;
    };
    let held: u64 = turn.images.iter().map(|i| i.bytes).sum();
    image::is_sha256(sha256)
        && Format::from_media_type(media_type).is_some()
        && (1..=image::MAX_BYTES as u64).contains(bytes)
        && (1..=image::MAX_SIDE).contains(width)
        && (1..=image::MAX_SIDE).contains(height)
        && turn.images.len() < image::MAX_PER_TURN
        && held + bytes <= image::MAX_TURN_BYTES as u64
        && turn.images.iter().all(|i| i.sha256 != *sha256)
}

fn apply(turn: &mut Turn, at_ms: u64, event: &TurnEvent) {
    use TurnEvent as E;
    match event {
        E::Submitted { .. } => {}
        E::ImageAttached {
            sha256,
            media_type,
            bytes,
            width,
            height,
            name,
            ..
        } => turn.images.push(ImageAttachment {
            sha256: sha256.clone(),
            media_type: media_type.clone(),
            bytes: *bytes,
            width: *width,
            height: *height,
            name: name.clone(),
        }),
        E::ContextAttached {
            kind,
            path,
            text,
            truncated,
            ..
        } => turn.attachments.push(Attachment {
            kind: kind.clone(),
            path: path.clone(),
            text: text.clone(),
            truncated: *truncated,
        }),
        E::ModelRequested {
            request, estimate, ..
        } => turn.requests.push(Request {
            request: *request,
            started_ms: at_ms,
            ended_ms: None,
            estimate: *estimate,
            items: Vec::new(),
            stop: None,
            usage: Default::default(),
            message: None,
            failure: None,
        }),
        E::ModelText {
            request,
            index,
            text,
            ..
        } => {
            if let Some(r) = turn.request_mut(*request) {
                append_text(&mut r.items, *index, text);
            }
        }
        E::ModelCompleted {
            request,
            stop,
            usage,
            message,
            ..
        } => {
            if let Some(r) = turn.request_mut(*request) {
                r.ended_ms = Some(at_ms);
                r.stop = Some(stop.clone());
                r.usage = *usage;
                r.message = Some(message.clone());
            }
        }
        E::ModelFailed {
            request,
            kind,
            message,
            partial,
            ..
        } => {
            if let Some(r) = turn.request_mut(*request) {
                r.ended_ms = Some(at_ms);
                r.failure = Some(ModelFailure {
                    kind: kind.clone(),
                    message: message.clone(),
                    partial: *partial,
                });
            }
        }
        E::ToolProposed {
            call,
            request,
            id,
            name,
            input,
            ..
        } => {
            if let Some(r) = turn.request_mut(*request) {
                r.items.push(Item::Call(*call));
            }
            turn.calls.push(ToolCall {
                call: *call,
                request: *request,
                provider_id: id.clone(),
                name: name.clone(),
                input: input.clone(),
                state: CallState::Proposed,
                command: None,
                preview: None,
                result: None,
                proposed_ms: at_ms,
                ended_ms: None,
                surface: None,
            });
        }
        E::ValueChanged {
            call,
            component,
            value,
            ..
        } => {
            if let Some(surface) = turn.call_mut(*call).and_then(|c| c.surface.as_mut()) {
                surface.change(component, *value);
            }
        }
        E::AgentSpawned { .. } | E::AgentEnded { .. } => super::reduce_agent::apply(turn, event),
        E::Ended {
            outcome, reason, ..
        } => end(turn, at_ms, *outcome, reason),
        other => apply_call(turn, at_ms, other),
    }
}

fn apply_call(turn: &mut Turn, at_ms: u64, event: &TurnEvent) {
    use TurnEvent as E;
    let Some(c) = event.call().and_then(|call| turn.call_mut(call)) else {
        return;
    };
    match event {
        E::ToolRejected { reason, .. } => {
            c.state = CallState::Rejected(reason.clone());
            c.result = Some(reason.clone());
            c.ended_ms = Some(at_ms);
        }
        E::ToolApprovalRequested {
            binding, preview, ..
        } => {
            c.state = CallState::AwaitingApproval {
                binding: binding.clone(),
            };
            c.preview = Some(preview.clone());
        }
        E::ToolApproved { binding, .. } => {
            c.state = CallState::Approved {
                binding: binding.clone(),
            };
        }
        E::ToolDeclined { .. } => {
            c.state = CallState::Declined;
            c.ended_ms = Some(at_ms);
        }
        E::ToolStarted {
            authority, command, ..
        } => {
            c.state = CallState::Running {
                authority: *authority,
            };
            c.command = *command;
        }
        E::ToolCompleted { ok, result, .. } => {
            let authority = match c.state {
                CallState::Running { authority } => authority,
                _ => Authority::User,
            };
            if *ok && c.name == "render_visualization" {
                c.surface = super::universal::Surface::parse(&c.input).ok();
            }
            c.state = CallState::Done { authority, ok: *ok };
            c.result = Some(result.clone());
            c.ended_ms = Some(at_ms);
        }
        E::ToolUnknown { reason, .. } => {
            c.state = CallState::Unknown(reason.clone());
            c.ended_ms = Some(at_ms);
        }
        _ => {}
    }
}

fn end(turn: &mut Turn, at_ms: u64, outcome: super::turn_event::Outcome, reason: &str) {
    if let Some(r) = turn.requests.last_mut().filter(|r| r.in_flight()) {
        r.ended_ms = Some(at_ms);
        r.failure = Some(ModelFailure {
            kind: outcome.name().into(),
            message: reason.into(),
            partial: !r.items.is_empty(),
        });
    }
    for call in turn.calls.iter_mut().filter(|c| c.state.is_open()) {
        call.state = CallState::NotRun;
        call.ended_ms = Some(at_ms);
    }
    turn.outcome = Some((outcome, reason.into()));
}

fn append_text(items: &mut Vec<Item>, index: u32, text: &str) {
    for item in items.iter_mut().rev() {
        if let Item::Text { index: i, text: t } = item
            && *i == index
        {
            t.push_str(text);
            return;
        }
    }
    items.push(Item::Text {
        index,
        text: text.into(),
    });
}
