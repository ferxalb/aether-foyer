//! Recursive agents (cut 005.4.1): the turn loop as a reusable execution unit.
//!
//! An agent is one run of [`run_turn_with`](super::turn_loop::run_turn_with) with its own
//! private conversation (an in-memory session that starts empty, so nothing of the parent's
//! context or history leaks in), its own [`Cancel`](super::provider::Cancel) descending from
//! its parent's, and a slice of the tree's budget. The turn's own loop is agent `0`; agents it
//! starts with `spawn_agent` are numbered 1, 2, ... in start order (`a1`, `a2`, ...) and may
//! start agents of their own up to [`TreeLimits::max_depth`].
//!
//! * **Budgets are reserved, never raced for.** [`TreeLimits`] is one pool for the whole tree
//!   (model requests, tool calls, output tokens) plus counters for spawns, depth and
//!   concurrency. Starting an agent takes its slice out of the parent's allowance before it
//!   runs; a request reserves its output tokens before it is sent; what an agent did not use
//!   returns to its parent when it ends. The tree can never spend more than the pool.
//! * **No scheduling deadlock.** Nothing ever waits for capacity: a spawn that does not fit
//!   (concurrency, spawns, depth, budget) is refused at once with the reason, and the parent
//!   keeps one request and one call so it can always read what its agents answered. Waiting
//!   (`await_agent`) is only ever on a descendant, so waits cannot form a cycle.
//! * **Authority is enforced where the call runs.** Descendants are [`Capability::ReadOnly`]:
//!   the schemas they see omit edits and commands, and [`permits`] refuses them again when a
//!   call is made, whatever the model proposes. A descendant never needs the user, so its
//!   approvals are declined.
//! * **Structure.** An agent that ends first stops and waits for its own descendants, and a
//!   turn that ends stops and waits for all of its agents: no thread outlives its turn.
//!   Cancelling or expiring an agent stops its whole subtree.
//! * **Journal.** The turn's loop records `agent.spawned` and `agent.ended` in its own turn
//!   ([`crate::work::turn_event::TurnEvent`]): identity, parent, depth, the spawning call, the
//!   task, the outcome, the bounded answer and what was charged. Agents' private conversations
//!   are not stored. An agent that never recorded an end when Foyer stopped is restored as
//!   `interrupted` and is never restarted. No user turn is ever invented.
//!
//! * **Coordination (cut 005.4.2).** Agents may send each other bounded messages, share a task
//!   board (one owner per task, dependencies that cannot form a cycle), post evidence that says who
//!   found it and goes stale when its lines change, and propose edits and commands. All of it is
//!   data written by agents: it is quoted when delivered, appended to the reader's conversation
//!   (nothing already sent is rewritten) and grants no authority. A proposal changes nothing; only
//!   the turn's own agent can apply one, and applying it is the ordinary `edit_file` or
//!   `run_command` call: the user's approval, the file or command precondition and the durable
//!   journal are the ones every edit has always had, one call at a time, and a stale proposal is
//!   refused. See [`coordinate`] and [`shared`].
//! * **Routing.** An agent inherits its parent's provider, model and effort. A [`Routing`] the
//!   caller configures can name cheaper models for agents; a route to another provider is refused
//!   unless the user approved that provider for the turn, so project data never moves silently.
//! * **Usage** is counted once per agent ([`Totals`]); a parent's never includes its agents'.
//!
//! * **Control (cut 005.4.3).** The workspace starts a turn with [`run_root_controlled`]; its
//!   [`Control`] lets the user stop one agent (and its subtree) while the turn runs.
//!
//! The scheduler is off unless a caller starts a turn with [`run_root`].

mod budget;
mod capability;
mod coordinate;
mod record;
mod roster;
mod route;
mod runner;
mod shared;
mod tools;
mod tree;
mod usage;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_authority;
#[cfg(test)]
mod tests_budget;
#[cfg(test)]
mod tests_coord;
#[cfg(test)]
mod tests_proposals;
#[cfg(test)]
mod tests_recovery;
#[cfg(test)]
mod tests_routing;
#[cfg(test)]
mod tests_shared;
#[cfg(test)]
mod tests_support;

use std::sync::Arc;

pub use budget::TreeLimits;
pub use capability::Capability;
pub(crate) use coordinate::{note_outcome, resolve_apply};
pub(crate) use record::sync;
pub use route::{Route, Routing};
// `run_root` is the entry point for callers that need no routing or totals; the tests use
// `run_root_with`, which it wraps.
#[allow(unused_imports)]
pub use runner::run_root;
#[allow(unused_imports)]
pub use runner::run_root_with;
pub use runner::{Control, run_root_controlled};
pub(crate) use tools::{permits, run, visible};
pub(crate) use tree::AgentTree;
pub use usage::Totals;

use super::calls::reject_all;
use super::journal::Recorder;
use crate::work::turn::Turn;

/// An agent's number within its turn; `0` is the turn's own loop.
pub type AgentId = u32;
pub const ROOT: AgentId = 0;

pub fn name(id: AgentId) -> String {
    format!("a{id}")
}

/// `a3` or `3`; never the turn itself.
pub fn parse_name(text: &str) -> Option<AgentId> {
    let digits = text.trim().strip_prefix('a').unwrap_or(text.trim());
    digits.parse().ok().filter(|id| *id != ROOT)
}

/// One agent's place in its tree. Cloning shares the tree.
#[derive(Clone)]
pub struct Scope {
    pub(crate) tree: Arc<AgentTree>,
    pub(crate) me: AgentId,
}

impl Scope {
    pub(crate) fn is_root(&self) -> bool {
        self.me == ROOT
    }

    /// Charges what request `n` of `turn` cost against the tokens reserved for it: what the
    /// provider reported, else (a response that reported nothing) all of it, except a request
    /// that failed before any output, which cost nothing.
    pub(crate) fn settle(&self, turn: &Turn, n: u32, reserved: u32) {
        let used = turn
            .requests
            .iter()
            .find(|r| r.request == n)
            .map_or(u64::from(reserved), |r| {
                match (r.usage.output, &r.failure) {
                    (Some(output), _) => output,
                    (None, Some(f)) if !f.partial => 0,
                    (None, _) => u64::from(reserved),
                }
            });
        self.tree.settle_request(self.me, reserved, used);
        if let Some(r) = turn.requests.iter().find(|r| r.request == n) {
            self.tree.add_usage(self.me, &r.usage);
        }
    }

    /// Charges a response's calls to the tree; the ones past its budget are refused. True if
    /// any was.
    pub(crate) fn charge(&self, rec: &mut Recorder, calls: &[u32]) -> Result<bool, String> {
        let allowed = self.tree.charge_calls(self.me, calls.len() as u32) as usize;
        let refused = &calls[allowed.min(calls.len())..];
        let why = "Not run: the agent tree's tool-call budget is used up.";
        reject_all(rec, refused, why).map(|_| !refused.is_empty())
    }

    /// Stops this agent's subtree and waits for it to end (idempotent).
    pub(crate) fn wind_down(&self) {
        self.tree.wind_down(self.me);
    }
}
