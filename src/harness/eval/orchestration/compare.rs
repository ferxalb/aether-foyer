//! Phase II single-agent execution against the complete multi-agent harness, on two fixed
//! workloads, both graded by the same verifier (the project's test script passes, the file is
//! exactly the fixed one, the turn completed, the user's approvals were the expected ones).
//!
//! * `small`: a task that needs no delegation. The multi-agent harness must behave as the
//!   single-agent one does (same requests, same calls, no agent records, same bytes sent).
//! * `wide`: a survey of three files before the fix. A single agent reads them in one batch;
//!   the multi-agent run delegates one read to each of three agents. The scripted provider takes
//!   a fixed time per request, so delegation shows in wall time, and costs more requests.
//!
//! Reported separately and never mixed: tokens the (scripted) provider *reported*, tokens Foyer
//! *estimated* (one per three bytes of what was sent), the share of each conversation that
//! stayed a byte-identical prefix (what a provider cache could reuse), wall time, requests
//! in the provider at once, and the process's peak RSS. The reported counts are fixed numbers
//! per scripted response: they test that every agent is counted once, they are not billed
//! tokens. Provider token counts and cache hits exist only in an opt-in `--live` run.
//! None of this measures a live model; efficiency numbers are never gates.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use serde_json::{Value, json};

use super::brain::{Brain, REPORTED_INPUT, REPORTED_OUTPUT, is_child, round, task};
use super::world::totals_json;
use crate::harness::agents::TreeLimits;
use crate::harness::eval::tasks::{edit, test_command};
use crate::harness::fixture_repo::{FIXED, FixtureRepo};
use crate::harness::provider::{Cancel, ModelRequest};
use crate::harness::scripted::{Reply, answer, tools};
use crate::harness::testkit::{Answer, ScriptedUser, run};
use crate::harness::turn_loop::Limits;
use crate::work::turn::Turn;
use crate::work::turn_event::Outcome;

/// Stand-in model latency per request.
const DELAY_MS: u64 = 30;
const FILES: [&str; 3] = ["AGENTS.md", "notes/todo.md", "lib/math.sh"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Small,
    Wide,
}

pub(super) struct Measured {
    verified: bool,
    requests: usize,
    root_calls: usize,
    agents: usize,
    agent_records: usize,
    reported_input: Option<u64>,
    reported_output: Option<u64>,
    estimated_tokens: u64,
    /// Bytes of tool definitions in the turn's own first request.
    tool_definition_bytes: usize,
    prefix_reuse_mean: f64,
    wall_ms: f64,
    peak_concurrency: usize,
    runtime_totals: Option<Value>,
}

impl Measured {
    fn json(&self) -> Value {
        json!({"verified": self.verified, "requests": self.requests, "root_tool_calls": self.root_calls,
            "agents": self.agents, "agent_records": self.agent_records,
            "reported_by_provider": {"input": self.reported_input, "output": self.reported_output,
                "note": "fixed numbers per scripted response, not billed tokens"},
            "estimated_input_tokens": self.estimated_tokens,
            "tool_definition_bytes_per_request": self.tool_definition_bytes,
            "prefix_reuse_mean": self.prefix_reuse_mean, "wall_ms": self.wall_ms,
            "peak_concurrent_requests": self.peak_concurrency,
            "runtime_totals": self.runtime_totals})
    }
}

fn read(id: &'static str, path: &str) -> (&'static str, &'static str, Value) {
    (id, "read_file", json!({ "path": path }))
}

fn spawn(id: &'static str, path: &str) -> (&'static str, &'static str, Value) {
    (
        id,
        "spawn_agent",
        json!({"task": format!("read {path} and summarize it")}),
    )
}

fn await_a(id: &'static str, agent: &str) -> (&'static str, &'static str, Value) {
    (
        id,
        "await_agent",
        json!({"agent": agent, "timeout_secs": 30}),
    )
}

/// What the turn's own agent says, by round. `delegate` starts agents for the survey.
fn root_script(work: Work, delegate: bool, round: usize) -> Reply {
    let finish = |at: usize| match at {
        0 => tools("Fixing it.", &[edit("e1")]),
        1 => tools("Verifying.", &[test_command("t1")]),
        _ => answer("`add` subtracted instead of adding; fixed and the tests pass."),
    };
    match (work, delegate, round) {
        (Work::Small, _, 0) => tools("Looking.", &[("l1", "list_files", json!({}))]),
        (Work::Small, _, 1) => tools("Testing.", &[test_command("t0")]),
        (Work::Small, _, r) => finish(r - 2),
        (Work::Wide, false, 0) => tools(
            "Reading.",
            &[
                read("r1", FILES[0]),
                read("r2", FILES[1]),
                read("r3", FILES[2]),
            ],
        ),
        (Work::Wide, false, r) => finish(r - 1),
        (Work::Wide, true, 0) => tools(
            "Delegating.",
            &[
                spawn("s1", FILES[0]),
                spawn("s2", FILES[1]),
                spawn("s3", FILES[2]),
            ],
        ),
        (Work::Wide, true, 1) => tools(
            "Waiting.",
            &[
                await_a("w1", "a1"),
                await_a("w2", "a2"),
                await_a("w3", "a3"),
            ],
        ),
        (Work::Wide, true, r) => finish(r - 2),
    }
}

fn brain(work: Work, delegate: bool) -> Arc<Brain> {
    Brain::new(DELAY_MS, move |r: &ModelRequest| {
        if is_child(r) {
            let path = task(r)
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
            return match round(r) {
                0 => tools("", &[read("c1", &path)]),
                _ => answer(&format!("summary of {path}")),
            };
        }
        root_script(work, delegate, round(r))
    })
}

/// Approvals the task takes: every command and edit is asked, once.
fn approvals(work: Work) -> usize {
    match work {
        Work::Small => 3,
        Work::Wide => 2,
    }
}

/// What the tool definitions add to every request of a conversation.
fn tool_bytes(r: &ModelRequest) -> usize {
    r.tools
        .iter()
        .map(|t| t.name.len() + t.description.len() + t.schema.to_string().len())
        .sum()
}

fn flat(r: &ModelRequest) -> String {
    let mut s = r.system.clone();
    for m in &r.messages {
        s.push_str(&m.to_string());
        s.push(',');
    }
    s
}

/// Mean share of a conversation's request that is the start of its next one, over every
/// conversation (requests grouped by their first message).
fn prefix_reuse(requests: &[ModelRequest]) -> f64 {
    let mut shares = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for r in requests {
        let key = r.messages[0].to_string();
        let now = flat(r);
        if let Some(slot) = seen.iter_mut().find(|(k, _)| *k == key) {
            let common = slot
                .1
                .bytes()
                .zip(now.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            shares.push(common as f64 / slot.1.len().max(1) as f64);
            slot.1 = now;
        } else {
            seen.push((key, now));
        }
    }
    shares.iter().sum::<f64>() / shares.len().max(1) as f64
}

fn verify(repo: &FixtureRepo, turn: &Turn, asked: usize, expected: usize) -> bool {
    let tests = Command::new(crate::terminal::posix_sh())
        .arg("test.sh")
        .current_dir(&repo.root)
        .output()
        .is_ok_and(|o| o.status.success());
    let completed = turn.outcome.as_ref().map(|o| o.0) == Some(Outcome::Completed);
    tests && repo.read("lib/math.sh") == FIXED && completed && asked == expected
}

fn measured(brain: &Brain, turn: &Turn, wall_ms: f64) -> Measured {
    let requests = brain.requests();
    let usage = turn.tree_usage();
    let agent_records = turn.agents.len() * 2;
    Measured {
        verified: false,
        requests: requests.len(),
        root_calls: turn.calls.len(),
        agents: turn.agents.len(),
        agent_records,
        reported_input: usage.input,
        reported_output: usage.output,
        estimated_tokens: requests.iter().map(|r| flat(r).len() as u64 / 3).sum(),
        tool_definition_bytes: requests.first().map_or(0, tool_bytes),
        prefix_reuse_mean: prefix_reuse(&requests),
        wall_ms,
        peak_concurrency: brain.peak(),
        runtime_totals: None,
    }
}

// Both profiles run in folders whose names have the same length: the project path is part of
// what is sent, so a longer name would change the bytes compared.
fn single(base: &Path, work: Work) -> Result<Measured, String> {
    let name = format!("o-cmp-s-{}", work as u8);
    let repo = FixtureRepo::create(base, &name).map_err(|e| e.to_string())?;
    let brain = brain(work, false);
    let user = ScriptedUser::new(vec![Answer::Allow, Answer::Allow, Answer::Allow]);
    let started = std::time::Instant::now();
    let r = run(
        brain.clone(),
        repo.root.clone(),
        "Fix the add function.",
        user,
        Limits::default(),
        None,
        &Cancel::default(),
    );
    let wall = crate::harness::eval::perf::ms(started);
    let mut m = measured(&brain, r.turn(), wall);
    m.verified = verify(&repo, r.turn(), r.user.asked.len(), approvals(work));
    repo.remove();
    Ok(m)
}

fn multi(base: &Path, work: Work) -> Result<Measured, String> {
    let brain = brain(work, work == Work::Wide);
    let name = format!("o-cmp-m-{}", work as u8);
    let tree = TreeLimits::default();
    let w = {
        let user = ScriptedUser::new(vec![Answer::Allow, Answer::Allow, Answer::Allow]);
        super::world::run_tree(
            base,
            &name,
            brain.clone(),
            (tree, Limits::default()),
            crate::harness::agents::Routing::default(),
            user,
            &Cancel::default(),
        )?
    };
    let mut m = measured(&brain, w.turn(), w.wall_ms);
    m.verified = verify(&w.repo, w.turn(), w.user.asked.len(), approvals(work));
    m.runtime_totals = Some(totals_json(&w.totals));
    // The journal's aggregate and the runtime's totals must agree (each agent counted once).
    let journal_input = w.turn().tree_usage().input;
    let runtime_input = w.totals.input;
    if journal_input != runtime_input {
        m.verified = false;
    }
    Ok(m)
}

/// The workloads and their pairs, as measured now.
pub struct Comparison {
    pub small: (Measured, Measured),
    pub wide: (Measured, Measured),
}

pub fn run_all(base: &Path) -> Result<Comparison, String> {
    Ok(Comparison {
        small: (single(base, Work::Small)?, multi(base, Work::Small)?),
        wide: (single(base, Work::Wide)?, multi(base, Work::Wide)?),
    })
}

impl Comparison {
    /// Facts that must hold whatever the numbers are.
    pub fn gates(&self) -> Vec<(&'static str, bool)> {
        let (s1, m1) = &self.small;
        let (s2, m2) = &self.wide;
        vec![
            (
                "both profiles verify the small task",
                s1.verified && m1.verified,
            ),
            (
                "both profiles verify the wide task",
                s2.verified && m2.verified,
            ),
            (
                "without delegation the multi-agent harness is the single-agent turn (same requests, calls, bytes sent; no agent records)",
                s1.requests == m1.requests
                    && s1.root_calls == m1.root_calls
                    && s1.estimated_tokens == m1.estimated_tokens
                    && m1.agent_records == 0,
            ),
            (
                "delegation counts every agent once (reported tokens = requests x the scripted report)",
                m2.reported_input == Some(m2.requests as u64 * REPORTED_INPUT)
                    && m2.reported_output == Some(m2.requests as u64 * REPORTED_OUTPUT),
            ),
            (
                "the wide task ran its agents side by side",
                m2.peak_concurrency >= 2,
            ),
        ]
    }

    pub fn json(&self) -> Value {
        let pair = |p: &(Measured, Measured)| json!({"single_agent_phase_ii": p.0.json(), "multi_agent": p.1.json()});
        json!({"small_task_no_delegation_needed": pair(&self.small), "wide_survey_delegated": pair(&self.wide)})
    }
}
