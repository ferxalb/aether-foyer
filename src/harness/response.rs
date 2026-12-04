//! A response as the loop sees it: each streamed event recorded in order, a provider that
//! breaks the protocol turned into a failed request, and how a stop reason ends the turn.

use super::calls;
use super::journal::Recorder;
use super::provider::{ErrorKind, ProviderError, StreamEvent};
use super::turn_loop::{Ended, end};
use crate::work::turn_event::{Outcome, TurnEvent as T};

/// Turns a protocol violation by the provider (a repeated tool call id) into a failure of the
/// request: the rest of the response is ignored and nothing of it runs.
pub(super) fn guard(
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
            let mut e = ProviderError::new(ErrorKind::Protocol, why);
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

pub(super) fn stream_event(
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
        StreamEvent::Idle => rec.flush_if_due(),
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
                ErrorKind::Cancelled => end(Outcome::Cancelled, "Stopped."),
                ErrorKind::Deadline => end(Outcome::BudgetExhausted, &message),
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

pub(super) fn not_run_reason(stop: &str) -> String {
    match stop {
        "max_tokens" => "Not run: the response was cut off at the output limit.".into(),
        "refusal" => "Not run: the model declined to continue.".into(),
        "end_turn" | "stop_sequence" => {
            "Not run: the response ended without asking for tools.".into()
        }
        other => format!("Not run: the response ended with `{other}`."),
    }
}

pub(super) fn stop_reason_end(stop: &str) -> Ended {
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
