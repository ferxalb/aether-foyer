//! Rules and projection for sub-agent events (cut 005.4.1), called from [`super::reduce_turn`].
//!
//! * `agent.spawned` numbers agents 1, 2, ... in order; its parent is the turn itself (0) or an
//!   agent already recorded;
//! * `agent.ended` is recorded once, for a recorded agent;
//! * a turn ends only when every agent it spawned ended (recovery records `interrupted` first).

use super::turn::{AgentEnd, AgentRun, Turn};
use super::turn_event::TurnEvent;

/// Whether `event` (a sub-agent event) may follow the turn's current state.
pub(super) fn fits(turn: &Turn, event: &TurnEvent) -> bool {
    match event {
        TurnEvent::AgentSpawned {
            agent,
            parent,
            depth,
            ..
        } => {
            *agent as usize == turn.agents.len() + 1
                && (*parent == 0 || turn.agents.iter().any(|a| a.agent == *parent))
                && *depth >= 1
        }
        TurnEvent::AgentEnded { agent, .. } => {
            turn.agents.iter().any(|a| a.agent == *agent && a.running())
        }
        _ => false,
    }
}

pub(super) fn apply(turn: &mut Turn, event: &TurnEvent) {
    match event {
        TurnEvent::AgentSpawned {
            agent,
            parent,
            depth,
            call,
            task,
            model,
            ..
        } => turn.agents.push(AgentRun {
            agent: *agent,
            parent: *parent,
            depth: *depth,
            call: *call,
            task: task.clone(),
            model: model.clone(),
            end: None,
        }),
        TurnEvent::AgentEnded {
            agent,
            outcome,
            reason,
            result,
            requests,
            calls,
            output_tokens,
            usage,
            ..
        } => {
            if let Some(run) = turn.agents.iter_mut().find(|a| a.agent == *agent) {
                run.end = Some(AgentEnd {
                    outcome: *outcome,
                    reason: reason.clone(),
                    result: result.clone(),
                    requests: *requests,
                    calls: *calls,
                    output_tokens: *output_tokens,
                    usage: *usage,
                });
            }
        }
        _ => {}
    }
}
