//! Concurrency widths for parallel reads (cut 005.3.2). Runs batches of real retrieval calls
//! (the harness's own `search_text`, `list_files` and `read_file` adapters) through the
//! harness's own ordered window (`src/harness/tools/ordered.rs`) at widths 1, 2, 4 and 8, the
//! way the turn loop admits and collects them: wait for a free slot, take the results that are
//! next in order and finished, submit; at the end take the rest in order. One batch is one
//! model response's calls.
//!
//! Timed: one whole batch, from the first submission to the last result collected in order.
//! Each width gets one warm-up batch and `samples` timed batches, interleaved round-robin
//! across widths so drift on the runner affects every width alike. Every result is compared
//! byte for byte with width 1. `selected` is the smallest width whose p50 is within
//! [`EFFECTIVE`] of the fastest width's p50 in every workload.

use std::time::Instant;

use serde_json::{Value, json};

use crate::fixture::{ABSENT, COMMON, Repo, SCOPE, SYMBOL, TAIL};
use crate::harness::provider::Cancel;
use crate::ordered::Window;
use crate::paths::Root;
use crate::report::nearest_rank;

pub const WIDTHS: [usize; 4] = [1, 2, 4, 8];
/// A width is effective when its p50 is at most this factor above the fastest width's.
pub const EFFECTIVE: f64 = 1.10;

#[derive(Clone)]
enum Call {
    Search(&'static str, &'static str),
    List(&'static str, u32),
    Read(String),
}

fn run(root: &Root, call: &Call, cancel: &Cancel) -> Result<String, String> {
    let options = crate::search::Options::default();
    match call {
        Call::Search(query, path) => crate::search::search(root, query, path, &options, cancel),
        Call::List(path, depth) => crate::files::list(root, path, *depth, cancel),
        Call::Read(path) => crate::files::read(root, path, 1, 400, cancel),
    }
}

fn source(m: u32, f: u32) -> Call {
    Call::Read(format!("src/module_{m}/file_{f}.rs"))
}

/// Batches shaped like a model's exploring responses.
fn workloads() -> Vec<(&'static str, Vec<Call>)> {
    let explore = vec![
        Call::Search(SYMBOL, "."),
        Call::List(".", 2),
        Call::Search(COMMON, "src"),
        source(9, 4),
        Call::Search(TAIL, "."),
        Call::List("src", 2),
        source(3, 7),
        Call::Search(SYMBOL, SCOPE),
    ];
    let searches = vec![
        Call::Search(SYMBOL, "."),
        Call::Search(ABSENT, "."),
        Call::Search(TAIL, "."),
        Call::Search("HashMap", "src"),
        Call::Search("wrapping_mul", "."),
        Call::Search("assert!", "tests"),
        Call::Search(ABSENT, "src"),
        Call::Search("guide", "docs"),
    ];
    let reads = (0..8).map(|i| source(i * 2, i)).collect();
    let pair = vec![Call::Search(SYMBOL, "."), source(9, 4)];
    vec![
        ("explore_8", explore),
        ("searches_8", searches),
        ("reads_8", reads),
        ("search_and_read_2", pair),
        // A response with one call: what running it through a worker costs over width 1.
        ("read_1", vec![source(9, 4)]),
        ("search_1", vec![Call::Search(SYMBOL, SCOPE)]),
    ]
}

/// One batch through the window, results in proposal order.
fn batch(
    root: &Root,
    calls: &[Call],
    width: usize,
    cancel: &Cancel,
) -> Vec<Result<String, String>> {
    let mut out = Vec::with_capacity(calls.len());
    std::thread::scope(|s| {
        let mut window = Window::new(s, width);
        for call in calls {
            window
                .make_room(|result| {
                    out.push(result);
                    Ok::<(), ()>(())
                })
                .unwrap();
            window.submit(move || run(root, call, cancel));
        }
        while let Some(result) = window.next() {
            out.push(result);
        }
    });
    out
}

pub fn run_all(repo: &Repo, samples: usize, revision: &str) -> Value {
    let root = Root::new(&repo.root).expect("root");
    let cancel = Cancel::default();
    let mut selected = 1;
    let mut cases = Vec::new();
    for (name, calls) in workloads() {
        let reference = batch(&root, &calls, 1, &cancel);
        assert!(reference.iter().all(Result::is_ok), "{name}: {reference:?}");
        let mut times = vec![Vec::with_capacity(samples); WIDTHS.len()];
        let mut identical = vec![true; WIDTHS.len()];
        for round in 0..=samples {
            for (i, &width) in WIDTHS.iter().enumerate() {
                let start = Instant::now();
                let results = batch(&root, &calls, width, &cancel);
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                identical[i] &= results == reference;
                if round > 0 {
                    times[i].push(ms);
                }
            }
        }
        let p50: Vec<f64> = times.iter().map(|t| nearest_rank(t, 50)).collect();
        let best = p50.iter().copied().fold(f64::INFINITY, f64::min);
        let effective = WIDTHS
            .iter()
            .zip(&p50)
            .find(|(_, p)| **p <= best * EFFECTIVE)
            .map_or(1, |(w, _)| *w);
        selected = selected.max(effective);
        let widths: Vec<Value> = WIDTHS
            .iter()
            .enumerate()
            .map(|(i, width)| {
                json!({
                    "width": width,
                    "p50_ms": p50[i],
                    "p95_ms": nearest_rank(&times[i], 95),
                    "speedup_p50": p50[0] / p50[i],
                    "results_identical": identical[i],
                    "samples_ms": times[i],
                })
            })
            .collect();
        cases.push(json!({
            "name": name,
            "calls": calls.len(),
            "result_bytes": reference.iter().flatten().map(String::len).sum::<usize>(),
            "smallest_effective_width": effective,
            "widths": widths,
        }));
    }
    json!({
        "revision": revision,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "logical_cpus": std::thread::available_parallelism().map_or(0, usize::from),
        "samples": samples,
        "effective_within": EFFECTIVE,
        "fixture": {"files": repo.files.len(), "bytes": repo.total_bytes()},
        "cases": cases,
        "selected": selected,
    })
}
