//! One tree of agents run over a fixture project, with everything the scenarios grade.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use super::brain::Brain;
use crate::harness::agents::{Routing, Totals, TreeLimits, run_root_with};
use crate::harness::eval::perf::ms;
use crate::harness::fixture_repo::FixtureRepo;
use crate::harness::journal::MemoryJournal;
use crate::harness::provider::Cancel;
use crate::harness::testkit::{ScriptedUser, project};
use crate::harness::turn_loop::{Ended, Instructions, Limits, TurnSetup};
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn::{AgentEnd, Turn};
use crate::work::turn_event::Outcome;

pub struct World {
    pub ended: Result<Ended, String>,
    pub totals: Totals,
    pub journal: MemoryJournal,
    pub user: ScriptedUser,
    pub repo: FixtureRepo,
    pub wall_ms: f64,
}

impl Drop for World {
    fn drop(&mut self) {
        self.repo.remove();
    }
}

impl World {
    pub fn turn(&self) -> &Turn {
        self.journal
            .session
            .steps()
            .iter()
            .rev()
            .find_map(|s| s.turn())
            .expect("a turn was recorded")
    }

    pub fn lines(&self) -> Vec<String> {
        self.journal
            .session
            .export_jsonl()
            .lines()
            .map(str::to_string)
            .collect()
    }

    pub fn completed(&self) -> bool {
        self.ended
            .as_ref()
            .is_ok_and(|e| e.outcome == Outcome::Completed)
    }

    /// How agent `n` ended, if it did.
    pub fn end_of(&self, n: u32) -> Option<&AgentEnd> {
        self.turn()
            .agents
            .iter()
            .find(|a| a.agent == n)?
            .end
            .as_ref()
    }

    /// What call `n` (1-based) of the turn's own agent returned, or why it was not run.
    pub fn call_text(&self, n: usize) -> String {
        let Some(c) = self.turn().calls.get(n - 1) else {
            return String::new();
        };
        match (&c.result, &c.state) {
            (Some(r), _) => r.clone(),
            (None, other) => format!("{other:?}"),
        }
    }
}

/// Runs `text` as the first agent of a tree on `brain`.
pub fn run_tree(
    base: &Path,
    name: &str,
    brain: Arc<Brain>,
    (tree, limits): (TreeLimits, Limits),
    routing: Routing,
    mut user: ScriptedUser,
    cancel: &Cancel,
) -> Result<World, String> {
    let repo = FixtureRepo::create(base, name).map_err(|e| e.to_string())?;
    let mut journal = MemoryJournal::new(WorkSession::new(SessionId(1), project(&repo.root), 0));
    let setup = TurnSetup {
        attachments: Default::default(),
        session: SessionId(1),
        project: project(&repo.root),
        step: journal.session.next_step_id(),
        text: "Fix the add function.".into(),
        provider: brain,
        model: "fixture-model".into(),
        effort: None,
        root: repo.root.clone(),
        shell: crate::terminal::posix_sh().into(),
        earlier: Vec::new(),
        // As the single-agent runner does, so both profiles send the same bytes.
        instructions: std::fs::read_to_string(repo.root.join("AGENTS.md"))
            .map(|text| {
                vec![Instructions {
                    path: "AGENTS.md".into(),
                    text,
                    truncated: false,
                }]
            })
            .unwrap_or_default(),
        limits,
    };
    let started = Instant::now();
    let ran = run_root_with(setup, tree, routing, &mut journal, &mut user, cancel);
    let wall_ms = ms(started);
    let (ended, totals) = match ran {
        Ok((ended, totals)) => (Ok(ended), totals),
        Err(e) => (Err(e), Totals::default()),
    };
    Ok(World {
        ended,
        totals,
        journal,
        user,
        repo,
        wall_ms,
    })
}

/// The plain case: default limits, no routes, nobody to answer.
pub fn plain(
    base: &Path,
    name: &str,
    brain: Arc<Brain>,
    tree: TreeLimits,
) -> Result<World, String> {
    run_tree(
        base,
        name,
        brain,
        (tree, Limits::default()),
        Routing::default(),
        ScriptedUser::default(),
        &Cancel::default(),
    )
}

pub fn totals_json(t: &Totals) -> Value {
    json!({"requests": t.requests, "calls": t.calls, "charged_output_tokens": t.charged_output,
        "reported_input": t.input, "reported_output": t.output,
        "reported_cache_read": t.cache_read, "reported_cache_write": t.cache_write})
}
