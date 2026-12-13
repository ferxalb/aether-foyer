//! Helpers for the agent tests: a provider that answers by who is asking, and a runner for
//! one tree over a fixture project. Everything is scripted; nothing here says how a live model
//! behaves.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Routing, Totals, TreeLimits, run_root_with};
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
    endpoint: &'static str,
}

impl Brain {
    pub fn new(decide: impl Fn(&ModelRequest) -> Reply + Send + Sync + 'static) -> Arc<Self> {
        Self::gated(0, decide)
    }

    /// A provider of the same kind that lives at another endpoint.
    pub fn at(
        endpoint: &'static str,
        decide: impl Fn(&ModelRequest) -> Reply + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            endpoint,
            ..Arc::try_unwrap(Self::gated(0, decide))
                .ok()
                .expect("one owner")
        })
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
            endpoint: "scripted",
        })
    }

    pub fn requests(&self) -> Vec<ModelRequest> {
        self.seen.lock().unwrap().clone()
    }

    /// The most sub-agent requests in the provider at the same moment.
    pub fn peak(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }
}

impl Provider for Brain {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn endpoint(&self) -> String {
        self.endpoint.into()
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        self.seen.lock().unwrap().push(request.clone());
        if !is_child(request) {
            Scripted::new(vec![(self.decide)(request)]).stream(request, cancel, out);
            return;
        }
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        if self.gate > 0 && round(request) == 0 {
            let start = Instant::now();
            while self.peak() < self.gate && start.elapsed() < Duration::from_secs(5) {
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
    /// What the whole tree used, each agent counted once.
    pub totals: Totals,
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
    user: ScriptedUser,
    cancel: &Cancel,
) -> Tree {
    run_tree_routed(name, brain, tree, limits, Routing::default(), user, cancel)
}

pub(super) fn run_tree_routed(
    name: &str,
    brain: Arc<Brain>,
    tree: TreeLimits,
    limits: Limits,
    routing: Routing,
    mut user: ScriptedUser,
    cancel: &Cancel,
) -> Tree {
    let repo = FixtureRepo::create(&std::env::temp_dir(), name).unwrap();
    let mut journal = MemoryJournal::new(WorkSession::new(SessionId(1), project(&repo.root), 0));
    let setup = TurnSetup {
        attachments: Default::default(),
        session: SessionId(1),
        project: project(&repo.root),
        step: journal.session.next_step_id(),
        text: "investigate the project".into(),
        provider: brain,
        model: "fixture-model".into(),
        effort: None,
        root: repo.root.clone(),
        shell: crate::terminal::posix_sh().into(),
        earlier: Vec::new(),
        instructions: Vec::new(),
        limits,
    };
    let ran = run_root_with(setup, tree, routing, &mut journal, &mut user, cancel);
    let (ended, totals) = match ran {
        Ok((ended, totals)) => (Ok(ended), totals),
        Err(e) => (Err(e), Totals::default()),
    };
    Tree {
        ended,
        totals,
        journal,
        user,
        repo,
    }
}

/// What the model read for call `n` (1-based) of the turn's own agent: its result, or why it
/// was not run.
pub(super) fn read_by_root(t: &Tree, n: usize) -> String {
    let c = &t.turn().calls[n - 1];
    match (&c.result, &c.state) {
        (Some(r), _) => r.clone(),
        (None, crate::work::turn::CallState::Rejected(why)) => why.clone(),
        (None, other) => format!("{other:?}"),
    }
}

/// The answer agent `n` ended with.
pub(super) fn answer_of(t: &Tree, n: u32) -> String {
    t.turn()
        .agents
        .iter()
        .find(|a| a.agent == n)
        .and_then(|a| a.end.as_ref())
        .map(|e| e.result.clone())
        .expect("the agent ended")
}

pub(super) fn call(
    id: &'static str,
    tool: &'static str,
    input: Value,
) -> (&'static str, &'static str, Value) {
    (id, tool, input)
}

pub(super) fn tasks(id: &'static str, input: Value) -> (&'static str, &'static str, Value) {
    call(id, "agent_tasks", input)
}

pub(super) fn message(
    id: &'static str,
    to: &str,
    text: &str,
) -> (&'static str, &'static str, Value) {
    call(id, "agent_message", json!({"to": to, "text": text}))
}

pub(super) fn inbox(id: &'static str) -> (&'static str, &'static str, Value) {
    call(id, "agent_inbox", json!({}))
}
