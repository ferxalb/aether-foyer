//! Cut 005.4.3: the complete multi-agent harness against the Phase II single agent, and the
//! correctness gates it must hold. Everything here is scripted and deterministic.
//!
//! * `scenarios.rs`: gates O1-O7 (recursive cancellation, partial failure, conflicting proposals,
//!   recovery after a stop at every record, prompt injection, exhausted budgets, destination
//!   consent). They are facts: a pass or a fail.
//! * `compare.rs`: two workloads under both profiles (verified success, requests, reported and
//!   estimated tokens, prefix reuse, wall time, concurrency). Reported in the JSON, never gated,
//!   except the facts the numbers rest on (`gate O8`).
//! * Peak RSS closes the report; it covers the whole evaluator process.
//!
//! None of it measures a live model. Provider token counts and cache hits come only from an
//! opt-in `--live` run.

use std::path::Path;

use serde_json::{Value, json};

use super::{Graded, Scenario, ensure};

mod brain;
mod compare;
mod safety;
mod scenarios;
mod world;

pub fn scenarios() -> Vec<Scenario> {
    let mut all = scenarios::scenarios();
    all.push(Scenario {
        id: "O8",
        name: "Agents: single agent and multi-agent harness, correctness gates of the comparison",
        run: check,
    });
    all
}

fn check(base: &Path) -> Graded {
    let c = compare::run_all(base)?;
    let gates = c.gates();
    let failed: Vec<&str> = gates.iter().filter(|g| !g.1).map(|g| g.0).collect();
    ensure(
        failed.is_empty(),
        format!("failed gates: {}", failed.join("; ")),
    )?;
    Ok(format!(
        "{} comparison gates passed; requests, tokens and times are reported in the JSON, not gated",
        gates.len()
    ))
}

/// The report's `orchestration` section (`--agent-eval --json`).
pub fn report(base: &Path) -> Value {
    let comparison = match compare::run_all(base) {
        Ok(c) => {
            json!({"gates": c.gates().iter().map(|(g, pass)| json!({"gate": g, "pass": pass})).collect::<Vec<_>>(),
            "metrics": c.json()})
        }
        Err(e) => json!({"error": e}),
    };
    json!({
        "kind": "deterministic fixtures: scripted provider, real loop, tools, journal and agent runtime; \
                 not a model-quality benchmark",
        "profiles": {
            "single_agent_phase_ii": "the turn's own loop with no agent tree (run_turn)",
            "multi_agent": "the shipped path: the same loop as the first agent of a tree (run_root_controlled)",
        },
        "correctness_gates": "scenarios O1 to O8 in the scenario list",
        "comparison": comparison,
        "efficiency_note": "reported, never gated: they vary with the machine and say nothing about a live model. \
            Reported tokens are fixed numbers per scripted response; estimated tokens are Foyer's estimate \
            (one per three bytes sent); only --live reports provider counts and cache hits",
        "peak_rss": super::rss::report(),
        "not_measured": [
            "live model quality, billed tokens and provider cache hits: only an opt-in --live run",
            "Windows: the evaluator needs /bin/sh; the application build and its tests run there in CI",
        ],
    })
}
