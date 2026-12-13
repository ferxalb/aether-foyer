//! Recording agents in the turn that started them. Only the turn's own loop owns the journal,
//! so agents (which run on their own threads) are recorded from there: after each batch of
//! tool calls, after an agent tool ran, and when the turn winds down.

use super::tree::{AgentTree, State};
use super::{AgentId, Scope};
use crate::harness::journal::Recorder;
use crate::work::event::StepId;
use crate::work::turn_event::{TurnEvent, Usage};

/// Records every agent start and end not yet recorded. A no-op for any agent but the turn's own.
pub(crate) fn sync(scope: &Scope, rec: &mut Recorder) -> Result<(), String> {
    if !scope.is_root() {
        return Ok(());
    }
    for event in scope.tree.unjournaled(rec.step()) {
        rec.turn_event(event)?;
    }
    Ok(())
}

impl AgentTree {
    /// The turn events for agents not yet recorded: every start first, then every end, in
    /// agent order, so a parent is always recorded before its children.
    pub(super) fn unjournaled(&self, step: StepId) -> Vec<TurnEvent> {
        let mut g = self.lock();
        let mut spawned = Vec::new();
        let mut ended = Vec::new();
        for (i, n) in g.nodes.iter_mut().enumerate().skip(1) {
            let agent = i as AgentId;
            if !n.spawn_journaled {
                n.spawn_journaled = true;
                spawned.push(TurnEvent::AgentSpawned {
                    step,
                    agent,
                    parent: n.parent,
                    depth: n.depth,
                    call: n.call,
                    task: n.task.clone(),
                    model: n.config.model.clone(),
                });
            }
        }
        for (i, n) in g.nodes.iter_mut().enumerate().skip(1) {
            if let State::Ended(f) = &n.state
                && !n.end_journaled
            {
                n.end_journaled = true;
                ended.push(TurnEvent::AgentEnded {
                    step,
                    agent: i as AgentId,
                    outcome: f.outcome,
                    reason: f.reason.clone(),
                    result: f.result.clone(),
                    requests: n.spent.requests,
                    calls: n.spent.calls,
                    output_tokens: n.spent.tokens,
                    usage: Usage {
                        input: n.usage.input,
                        output: n.usage.output,
                        cache_read: n.usage.cache_read,
                        cache_write: n.usage.cache_write,
                        ..Usage::default()
                    },
                });
            }
        }
        spawned.extend(ended);
        spawned
    }
}
