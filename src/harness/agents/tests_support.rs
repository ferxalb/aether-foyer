//! Helpers for the agent tests: a provider that answers by who is asking, and a runner for
//! one tree over a fixture project. Everything is scripted; nothing here says how a live model
//! behaves.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{TreeLimits, run_root};
use crate::harness::fixture_repo::FixtureRepo;
use crate::harness::journal::MemoryJournal;
use crate::harness::provider::{Cancel, Completion, ModelRequest, Provider, StreamEvent};
use crate::harness::scripted::{Reply, Scripted, answer, tools};
use crate::harness::testkit::{ScriptedUser, project};
use crate::harness::turn_loop::{Ended, Limits, TurnSetup};
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn::Turn;
use crate::work::turn_event::Usage;

pub(super) type Decide = Box<dyn Fn(&ModelRequest) -> Reply + Send + Sync>;

/// A provider whose reply is a function of the request, so agents running at the same time
/// each get their own script. `gate` holds every sub-agent's first request until that many are
/// in the provider at once (or five seconds pass), which proves they ran side by side.
pub(super) struct Brain {
    decide: Decide,
    seen: Mutex<Vec<ModelRequest>>,
    active: AtomicUsize,
    peak: AtomicUsize,
    gate: usize,
}

impl Brain {
    pub fn new(decide: impl Fn(&ModelRequest) -> Reply + Send + Sync + 'static) -> Arc<Self> {
        Self::gated(0, decide)
    }

    pub fn gated(
        gate: usize,
        decide: impl Fn(&ModelRequest) -> Reply + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            decide: Box::new(decide),
            seen: Mutex::new(Vec::new()),
            active: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            gate,
        })
    }

    pub fn requests(&self) -> Vec<ModelRequest> {
        self.seen.lock().unwrap().clone()
    }

    /// The most requests in the provider at the same moment.
    pub fn peak(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }
}

impl Provider for Brain {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        self.seen.lock().unwrap().push(request.clone());
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        if self.gate > 0 && is_child(request) && round(request) == 0 {
            let start = Instant::now();
            while self.active.load(Ordering::SeqCst) < self.gate
                && start.elapsed() < Duration::from_secs(5)
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Scripted::new(vec![(self.decide)(request)]).stream(request, cancel, out);
        self.active.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) fn is_child(r: &ModelRequest) -> bool {
    r.messages[0].to_string().contains("read-only sub-agent")
}

/// Assistant messages already in the conversation: 0 for an agent's first request.
pub(super) fn round(r: &ModelRequest) -> usize {
    r.messages
        .iter()
        .filter(|m| m["role"] == "assistant")
        .count()
}

/// The task a sub-agent was given (`Task: ...`, up to the end of the text).
pub(super) fn task(r: &ModelRequest) -> String {
    let all = r.messages[0].to_string();
    let from = all.find("Task: ").map_or(0, |i| i + 6);
    all[from..]
        .split('"')
        .next()
        .unwrap_or_default()
        .to_string()
}

/// The text of the tool results sent with this request.
pub(super) fn results(r: &ModelRequest) -> String {
    r.messages.last().map(|m| m.to_string()).unwrap_or_default()
}

pub(super) fn spawn(id: &'static str, task: &str) -> (&'static str, &'static str, Value) {
    (id, "spawn_agent", json!({ "task": task }))
}

pub(super) fn await_a(id: &'static str, agent: &str) -> (&'static str, &'static str, Value) {
    (
        id,
        "await_agent",
        json!({ "agent": agent, "timeout_secs": 30 }),
    )
}

pub(super) fn cancel_a(id: &'static str, agent: &str) -> (&'static str, &'static str, Value) {
    (id, "cancel_agent", json!({ "agent": agent }))
}

/// A response that ends the agent's turn and reports `output` output tokens.
pub(super) fn answer_using(text: &str, output: u64) -> Reply {
    let Reply::Events(mut events) = answer(text) else {
        unreachable!()
    };
    if let Some(StreamEvent::Completed(Completion { usage, .. })) = events.last_mut() {
        *usage = Usage {
            output: Some(output),
            ..Usage::default()
        };
    }
    Reply::Events(events)
}

/// A response that asks for `calls` and reports `output` output tokens.
pub(super) fn tools_using(calls: &[(&str, &str, Value)], output: u64) -> Reply {
    let mut reply = tools("", calls);
    if let Reply::Events(events) = &mut reply
        && let Some(StreamEvent::Completed(done)) = events.last_mut()
    {
        done.usage.output = Some(output);
    }
    reply
}

pub(super) struct Tree {
    pub ended: Result<Ended, String>,
    pub journal: MemoryJournal,
    pub user: ScriptedUser,
    pub repo: FixtureRepo,
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.repo.remove();
    }
}

impl Tree {
    pub fn turn(&self) -> &Turn {
        self.journal
            .session
            .steps()
            .iter()
            .rev()
            .find_map(|s| s.turn())
            .expect("a turn was recorded")
    }

    /// The recorded lines of the session, as stored.
    pub fn lines(&self) -> Vec<String> {
        self.journal
            .session
            .export_jsonl()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

pub(super) fn run_tree(
    name: &str,
    brain: Arc<Brain>,
    tree: TreeLimits,
    limits: Limits,
    cancel: &Cancel,
) -> Tree {
    run_tree_as(name, brain, tree, limits, ScriptedUser::default(), cancel)
}

pub(super) fn run_tree_as(
    name: &str,
    brain: Arc<Brain>,
    tree: TreeLimits,
    limits: Limits,
    mut user: ScriptedUser,
    cancel: &Cancel,
) -> Tree {
    let repo = FixtureRepo::create(&std::env::temp_dir(), name).unwrap();
    let mut journal = MemoryJournal::new(WorkSession::new(SessionId(1), project(&repo.root), 0));
    let setup = TurnSetup {
        session: SessionId(1),
        project: project(&repo.root),
        step: journal.session.next_step_id(),
        text: "investigate the project".into(),
        provider: brain,
        model: "fixture-model".into(),
        effort: None,
        root: repo.root.clone(),
        shell: "/bin/sh".into(),
        earlier: Vec::new(),
        instructions: Vec::new(),
        limits,
    };
    let ended = run_root(setup, tree, &mut journal, &mut user, cancel);
    Tree {
        ended,
        journal,
        user,
        repo,
    }
}
