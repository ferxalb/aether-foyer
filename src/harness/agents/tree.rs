//! The shared state of one tree of agents: identities, parentage, budgets, states and the
//! condition agents wait on. One mutex guards all of it, and nothing is held across a wait on
//! anything else, so no lock order exists to get wrong.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::budget::{self, Allowance, TreeLimits};
use super::capability::Capability;
use super::roster::Roster;
use super::route::{Config, Routing};
use super::shared::Shared;
use super::usage::Totals;
use super::{AgentId, ROOT, name};
use crate::harness::provider::{Cancel, Provider};
use crate::harness::turn_loop::{Instructions, Limits};
use crate::work::ids::SessionId;
use crate::work::session::ProjectRef;
use crate::work::turn_event::{Outcome, Usage};

const WAIT: Duration = Duration::from_millis(50);

/// What every agent of a tree shares with the turn that started it.
pub struct Base {
    pub session: SessionId,
    pub project: ProjectRef,
    pub provider: Arc<dyn Provider>,
    pub model: String,
    pub effort: Option<String>,
    pub root: PathBuf,
    pub shell: PathBuf,
    pub instructions: Vec<Instructions>,
    pub wall_clock: Duration,
    pub routing: Routing,
}

/// How an agent ended.
pub struct Finished {
    pub outcome: Outcome,
    pub reason: String,
    pub result: String,
}

pub(super) enum State {
    Running,
    Ended(Finished),
}

#[derive(Clone, Copy, Default)]
pub(super) struct Spent {
    pub(super) requests: u32,
    pub(super) calls: u32,
    pub(super) tokens: u64,
}

pub(super) struct Node {
    pub(super) parent: AgentId,
    pub(super) depth: u32,
    pub(super) call: u32,
    pub(super) task: String,
    capability: Capability,
    cancel: Cancel,
    granted: Allowance,
    allowance: Allowance,
    pub(super) spent: Spent,
    /// What the provider reported for this agent's own requests (never its descendants').
    pub(super) usage: Totals,
    /// The provider, model and effort this agent runs on.
    pub(super) config: Config,
    pub(super) state: State,
    pub(super) spawn_journaled: bool,
    pub(super) end_journaled: bool,
    handle: Option<JoinHandle<()>>,
}

pub(super) struct Inner {
    pub(super) nodes: Vec<Node>,
    shared: Shared,
    spawned: u32,
    /// Agents other than the turn's own that have not ended.
    running: u32,
    /// Observations of running agents so far (see `TreeLimits::max_polls`).
    polls: u32,
}

/// What a starting agent needs, copied out of the tree.
pub struct Job {
    pub config: Config,
    pub task: String,
    pub depth: u32,
    pub cancel: Cancel,
    pub limits: Limits,
}

pub struct AgentTree {
    pub(super) limits: TreeLimits,
    pub(super) base: Base,
    inner: Mutex<Inner>,
    changed: Condvar,
}

/// Whether `target` is a strict descendant of `ancestor`.
fn within(nodes: &[Node], ancestor: AgentId, target: AgentId) -> bool {
    let mut at = target;
    while at != ROOT {
        at = nodes[at as usize].parent;
        if at == ancestor {
            return true;
        }
    }
    false
}

impl AgentTree {
    /// A tree whose agent `0` is the turn itself, holding the whole pool.
    pub fn new(limits: TreeLimits, base: Base, cancel: Cancel) -> Arc<Self> {
        let pool = Allowance::pool(&limits);
        let config = Config {
            provider: base.provider.clone(),
            model: base.model.clone(),
            effort: base.effort.clone(),
        };
        let root = Node {
            parent: ROOT,
            depth: 0,
            call: 0,
            task: String::new(),
            capability: Capability::Full,
            cancel,
            granted: pool,
            allowance: pool,
            spent: Spent::default(),
            usage: Totals::default(),
            config,
            state: State::Running,
            spawn_journaled: true,
            end_journaled: true,
            handle: None,
        };
        Arc::new(Self {
            limits,
            base,
            inner: Mutex::new(Inner {
                nodes: vec![root],
                shared: Shared::default(),
                spawned: 0,
                running: 0,
                polls: 0,
            }),
            changed: Condvar::new(),
        })
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn capability(&self, me: AgentId) -> Capability {
        self.lock().nodes[me as usize].capability
    }

    /// Whether `me` may start agents at its depth.
    pub fn can_delegate(&self, me: AgentId) -> bool {
        self.lock().nodes[me as usize].depth < self.limits.max_depth
    }

    /// Reserves one model request and up to `max_tokens` output tokens for `me`; returns the
    /// tokens reserved (the request's `max_tokens`), or why `me` has nothing left.
    pub fn reserve_request(&self, me: AgentId, max_tokens: u32) -> Result<u32, String> {
        let mut g = self.lock();
        let n = &mut g.nodes[me as usize];
        if n.allowance.requests == 0 {
            return Err(format!(
                "The agent tree's model-request budget for {} is used up.",
                name(me)
            ));
        }
        if n.allowance.tokens == 0 {
            return Err(format!(
                "The agent tree's output-token budget for {} is used up.",
                name(me)
            ));
        }
        let reserved = u64::from(max_tokens).min(n.allowance.tokens);
        n.allowance.requests -= 1;
        n.allowance.tokens -= reserved;
        n.spent.requests += 1;
        Ok(u32::try_from(reserved).unwrap_or(max_tokens))
    }

    /// Returns what a request did not use of what it reserved, and charges the rest.
    pub fn settle_request(&self, me: AgentId, reserved: u32, used: u64) {
        let used = used.min(u64::from(reserved));
        let mut g = self.lock();
        let n = &mut g.nodes[me as usize];
        n.allowance.tokens += u64::from(reserved) - used;
        n.spent.tokens += used;
    }

    /// Charges up to `want` tool calls; returns how many fit.
    pub fn charge_calls(&self, me: AgentId, want: u32) -> u32 {
        let mut g = self.lock();
        let n = &mut g.nodes[me as usize];
        let got = want.min(n.allowance.calls);
        n.allowance.calls -= got;
        n.spent.calls += got;
        got
    }

    /// Registers a new agent of `me`, reserving everything it needs before it runs, or says
    /// why it cannot. Nothing waits: a spawn that does not fit is refused.
    pub fn reserve_child(
        &self,
        me: AgentId,
        call: u32,
        task: &str,
        (requests, calls): (Option<u32>, Option<u32>),
        route: Option<&str>,
    ) -> Result<AgentId, String> {
        let mut g = self.lock();
        let inner = &mut *g;
        let parent = &inner.nodes[me as usize];
        if let Some(stop) = parent.cancel.stop() {
            return Err(stop.reason().into());
        }
        let limits = &self.limits;
        if parent.depth + 1 > limits.max_depth {
            return Err(format!(
                "the depth limit of {} is reached",
                limits.max_depth
            ));
        }
        if inner.spawned >= limits.max_spawns {
            return Err(format!(
                "the limit of {} agents is reached",
                limits.max_spawns
            ));
        }
        if inner.running >= limits.max_concurrency {
            return Err(format!(
                "{} agents are already running (the limit); await or cancel one first",
                inner.running
            ));
        }
        let config = self.base.routing.resolve(&parent.config, route)?;
        let slice = budget::slice(limits, &parent.allowance, requests, calls)?;
        let depth = parent.depth + 1;
        let capability = parent.capability.for_child();
        let parent = &mut inner.nodes[me as usize];
        parent.allowance.take(slice);
        let cancel = parent.cancel.child(None);
        let id = inner.nodes.len() as AgentId;
        inner.nodes.push(Node {
            parent: me,
            depth,
            call,
            task: task.into(),
            capability,
            cancel,
            granted: slice,
            allowance: slice,
            spent: Spent::default(),
            usage: Totals::default(),
            config,
            state: State::Running,
            spawn_journaled: false,
            end_journaled: false,
            handle: None,
        });
        inner.spawned += 1;
        inner.running += 1;
        Ok(id)
    }

    pub fn job(&self, id: AgentId) -> Job {
        let g = self.lock();
        let n = &g.nodes[id as usize];
        Job {
            config: n.config.clone(),
            task: n.task.clone(),
            depth: n.depth,
            cancel: n.cancel.clone(),
            limits: Limits {
                max_requests: n.granted.requests,
                max_calls: n.granted.calls,
                wall_clock: self.base.wall_clock,
                ..Limits::default()
            },
        }
    }

    pub fn attach(&self, id: AgentId, handle: JoinHandle<()>) {
        self.lock().nodes[id as usize].handle = Some(handle);
    }

    /// Records how agent `id` ended and returns its unused allowance to its parent. Once only.
    pub fn finish(&self, id: AgentId, finished: Finished) {
        let mut g = self.lock();
        let inner = &mut *g;
        let n = &mut inner.nodes[id as usize];
        if !matches!(n.state, State::Running) {
            return;
        }
        let (parent, rest) = (n.parent, std::mem::take(&mut n.allowance));
        n.state = State::Ended(finished);
        inner.nodes[parent as usize].allowance.add(rest);
        inner.running = inner.running.saturating_sub(1);
        inner.shared.agent_ended(id);
        drop(g);
        self.changed.notify_all();
    }

    fn descendant(nodes: &[Node], me: AgentId, target: AgentId) -> Result<(), String> {
        if (target as usize) < nodes.len() && within(nodes, me, target) {
            Ok(())
        } else {
            Err(format!(
                "{} is not an agent you started; you can only use your own agents.",
                name(target)
            ))
        }
    }

    pub fn status(&self, me: AgentId, target: Option<AgentId>) -> Result<String, String> {
        let mut g = self.lock();
        let ids: Vec<AgentId> = match target {
            Some(t) => {
                Self::descendant(&g.nodes, me, t)?;
                vec![t]
            }
            None => (1..g.nodes.len() as AgentId)
                .filter(|i| within(&g.nodes, me, *i))
                .collect(),
        };
        if ids.is_empty() {
            return Ok("You have not started any agents.".into());
        }
        if ids
            .iter()
            .any(|i| matches!(g.nodes[*i as usize].state, State::Running))
        {
            self.poll(&mut g)?;
        }
        Ok(ids
            .iter()
            .map(|id| line(&g.nodes[*id as usize], *id))
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// Counts one observation of a running agent; refused once the tree's limit is used up, so
    /// a model cannot poll without bound by varying its input.
    fn poll(&self, g: &mut Inner) -> Result<(), String> {
        if g.polls >= self.limits.max_polls {
            return Err(format!(
                "Not checked: the limit of {} status checks and timed-out waits is used up. \
                 Await an agent without a short timeout, or cancel it.",
                self.limits.max_polls
            ));
        }
        g.polls += 1;
        Ok(())
    }

    /// Waits for `target` (one of `me`'s descendants) to end, for `timeout`, or until `cancel`
    /// stops the caller. Returns how it ended and its answer, or that it still runs.
    pub fn await_agent(
        &self,
        me: AgentId,
        target: AgentId,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<String, String> {
        let started = Instant::now();
        let mut g = self.lock();
        Self::descendant(&g.nodes, me, target)?;
        loop {
            if let State::Ended(f) = &g.nodes[target as usize].state {
                return Ok(format!(
                    "{} {}{}\n{}",
                    name(target),
                    f.outcome.name(),
                    if f.reason.is_empty() {
                        String::new()
                    } else {
                        format!(": {}", f.reason)
                    },
                    f.result
                ));
            }
            if let Some(stop) = cancel.stop() {
                return Err(format!("Stopped waiting: {}", stop.reason()));
            }
            let left = timeout.saturating_sub(started.elapsed());
            if left.is_zero() {
                self.poll(&mut g)?;
                return Ok(format!(
                    "{} is still running after {}s. Await it again, check agent_status, or \
                     cancel it.",
                    name(target),
                    timeout.as_secs()
                ));
            }
            g = self
                .changed
                .wait_timeout(g, left.min(WAIT))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Asks `target` (and so its whole subtree) to stop.
    pub fn cancel_agent(&self, me: AgentId, target: AgentId) -> Result<String, String> {
        let g = self.lock();
        Self::descendant(&g.nodes, me, target)?;
        let n = &g.nodes[target as usize];
        Ok(match n.state {
            State::Running => {
                n.cancel.request();
                format!(
                    "Asked {} to stop. It ends at its next step; await it to see how.",
                    name(target)
                )
            }
            State::Ended(_) => format!("{} had already ended.", name(target)),
        })
    }

    /// The user stops agent `target` and so its whole subtree (the turn's own agent is stopped
    /// with the turn, never from here). False if there is no such running agent.
    pub fn cancel_for_user(&self, target: AgentId) -> bool {
        let g = self.lock();
        match g.nodes.get(target as usize) {
            Some(n) if target != ROOT && matches!(n.state, State::Running) => {
                n.cancel.request();
                true
            }
            _ => false,
        }
    }

    /// Stops `me`'s agents and waits until every one of them, at any depth, has ended and
    /// its thread is joined. Agents cannot be started under a stopped agent, so the set only
    /// shrinks once this has asked.
    pub fn wind_down(&self, me: AgentId) {
        let mut g = self.lock();
        for n in g.nodes.iter().skip(1).filter(|n| n.parent == me) {
            n.cancel.request();
        }
        let running = |g: &Inner| {
            (1..g.nodes.len() as AgentId).any(|i| {
                within(&g.nodes, me, i) && matches!(g.nodes[i as usize].state, State::Running)
            })
        };
        while running(&*g) {
            g = self
                .changed
                .wait_timeout(g, WAIT)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        let inner = &mut *g;
        let ids: Vec<AgentId> = (1..inner.nodes.len() as AgentId)
            .filter(|i| within(&inner.nodes, me, *i))
            .collect();
        let handles: Vec<JoinHandle<()>> = ids
            .into_iter()
            .filter_map(|i| inner.nodes[i as usize].handle.take())
            .collect();
        drop(g);
        for handle in handles {
            let _ = handle.join();
        }
    }

    /// Runs `f` on what the agents share, atomically, with who is in the tree and who still runs.
    pub(super) fn with_shared<R>(&self, f: impl FnOnce(&mut Shared, &Roster) -> R) -> R {
        let mut g = self.lock();
        let parents = g.nodes.iter().map(|n| n.parent).collect();
        let running = (0..g.nodes.len())
            .map(|i| i == 0 || matches!(g.nodes[i].state, State::Running))
            .collect();
        f(&mut g.shared, &Roster::new(parents, running))
    }

    /// Adds what the provider reported for one of `me`'s own requests.
    pub fn add_usage(&self, me: AgentId, usage: &Usage) {
        self.lock().nodes[me as usize].usage.add_usage(usage);
    }

    /// What the whole tree used, each agent counted once: its own requests, calls and tokens.
    pub fn totals(&self) -> Totals {
        let g = self.lock();
        let mut all = Totals::default();
        for n in &g.nodes {
            let mut own = n.usage;
            own.requests = n.spent.requests;
            own.calls = n.spent.calls;
            own.charged_output = n.spent.tokens;
            all.add(&own);
        }
        all
    }
}

fn line(n: &Node, id: AgentId) -> String {
    let state = match &n.state {
        State::Running => "running".to_string(),
        State::Ended(f) => f.outcome.name().to_string(),
    };
    let more = match &n.state {
        State::Ended(f) if !f.reason.is_empty() => format!(" ({})", f.reason),
        _ => String::new(),
    };
    format!(
        "{} · {state}{more} · depth {} · charged {} of {} requests, {} of {} calls, {} of {} \
         output tokens",
        name(id),
        n.depth,
        n.spent.requests,
        n.granted.requests,
        n.spent.calls,
        n.granted.calls,
        n.spent.tokens,
        n.granted.tokens,
    )
}
