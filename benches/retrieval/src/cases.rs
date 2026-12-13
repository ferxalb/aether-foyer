//! The measured cases, run against the adapters of the tree under test.

use std::collections::HashSet;
use std::time::Instant;

use serde_json::{Value, json};

use crate::fixture::{ABSENT, COMMON, Repo, SCOPE, SYMBOL, TAIL};
use crate::harness::provider::Cancel;
use crate::paths::Root;
use crate::report::{Io, nearest_rank};

/// One `search_text` call through the tree's adapter: the only thing that is timed.
#[cfg(not(feature = "baseline"))]
fn search(root: &Root, query: &str, path: &str) -> String {
    let options = crate::search::Options::default();
    crate::search::search(root, query, path, &options, &Cancel::default()).expect("search")
}

#[cfg(feature = "baseline")]
fn search(root: &Root, query: &str, path: &str) -> String {
    crate::files::search(root, query, path, &Cancel::default()).expect("search")
}

/// What one call reads, established outside the timed and OS-counted calls.
#[cfg(not(feature = "baseline"))]
fn io(root: &Root, query: &str, path: &str) -> Io {
    let options = crate::search::Options::default();
    let (_, stats) =
        crate::search::run(root, query, path, &options, &Cancel::default()).expect("search");
    Io {
        entries: stats.entries,
        files: stats.files,
        bytes: stats.bytes,
        method: "adapter counters",
    }
}

#[cfg(feature = "baseline")]
fn io(root: &Root, query: &str, path: &str) -> Io {
    crate::baseline::replay(root, query, path)
}

fn list(root: &Root, path: &str, depth: u32) -> String {
    crate::files::list(root, path, depth, &Cancel::default()).expect("list")
}

pub fn run_all(repo: &Repo, samples: usize, label: &str, revision: &str) -> Value {
    let root = Root::new(&repo.root).expect("root");
    let searches = [
        ("symbol_repo", SYMBOL, "."),
        ("symbol_scoped", SYMBOL, SCOPE),
        ("common_repo", COMMON, "."),
        ("absent_repo", ABSENT, "."),
        ("tail_repo", TAIL, "."),
    ];
    let mut cases: Vec<Value> = searches
        .iter()
        .map(|(name, query, path)| search_case(repo, &root, samples, name, query, path))
        .collect();
    cases.push(list_case(&root, samples));
    json!({
        "label": label,
        "revision": revision,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "samples": samples,
        "fixture": {"files": repo.files.len(), "bytes": repo.total_bytes()},
        "cases": cases,
    })
}

/// One warm-up, then `samples` timed calls.
fn timed(samples: usize, mut call: impl FnMut() -> String) -> (String, Vec<f64>) {
    let mut text = call();
    let times = (0..samples)
        .map(|_| {
            let start = Instant::now();
            text = call();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    (text, times)
}

fn search_case(
    repo: &Repo,
    root: &Root,
    samples: usize,
    name: &str,
    query: &str,
    path: &str,
) -> Value {
    let (text, times) = timed(samples, || search(root, query, path));
    // The OS counters bracket one plain adapter call; the counts are taken separately.
    let before = crate::report::os_reads();
    search(root, query, path);
    let after = crate::report::os_reads();
    let io = io(root, query, path);
    let truth: HashSet<(String, usize)> = repo.truth(query, path).into_iter().collect();
    let returned = returned(&text);
    let relevant = returned.iter().filter(|hit| truth.contains(*hit)).count();
    let claims_complete = claims_complete(&text);
    let is_complete = relevant == truth.len() && relevant == returned.len();
    json!({
        "name": name,
        "tool": "search_text",
        "query": query,
        "path": path,
        "p50_ms": nearest_rank(&times, 50),
        "p95_ms": nearest_rank(&times, 95),
        "samples_ms": times,
        "result_bytes": text.len(),
        "returned": returned.len(),
        "relevant_total": truth.len(),
        "relevant_returned": relevant,
        "precision": ratio(relevant, returned.len()),
        "recall": ratio(relevant, truth.len()),
        "claims_complete": claims_complete,
        "is_complete": is_complete,
        "false_complete_claim": claims_complete && !is_complete,
        "entries": io.entries,
        "files_read": io.files,
        "bytes_read": io.bytes,
        "io_method": io.method,
        "os_read_bytes": after.zip(before).map(|(a, b)| a.0 - b.0),
        "os_read_calls": after.zip(before).map(|(a, b)| a.1 - b.1),
        "status_line": text.lines().last(),
    })
}

fn list_case(root: &Root, samples: usize) -> Value {
    let (text, times) = timed(samples, || list(root, ".", 3));
    json!({
        "name": "list_root_depth3",
        "tool": "list_files",
        "path": ".",
        "p50_ms": nearest_rank(&times, 50),
        "p95_ms": nearest_rank(&times, 95),
        "samples_ms": times,
        "result_bytes": text.len(),
        "returned": text.lines().count(),
    })
}

/// The `(path, line)` pairs of `path:line: text` result lines, `/`-separated.
fn returned(text: &str) -> Vec<(String, usize)> {
    let line = regex::Regex::new(r"^(.+?):(\d+): ").unwrap();
    text.lines()
        .filter_map(|l| line.captures(l))
        .map(|c| (c[1].replace('\\', "/"), c[2].parse().unwrap()))
        .collect()
}

/// Whether the text presents itself as exhaustive: the candidate says so explicitly; the old
/// tool did by the absence of its `[stopped …]` markers.
fn claims_complete(text: &str) -> bool {
    match text.lines().last() {
        Some(last) if last.starts_with("[complete") => true,
        Some(last) if last.starts_with("[incomplete") => false,
        _ => !text.contains("\n[stopped"),
    }
}

fn ratio(part: usize, whole: usize) -> Option<f64> {
    (whole > 0).then(|| part as f64 / whole as f64)
}
