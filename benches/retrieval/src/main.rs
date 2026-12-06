//! Retrieval benchmark (cut 005.3.1): runs the harness's own `search_text` and `list_files`
//! adapters, compiled from the tree under test, against one deterministic fixture repository.
//!
//! `run` prints one revision's measurements as JSON; `compare` joins a baseline and a
//! candidate report. Measured per case: latency (nearest-rank p50/p95 over warm samples),
//! result size, relevance against the fixture's ground truth, whether the result claimed to be
//! exhaustive and whether it was, and files/bytes read. Files and bytes come from the
//! adapter's own counters on a candidate, from a replay of the old algorithm on a baseline
//! (`io_method` says which), and, on Linux only, also from the process's read counters.
//!
//! `parallel` (cut 005.3.2, candidate only) times batches of real retrieval calls through
//! the harness's ordered window at concurrency widths 1, 2, 4 and 8.
//!
//! `accounting` (cut 005.3.4) times the context projection's window selection over growing
//! histories and reports projection bytes and peak RSS.
//!
//! `efficiency` (cut 005.3.9, candidate only) turns those workflows into 120-turn sessions under
//! the real window selection and compares a reconstructed baseline, parallel and current tool use on
//! verified success, tokens, reusable prefix, tool latency and peak RSS.
//!
//! `workflows` (cut 005.3.3, candidate only) runs identical evidence-gathering tasks as
//! search-plus-read workflows and as one contextual search, and reports evidence coverage,
//! result bytes, tool calls and latency for each.

#![forbid(unsafe_code)]

#[allow(dead_code)]
#[path = "../../../src/harness/tools/bound.rs"]
mod bound;
#[cfg(not(feature = "before_context"))]
#[allow(dead_code)]
#[path = "../../../src/harness/tools/context.rs"]
mod context;
#[allow(dead_code)]
#[path = "../../../src/harness/context_window.rs"]
mod context_window;
#[allow(dead_code)]
#[path = "../../../src/harness/deadline.rs"]
mod deadline;
#[cfg(not(feature = "before_context"))]
#[allow(dead_code)]
#[path = "../../../src/harness/tools/excerpt.rs"]
mod excerpt;
#[allow(dead_code)]
#[path = "../../../src/harness/tools/files.rs"]
mod files;
#[allow(dead_code)]
#[path = "../../../src/harness/footprint.rs"]
mod footprint;
#[cfg(not(feature = "baseline"))]
#[allow(dead_code)]
#[path = "../../../src/harness/tools/ordered.rs"]
mod ordered;
#[allow(dead_code)]
#[path = "../../../src/harness/tools/paths.rs"]
mod paths;
#[allow(dead_code)]
#[path = "../../../src/harness/eval/rss.rs"]
mod rss;
#[cfg(not(feature = "baseline"))]
#[allow(dead_code)]
#[path = "../../../src/harness/tools/search.rs"]
mod search;
#[cfg(not(feature = "baseline"))]
#[allow(dead_code)]
#[path = "../../../src/harness/tools/walked.rs"]
mod walked;

#[cfg(all(test, not(feature = "baseline")))]
mod conformance;
#[cfg(all(test, not(feature = "before_context")))]
mod conformance_context;

mod accounting;
#[cfg(feature = "baseline")]
mod baseline;
mod cases;
#[cfg(not(feature = "before_context"))]
mod efficiency;
mod fixture;
#[cfg(not(feature = "baseline"))]
mod parallel;
mod report;
#[cfg(not(feature = "before_context"))]
mod workflows;

pub use bound::{RESULT_LIMIT, bounded};

/// The module path the adapters import `Cancel` from.
mod harness {
    pub mod provider {
        pub use crate::deadline::Cancel;
    }
}

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    match args.first().map(String::as_str) {
        Some("run") => {
            let fixture = PathBuf::from(flag("--fixture").expect("--fixture <dir>"));
            let samples = flag("--samples").map_or(30, |n| n.parse().expect("--samples"));
            let label = flag("--label").unwrap_or_else(|| "candidate".into());
            let revision = flag("--revision").unwrap_or_default();
            let repo = fixture::ensure(&fixture).expect("fixture");
            let report = cases::run_all(&repo, samples, &label, &revision);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
        }
        #[cfg(not(feature = "baseline"))]
        Some("parallel") => {
            let fixture = PathBuf::from(flag("--fixture").expect("--fixture <dir>"));
            let samples = flag("--samples").map_or(30, |n| n.parse().expect("--samples"));
            let revision = flag("--revision").unwrap_or_default();
            let repo = fixture::ensure(&fixture).expect("fixture");
            let report = parallel::run_all(&repo, samples, &revision);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
        }
        #[cfg(not(feature = "before_context"))]
        Some("workflows") => {
            let fixture = PathBuf::from(flag("--fixture").expect("--fixture <dir>"));
            let samples = flag("--samples").map_or(30, |n| n.parse().expect("--samples"));
            let revision = flag("--revision").unwrap_or_default();
            let repo = fixture::ensure(&fixture).expect("fixture");
            let report = workflows::run_all(&repo, &fixture, samples, &revision);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
        }
        #[cfg(not(feature = "before_context"))]
        Some("efficiency") => {
            let fixture = PathBuf::from(flag("--fixture").expect("--fixture <dir>"));
            let samples = flag("--samples").map_or(30, |n| n.parse().expect("--samples"));
            let revision = flag("--revision").unwrap_or_default();
            let repo = fixture::ensure(&fixture).expect("fixture");
            let report = efficiency::run_all(&repo, &fixture, samples, &revision);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
        }
        Some("accounting") => {
            let samples = flag("--samples").map_or(30, |n| n.parse().expect("--samples"));
            let revision = flag("--revision").unwrap_or_default();
            let report = accounting::run_all(samples, &revision);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
        }
        Some("compare") => {
            let read = |i: usize| -> serde_json::Value {
                let path = args
                    .get(i)
                    .expect("compare <baseline.json> <candidate.json>");
                serde_json::from_str(&std::fs::read_to_string(path).expect("report")).unwrap()
            };
            let comparison = report::compare(&read(1), &read(2));
            println!("{}", serde_json::to_string_pretty(&comparison).unwrap());
        }
        _ => {
            eprintln!(
                "usage: foyer-retrieval-bench run --fixture <dir> [--samples n] [--label l] \
                 [--revision r]\n       foyer-retrieval-bench parallel --fixture <dir> \
                 [--samples n] [--revision r]\n       foyer-retrieval-bench workflows --fixture \
                 <dir> [--samples n] [--revision r]\n       foyer-retrieval-bench efficiency --fixture \
                 <dir> [--samples n] [--revision r]\n       foyer-retrieval-bench accounting [--samples n] \
                 [--revision r]\n       foyer-retrieval-bench compare <baseline.json> \
                 <candidate.json>"
            );
            std::process::exit(2);
        }
    }
}
