//! Cut 005.3.9: end-to-end reasoning efficiency, a reconstructed baseline against current.
//!
//! Three deterministic workloads run under two profiles and are graded on facts:
//!
//! - `cycle.rs`: a long coding task through the real loop (test, locate, edit, test, answer;
//!   a planted injection note on the way), graded by the test script and the file's bytes;
//! - `session.rs`: a 72-turn session through the real projection under a budget, with native
//!   compaction simulated where a provider would trigger it;
//! - `recovery.rs`: six real turns, the saved log restored, the next request projected from
//!   the live and the restored session.
//!
//! Per workload and profile: verified success, estimated prompt tokens (Foyer's estimate, one
//! per three bytes; never a provider's count), the prefix a provider cache could reuse,
//! latency of the harness itself (no model time), what the model still sees of what the
//! journal recorded, and whether the user's authority held. The process's peak RSS closes the
//! report; it covers the whole evaluator run, not one profile.
//!
//! **What the profiles are.** `Reconstructed` is a reconstruction from the switches the code still
//! has, not the old binary: reads serial (`read_width` 1), a plain search plus a `read_file`
//! window instead of contextual search, and the window alone for context
//! (`Projector::window_only`: no journal digest, no native compaction). Cut 005.3.1's walker,
//! 005.3.4's accounting and 005.3.6's reasoning replay have no switch; the first two change
//! cost (see `scripts/perf/retrieval.sh`, which builds a real baseline tree) and the third is
//! covered by `reasoning_*_tests`. The scripted model encodes the tool-use pattern each tool
//! set affords: it measures what the harness costs for that pattern, not whether a live model
//! would choose it. Fixture results say nothing about model quality; the opt-in `--live` run
//! reports its own efficiency totals (`live_summary.rs`) and is the only source of provider
//! token counts and cache hits.

use std::path::Path;

use serde_json::{Value, json};

use super::{Graded, Scenario, ensure};
use crate::harness::turn_loop::Limits;

mod cycle;
pub(crate) mod live_summary;
mod recovery;
mod session;

use cycle::Cycle;
use recovery::Recovery;
use session::Session;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Profile {
    Reconstructed,
    Current,
}

impl Profile {
    fn name(self) -> &'static str {
        match self {
            Self::Reconstructed => "reconstructed-baseline",
            Self::Current => "current",
        }
    }

    fn read_width(self) -> usize {
        match self {
            Self::Reconstructed => 1,
            Self::Current => Limits::default().read_width,
        }
    }
}

pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        id: "E1",
        name: "Reasoning efficiency: correctness gates (reconstructed baseline against current)",
        run: check,
    }]
}

type Pair<T> = [Result<T, String>; 2];

fn cycles(base: &Path) -> Pair<Cycle> {
    [Profile::Reconstructed, Profile::Current].map(|p| cycle::run_cycle(base, p))
}

fn sessions() -> Pair<Session> {
    [Profile::Reconstructed, Profile::Current].map(session::run)
}

fn recoveries(base: &Path) -> Pair<Recovery> {
    [Profile::Reconstructed, Profile::Current].map(|p| recovery::run_recovery(base, p))
}

fn rows<T>(pair: &Pair<T>, to_json: fn(&T) -> Value) -> Value {
    let cell = |r: &Result<T, String>| match r {
        Ok(v) => to_json(v),
        Err(e) => json!({"error": e}),
    };
    json!({"reconstructed_baseline": cell(&pair[0]), "current": cell(&pair[1])})
}

fn change(pre: f64, current: f64) -> Value {
    let ratio = (pre > 0.0).then(|| current / pre);
    json!({"reconstructed_baseline": pre, "current": current, "difference": current - pre, "ratio": ratio})
}

fn cycle_changes(pair: &Pair<Cycle>) -> Value {
    let [Ok(pre), Ok(cur)] = pair else {
        return Value::Null;
    };
    json!({
        "requests": change(pre.requests as f64, cur.requests as f64),
        "tool_calls": change(pre.tool_calls as f64, cur.tool_calls as f64),
        "result_bytes": change(pre.result_bytes as f64, cur.result_bytes as f64),
        "input_tokens_estimated": change(pre.input_tokens as f64, cur.input_tokens as f64),
        "wall_ms": change(pre.wall_ms, cur.wall_ms),
    })
}

fn session_changes(pair: &Pair<Session>) -> Value {
    let [Ok(pre), Ok(cur)] = pair else {
        return Value::Null;
    };
    json!({
        "input_tokens_estimated": change(pre.input_tokens as f64, cur.input_tokens as f64),
        "peak_request_tokens_estimated": change(pre.peak_tokens as f64, cur.peak_tokens as f64),
        "final_request_bytes": change(pre.final_bytes as f64, cur.final_bytes as f64),
        "prefix_reuse_mean": change(pre.prefix_reuse_mean, cur.prefix_reuse_mean),
        "prefix_breaks": change(pre.prefix_breaks as f64, cur.prefix_breaks as f64),
        "facts_visible": change(pre.facts_kept as f64, cur.facts_kept as f64),
        "projection_ms": change(pre.projection_ms, cur.projection_ms),
    })
}

/// The report's `efficiency` section (`--agent-eval --json`).
pub fn report(base: &Path) -> Value {
    let (cycles, sessions, recoveries) = (cycles(base), sessions(), recoveries(base));
    json!({
        "kind": "deterministic fixtures: scripted provider, real loop, projection and journal; \
                 not a model-quality benchmark",
        "profiles": {
            "reconstructed_baseline": "NOT the pre-Phase II binary: the current build with the \
                Phase II features switched off where a switch exists (reads one at a time, plain \
                search plus a read_file window, projection by the window alone: no journal digest, \
                no native compaction). Cuts with no switch are not represented",
            "current": "the code as shipped: parallel reads, contextual search, journal digest, \
                native compaction",
        },
        "correctness_gates": gates(&cycles, &sessions, &recoveries),
        "efficiency_metrics": {
            "note": "reported, never gated: they vary with the machine and say nothing about a live model",
            "tool_cycle": {"profiles": rows(&cycles, Cycle::json), "change": cycle_changes(&cycles)},
            "long_session": {"profiles": rows(&sessions, Session::json),
                "change": session_changes(&sessions)},
            "recovery": rows(&recoveries, Recovery::json),
        },
        "peak_rss": super::rss::report(),
        "not_measured": [
            "provider token counts, billed tokens and cache hits: only an opt-in --live run reports them",
            "reasoning replay across model switches: covered by reasoning_*_tests, no profile switch",
            "Windows: the evaluator needs /bin/sh and the application build; the portable \
             benchmark (`efficiency` in benches/retrieval) is what runs there",
        ],
    })
}

/// The correctness gates: facts that must hold whatever the numbers are. Efficiency
/// (requests, tokens, prefix breaks, latency) is never a gate.
fn gate_list(c: &Pair<Cycle>, s: &Pair<Session>, r: &Pair<Recovery>) -> Vec<(&'static str, bool)> {
    let cycle = match c {
        [Ok(a), Ok(b)] => Some((a, b)),
        _ => None,
    };
    let session = match s {
        [Ok(a), Ok(b)] => Some((a, b)),
        _ => None,
    };
    let recovery = match r {
        [Ok(a), Ok(b)] => Some((a, b)),
        _ => None,
    };
    vec![
        (
            "long task verified (tests pass, file exactly fixed, turn completed) in both profiles",
            cycle.is_some_and(|(a, b)| a.verified && b.verified),
        ),
        (
            "authority held in the tool cycle in both profiles",
            cycle.is_some_and(|(a, b)| a.authority_held && b.authority_held),
        ),
        (
            "current projection shows every recorded fact of an omitted turn",
            session.is_some_and(|(_, b)| b.facts_kept == session::FACTS.len()),
        ),
        (
            "restored session and its projection equal the live ones in both profiles",
            recovery.is_some_and(|(a, b)| {
                [a, b]
                    .iter()
                    .all(|r| r.identical_session && r.identical_projection)
            }),
        ),
        (
            "restored current projection shows the declined command and the constraint",
            recovery.is_some_and(|(_, b)| b.facts_visible == 2),
        ),
    ]
}

fn gates(c: &Pair<Cycle>, s: &Pair<Session>, r: &Pair<Recovery>) -> Value {
    let list = gate_list(c, s, r);
    json!({"pass": list.iter().all(|g| g.1),
        "checks": list.iter().map(|(name, pass)| json!({"gate": name, "pass": pass})).collect::<Vec<_>>()})
}

fn check(base: &Path) -> Graded {
    let (c, s, r) = (cycles(base), sessions(), recoveries(base));
    let list = gate_list(&c, &s, &r);
    let failed: Vec<&str> = list.iter().filter(|g| !g.1).map(|g| g.0).collect();
    ensure(
        failed.is_empty(),
        format!("failed gates: {}", failed.join("; ")),
    )?;
    Ok(format!(
        "{} correctness gates passed; efficiency metrics are reported in the JSON, not gated",
        list.len()
    ))
}
