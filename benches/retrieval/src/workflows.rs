//! Search-plus-read workflows against contextual search (cut 005.3.3), on identical tasks.
//!
//! Each task asks for the code around every match of a query: its *evidence* is a fixed set of
//! lines per match (for example a call, the signature above it and the lines up to the closing
//! brace), taken from the fixture's own contents. Four workflows gather it with the harness's
//! own adapters, the way a model would over successive responses:
//!
//! - `search_only`: one `search_text` call, no context.
//! - `search_read_file`: that search, then one `read_file` (defaults) per file it named.
//! - `search_read_window`: that search, then one `read_file` per match, covering the same
//!   lines as the contextual search (`start = n - k`, `lines = 2k + 1`).
//! - `contextual`: one `search_text` call with `context_lines = k`.
//!
//! A response's calls run through the harness's ordered window at the turn loop's width.
//! Reported per workflow: evidence coverage (an evidence line counts when a result shows that
//! line, under its own path and number, with its text), result bytes, tool calls and the tool
//! time (nearest-rank p50/p95 of the batches' summed wall time; model time between responses
//! is not included). Workflows are timed round-robin after one warm-up round.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{Value, json};

use crate::fixture::{Repo, SYMBOL, TAIL};
use crate::harness::provider::Cancel;
use crate::ordered::Window;
use crate::paths::Root;
use crate::report::nearest_rank;
use crate::search::{Options, run, search};

/// `parallel::READ_WIDTH` in `src/harness/parallel.rs`, which the benchmark cannot import.
pub(crate) const READ_WIDTH: usize = 8;
const WORKFLOWS: [&str; 4] = [
    "search_only",
    "search_read_file",
    "search_read_window",
    "contextual",
];

pub(crate) struct Task {
    pub(crate) name: &'static str,
    pub(crate) root: PathBuf,
    query: &'static str,
    path: &'static str,
    /// `context_lines` of the contextual search, and the read window's radius.
    k: usize,
    /// `(path, line, text)` the answer needs.
    pub(crate) evidence: Vec<(String, usize, String)>,
}

#[derive(Clone)]
enum Call {
    Search {
        context: usize,
    },
    Read {
        path: String,
        start: u32,
        lines: u32,
    },
}

/// The evidence of `query` in `scope`: for each matching line `n` of a tracked file, its lines
/// `n - before ..= n + after` that are not blank, trimmed.
fn evidence(
    repo: &Repo,
    query: &str,
    scope: &str,
    before: usize,
    after: usize,
) -> Vec<(String, usize, String)> {
    let mut out = Vec::new();
    let inside = |p: &str| scope == "." || p == scope || p.starts_with(&format!("{scope}/"));
    for file in repo.files.iter().filter(|f| !f.excluded && inside(&f.path)) {
        let text = String::from_utf8_lossy(&file.bytes);
        let lines: Vec<&str> = text.lines().collect();
        for (n, _) in lines.iter().enumerate().filter(|(_, l)| l.contains(query)) {
            let range = n.saturating_sub(before)..(n + after + 1).min(lines.len());
            for i in range {
                let wanted = (file.path.clone(), i + 1, lines[i].trim().to_string());
                if !wanted.2.is_empty() && !out.contains(&wanted) {
                    out.push(wanted);
                }
            }
        }
    }
    out
}

/// A tracked file with one 8,000-character line (a minified configuration) and its key in the
/// middle: before this cut a search showed only the line's first 300 characters.
fn long_line_root(dir: &Path) -> PathBuf {
    let root = dir.join("long-line");
    let line = format!(
        "{{{}\"retry_budget\": 7,{}}}\n",
        "\"k\": 0,".repeat(700),
        "\"z\": 1,".repeat(440)
    );
    std::fs::create_dir_all(root.join("config")).expect("long-line fixture");
    std::fs::write(root.join("config/settings.min.json"), line).expect("long-line fixture");
    root
}

pub(crate) fn tasks(repo: &Repo, dir: &Path) -> Vec<Task> {
    let item = "pub fn item_9_4_";
    let file = "src/module_9/file_4.rs";
    vec![
        // A helper's callers: the signature above each call and the body to its closing brace.
        Task {
            name: "callers_with_body",
            root: repo.root.clone(),
            query: SYMBOL,
            path: "src",
            k: 2,
            evidence: evidence(repo, SYMBOL, "src", 1, 2),
        },
        // Tests that carry a marker: each test's signature and body.
        Task {
            name: "marked_tests",
            root: repo.root.clone(),
            query: TAIL,
            path: "tests",
            k: 1,
            evidence: evidence(repo, TAIL, "tests", 1, 1),
        },
        // Every function of one file with its body: excerpts that overlap and merge.
        Task {
            name: "functions_in_file",
            root: repo.root.clone(),
            query: item,
            path: file,
            k: 2,
            evidence: evidence(repo, item, file, 0, 2),
        },
        Task {
            name: "key_in_long_line",
            root: long_line_root(dir),
            query: "retry_budget",
            path: ".",
            k: 0,
            evidence: vec![(
                "config/settings.min.json".into(),
                1,
                "\"retry_budget\": 7".into(),
            )],
        },
    ]
}

fn execute(root: &Root, task: &Task, call: &Call, cancel: &Cancel) -> Result<String, String> {
    match call {
        Call::Search { context } => {
            let options = Options {
                context_lines: *context,
                ..Options::default()
            };
            search(root, task.query, task.path, &options, cancel)
        }
        Call::Read { path, start, lines } => crate::files::read(root, path, *start, *lines, cancel),
    }
}

/// One model response: its calls through the ordered window; results in proposal order.
fn response(
    root: &Root,
    task: &Task,
    calls: &[Call],
    cancel: &Cancel,
    width: usize,
) -> Vec<String> {
    let mut out = Vec::with_capacity(calls.len());
    std::thread::scope(|s| {
        let mut window = Window::new(s, width);
        for call in calls {
            window
                .make_room(|r| {
                    out.push(r);
                    Ok::<(), ()>(())
                })
                .unwrap();
            window.submit(move || execute(root, task, call, cancel));
        }
        while let Some(r) = window.next() {
            out.push(r);
        }
    });
    out.into_iter().map(|r| r.expect("tool call")).collect()
}

/// `(path, line, text)` of each `path:N: text` (match) or `path-N- text` (context) line.
fn search_lines(text: &str) -> Vec<(String, usize, String)> {
    let shape = regex::Regex::new(r"^(.+?)(?::(\d+):|-(\d+)-) (.*)$").unwrap();
    text.lines()
        .filter_map(|l| shape.captures(l))
        .map(|c| {
            let n = c.get(2).or(c.get(3)).unwrap().as_str().parse().unwrap();
            (c[1].to_string(), n, c[4].to_string())
        })
        .collect()
}

/// `(path, line, text)` of each numbered line of a `read_file` result.
fn read_lines(path: &str, text: &str) -> Vec<(String, usize, String)> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .filter_map(|(n, line)| Some((path.to_string(), n.trim().parse().ok()?, line.to_string())))
        .collect()
}

/// The reads a workflow's second response makes, from its search result.
fn follow_up(workflow: &str, task: &Task, found: &str) -> Vec<Call> {
    let matches: Vec<_> = search_lines(found);
    match workflow {
        "search_read_file" => {
            let mut files: Vec<String> = matches.into_iter().map(|m| m.0).collect();
            files.dedup();
            files
                .into_iter()
                .map(|path| Call::Read {
                    path,
                    start: 1,
                    lines: 400,
                })
                .collect()
        }
        "search_read_window" => matches
            .into_iter()
            .map(|(path, n, _)| Call::Read {
                path,
                start: n.saturating_sub(task.k).max(1) as u32,
                lines: (2 * task.k + 1) as u32,
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub(crate) struct Outcome {
    pub(crate) texts: Vec<(Option<String>, String)>,
    pub(crate) calls: usize,
    pub(crate) ms: f64,
}

pub(crate) fn workflow(
    root: &Root,
    task: &Task,
    name: &str,
    cancel: &Cancel,
    width: usize,
) -> Outcome {
    let context = if name == "contextual" { task.k } else { 0 };
    let first = [Call::Search { context }];
    let start = Instant::now();
    let found = response(root, task, &first, cancel, width).remove(0);
    let mut ms = start.elapsed().as_secs_f64() * 1000.0;
    let reads = follow_up(name, task, &found);
    let mut texts = vec![(None, found)];
    if !reads.is_empty() {
        let start = Instant::now();
        let results = response(root, task, &reads, cancel, width);
        ms += start.elapsed().as_secs_f64() * 1000.0;
        for (call, text) in reads.iter().zip(results) {
            let Call::Read { path, .. } = call else {
                unreachable!()
            };
            texts.push((Some(path.clone()), text));
        }
    }
    Outcome {
        texts,
        calls: 1 + reads.len(),
        ms,
    }
}

pub(crate) fn covered(task: &Task, outcome: &Outcome) -> usize {
    let mut shown: HashMap<(String, usize), Vec<String>> = HashMap::new();
    for (path, text) in &outcome.texts {
        let lines = match path {
            Some(path) => read_lines(path, text),
            None => search_lines(text),
        };
        for (p, n, line) in lines {
            shown.entry((p, n)).or_default().push(line);
        }
    }
    task.evidence
        .iter()
        .filter(|(p, n, want)| {
            shown
                .get(&(p.clone(), *n))
                .is_some_and(|l| l.iter().any(|t| t.contains(want.as_str())))
        })
        .count()
}

pub fn run_all(repo: &Repo, dir: &Path, samples: usize, revision: &str) -> Value {
    let cancel = Cancel::default();
    let mut cases = Vec::new();
    for task in tasks(repo, dir) {
        let root = Root::new(&task.root).expect("root");
        let mut times = vec![Vec::with_capacity(samples); WORKFLOWS.len()];
        let mut last = Vec::new();
        for round in 0..=samples {
            last.clear();
            for (i, name) in WORKFLOWS.iter().enumerate() {
                let outcome = workflow(&root, &task, name, &cancel, READ_WIDTH);
                if round > 0 {
                    times[i].push(outcome.ms);
                }
                last.push(outcome);
            }
        }
        let (_, stats) =
            run(&root, task.query, task.path, &Options::default(), &cancel).expect("search");
        let rows: Vec<Value> = WORKFLOWS
            .iter()
            .zip(&last)
            .enumerate()
            .map(|(i, (name, outcome))| {
                let hits = covered(&task, outcome);
                json!({
                    "workflow": name,
                    "tool_calls": outcome.calls,
                    "result_bytes": outcome.texts.iter().map(|t| t.1.len()).sum::<usize>(),
                    "evidence_covered": hits,
                    "coverage": hits as f64 / task.evidence.len() as f64,
                    "search_status": outcome.texts[0].1.lines().last(),
                    "p50_ms": nearest_rank(&times[i], 50),
                    "p95_ms": nearest_rank(&times[i], 95),
                    "samples_ms": times[i],
                })
            })
            .collect();
        cases.push(json!({
            "name": task.name,
            "query": task.query,
            "path": task.path,
            "context_lines": task.k,
            "matches": stats.matches,
            "evidence_lines": task.evidence.len(),
            "workflows": rows,
        }));
    }
    json!({
        "revision": revision,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "logical_cpus": std::thread::available_parallelism().map_or(0, usize::from),
        "samples": samples,
        "read_width": READ_WIDTH,
        "time": "tool execution only: the summed wall time of each response's batch",
        "cases": cases,
    })
}
