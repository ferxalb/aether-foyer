//! End-to-end efficiency of long evidence-gathering sessions (cut 005.3.9), from the harness's
//! own adapters and `context_window.rs`, so it runs on macOS, Windows and Linux.
//!
//! Each workflow of `workflows.rs` is one *turn* of a model session: the real adapters
//! gather the evidence of a task, and the turn's size is what they returned. A 120-turn session
//! cycles over the tasks, and the real window selection decides which earlier turns each
//! request still carries under the default budget. Three profiles:
//!
//! - `reconstructed_baseline`: `search_text` then `read_file` of each file the search named, one call at
//!   a time (width 1): what a model had before contextual search and parallel reads;
//! - `parallel_reads`: search then one `read_file` window per match, at the loop's width;
//! - `current`: one contextual `search_text`, at the loop's width.
//!
//! Reported per profile: verified success (every task's evidence shown in the results), tool
//! calls and result bytes, tool latency (p50/p95 of the summed wall time of each turn's
//! batches; no model time), and over the session the estimated prompt tokens, how many of them
//! a provider cache could reuse (a request's prompt is a prefix of the next while the window
//! start stays put; after it moves only the system prompt and tools are reused), how often
//! the window moved, and the process's peak RSS. Tokens are the harness's estimate (one per
//! three bytes), never a provider's count. Compaction, the journal digest and authority need
//! the whole crate and are measured by the evaluator (`--agent-eval`), not here.

use std::path::Path;

use serde_json::{Value, json};

use crate::context_window::{Sizes, Window};
use crate::fixture::Repo;
use crate::harness::provider::Cancel;
use crate::paths::Root;
use crate::report::nearest_rank;
use crate::workflows::{READ_WIDTH, Task, covered, tasks, workflow};

const FIXED: u64 = 6_000;
const BUDGET: u64 = 128_000;
/// The omission note's estimate in `context_window.rs` (`NOTE`), which it keeps private.
const NOTE: u64 = 64;
const TURNS: usize = 120;
/// Bytes of the model's text around its calls: the user's request, a response's own text with
/// its call, the final answer.
const OPENING: usize = 300;
const STUB: usize = 120;
const ANSWER: usize = 600;

struct Profile {
    name: &'static str,
    workflow: &'static str,
    width: usize,
}

const PROFILES: [Profile; 3] = [
    Profile {
        name: "reconstructed_baseline",
        workflow: "search_read_file",
        width: 1,
    },
    Profile {
        name: "parallel_reads",
        workflow: "search_read_window",
        width: READ_WIDTH,
    },
    Profile {
        name: "current",
        workflow: "contextual",
        width: READ_WIDTH,
    },
];

fn tokens(bytes: usize) -> u64 {
    bytes.div_ceil(3) as u64
}

#[derive(Default, Debug, PartialEq)]
struct Model {
    requests: usize,
    input: u64,
    reusable: u64,
    /// Requests whose window start differs from the request before.
    breaks: usize,
    /// Earlier turns left out of the last request.
    left_out: usize,
}

/// The prompt of every request of a session of `turns`, with the real window selection.
fn model(turns: &[Sizes]) -> Result<Model, String> {
    let window = Window::new(turns, FIXED, BUDGET);
    let full = |t: &Sizes| t.opening + t.requests.iter().map(|r| r.1).sum::<u64>();
    let mut m = Model::default();
    let mut previous: Option<(usize, u64)> = None;
    for (k, turn) in turns.iter().enumerate() {
        let mut within = turn.opening;
        for (request, size) in &turn.requests {
            let skip = window
                .skip(k, Some(*request))
                .ok_or_else(|| format!("turn {k} does not fit the budget"))?;
            let note = if skip > 0 { NOTE } else { 0 };
            let kept: u64 = turns[skip..k].iter().map(full).sum();
            let prompt = FIXED + note + kept + within;
            let moved = previous.is_some_and(|(start, _)| start != skip);
            m.reusable += match previous {
                Some((start, before)) if start == skip => before.min(prompt),
                _ => FIXED.min(prompt),
            };
            m.breaks += usize::from(moved);
            m.input += prompt;
            m.requests += 1;
            m.left_out = skip;
            previous = Some((skip, prompt));
            within += size;
        }
    }
    Ok(m)
}

/// One workflow's turn: the search response, the reads' response when there are reads, and
/// the answer.
fn sizes(texts: &[(Option<String>, String)]) -> Sizes {
    let bytes =
        |t: &[(Option<String>, String)]| t.iter().map(|(_, text)| text.len()).sum::<usize>();
    let mut requests = vec![(1, tokens(STUB + texts[0].1.len()))];
    if texts.len() > 1 {
        let reads = &texts[1..];
        requests.push((2, tokens(STUB * reads.len() + bytes(reads))));
    }
    requests.push((requests.len() as u32 + 1, tokens(ANSWER)));
    Sizes {
        opening: tokens(OPENING),
        requests,
    }
}

struct Measured {
    row: Value,
    sizes: Sizes,
    complete: bool,
}

fn measure(root: &Root, task: &Task, profile: &Profile, samples: usize) -> Measured {
    let cancel = Cancel::default();
    let mut times = Vec::with_capacity(samples);
    let mut last = None;
    for round in 0..=samples {
        let outcome = workflow(root, task, profile.workflow, &cancel, profile.width);
        if round > 0 {
            times.push(outcome.ms);
        }
        last = Some(outcome);
    }
    let outcome = last.expect("at least the warm-up round ran");
    let hits = covered(task, &outcome);
    let row = json!({
        "task": task.name,
        "tool_calls": outcome.calls,
        "result_bytes": outcome.texts.iter().map(|t| t.1.len()).sum::<usize>(),
        "evidence_covered": hits,
        "evidence_lines": task.evidence.len(),
        "p50_ms": nearest_rank(&times, 50),
        "p95_ms": nearest_rank(&times, 95),
    });
    Measured {
        row,
        sizes: sizes(&outcome.texts),
        complete: hits == task.evidence.len(),
    }
}

fn session(measured: &[Measured]) -> Value {
    let cycle: Vec<Sizes> = (0..TURNS)
        .map(|i| measured[i % measured.len()].sizes.clone())
        .collect();
    match model(&cycle) {
        Ok(m) => json!({"turns": TURNS, "budget": BUDGET, "requests": m.requests,
            "input_tokens_estimated": m.input, "reusable_prefix_tokens": m.reusable,
            "reusable_share": m.reusable as f64 / m.input.max(1) as f64,
            "window_breaks": m.breaks, "earlier_turns_left_out": m.left_out}),
        Err(e) => json!({"error": e}),
    }
}

pub fn run_all(repo: &Repo, dir: &Path, samples: usize, revision: &str) -> Value {
    let all = tasks(repo, dir);
    let profiles: Vec<Value> = PROFILES
        .iter()
        .map(|profile| {
            let measured: Vec<Measured> = all
                .iter()
                .map(|task| {
                    let root = Root::new(&task.root).expect("root");
                    measure(&root, task, profile, samples)
                })
                .collect();
            json!({
                "profile": profile.name, "workflow": profile.workflow, "read_width": profile.width,
                "verified_success": measured.iter().all(|m| m.complete),
                "tasks": measured.iter().map(|m| m.row.clone()).collect::<Vec<_>>(),
                "session": session(&measured),
            })
        })
        .collect();
    json!({
        "revision": revision,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "logical_cpus": std::thread::available_parallelism().map_or(0, usize::from),
        "samples": samples,
        "note": "tokens are the harness's estimate, not a provider's count; tool time only",
        "profiles": profiles,
        "peak_rss": crate::rss::report(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(request_tokens: u64) -> Sizes {
        Sizes {
            opening: 10,
            requests: vec![(1, request_tokens), (2, 20)],
        }
    }

    #[test]
    fn a_session_that_fits_keeps_its_window_and_reuses_each_prompt_as_a_prefix() {
        let turns = vec![turn(100); 10];
        let m = model(&turns).unwrap();
        assert_eq!((m.requests, m.breaks, m.left_out), (20, 0, 0));
        // Every request after the first reuses the one before it whole.
        assert!(m.reusable > m.input / 2, "{m:?}");
    }

    #[test]
    fn a_session_that_outgrows_the_budget_moves_its_window_and_loses_the_prefix() {
        let turns = vec![turn(30_000); 20];
        let m = model(&turns).unwrap();
        assert!(m.left_out > 0 && m.breaks > 0, "{m:?}");
        let fits = model(&vec![turn(100); 20]).unwrap();
        assert!(
            m.reusable * fits.input < fits.reusable * m.input,
            "{m:?} {fits:?}"
        );
    }

    #[test]
    fn a_turn_larger_than_the_budget_is_an_error_not_a_panic() {
        assert!(model(&[turn(BUDGET)]).is_err());
    }

    #[test]
    fn turn_sizes_follow_the_workflow_shape() {
        let search_only = vec![(None, "x".repeat(300))];
        assert_eq!(sizes(&search_only).requests.len(), 2);
        let with_reads = vec![(None, "x".repeat(300)), (Some("a".into()), "y".repeat(900))];
        let s = sizes(&with_reads);
        assert_eq!(s.requests.len(), 3);
        assert_eq!(s.requests[2].0, 3);
        assert!(s.requests[1].1 > s.requests[0].1);
    }
}
