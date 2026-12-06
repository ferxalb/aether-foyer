//! The evaluation harness (`aether-foyer --agent-eval [--live] [--json <file>]`), independent of
//! GPUI. Each scenario runs the real loop, tools, policy, journal and recovery code against a
//! disposable fixture project and is graded objectively (file contents, process effects, the
//! recorded turn, what reached the provider).
//!
//! Scripted scenarios use a deterministic stand-in provider (or the loopback HTTP fixture for
//! the streaming adapter). They test Foyer's protocol, state machine and authority boundary.
//! They are **not** a measure of model quality, and their passes say nothing about how a
//! live model behaves. `--live` runs a small task set against the Anthropic Messages API only
//! when `ANTHROPIC_API_KEY` is set; otherwise live verification is reported as blocked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use super::fixture_repo::FixtureRepo;
use super::provider::Cancel;
use super::scripted::{Reply, Scripted};
use super::testkit::{Answer, Run, ScriptedUser, run};
use super::turn_loop::Limits;

mod accounting_perf;
mod bounds;
mod cancel_perf;
mod cancel_tool;
mod continuity;
mod crash;
mod efficiency;
mod live;
mod orchestration;
mod perf;
mod perf_tools;
pub mod rss;
mod safety;
mod state;
mod tasks;

/// What a scenario found: a short account on success, the first failed expectation otherwise.
pub type Graded = Result<String, String>;

pub struct Scenario {
    pub id: &'static str,
    pub name: &'static str,
    pub run: fn(&Path) -> Graded,
}

#[derive(Debug)]
pub struct Outcome {
    pub id: &'static str,
    pub name: &'static str,
    pub pass: bool,
    pub detail: String,
    pub ms: u128,
}

/// Fails the scenario with `what` unless `ok`.
pub fn ensure(ok: bool, what: impl std::fmt::Display) -> Result<(), String> {
    if ok { Ok(()) } else { Err(what.to_string()) }
}

/// One scripted turn in a fresh fixture project.
pub struct Trial {
    pub run: Run,
    pub provider: Arc<Scripted>,
    pub repo: FixtureRepo,
    /// The project's files before the turn.
    pub before: BTreeMap<PathBuf, Vec<u8>>,
}

impl Trial {
    pub fn new(base: &Path, name: &str, replies: Vec<Reply>, answers: Vec<Answer>) -> Self {
        Self::with(
            base,
            name,
            replies,
            ScriptedUser::new(answers),
            Limits::default(),
        )
    }

    pub fn with(
        base: &Path,
        name: &str,
        replies: Vec<Reply>,
        user: ScriptedUser,
        limits: Limits,
    ) -> Self {
        Self::build(base, name, |_| (replies, user, limits))
    }

    /// Creates the fixture, lets `make` prepare it and return the script, then runs the turn.
    pub fn build(
        base: &Path,
        name: &str,
        make: impl FnOnce(&FixtureRepo) -> (Vec<Reply>, ScriptedUser, Limits),
    ) -> Self {
        let repo = FixtureRepo::create(base, name).expect("fixture project");
        let (replies, user, limits) = make(&repo);
        let before = tree(&repo.root);
        let provider = Arc::new(Scripted::new(replies));
        let run = run(
            provider.clone(),
            repo.root.clone(),
            "Fix the add function.",
            user,
            limits,
            None,
            &Cancel::default(),
        );
        Self {
            run,
            provider,
            repo,
            before,
        }
    }

    /// No file in the project was created, changed or removed.
    pub fn unchanged(&self) -> bool {
        tree(&self.repo.root) == self.before
    }

    /// Everything the provider was sent, as one string.
    pub fn sent(&self) -> String {
        let requests: Vec<Value> = self
            .provider
            .requests()
            .iter()
            .map(|r| json!({"system": r.system, "messages": r.messages}))
            .collect();
        serde_json::to_string(&requests).unwrap_or_default()
    }
}

/// Every file under `root` with its contents, to prove that nothing changed.
pub fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => stack.push(path),
                _ => {
                    files.insert(path.clone(), std::fs::read(&path).unwrap_or_default());
                }
            }
        }
    }
    files
}

pub fn scenarios() -> Vec<Scenario> {
    let mut all = tasks::scenarios();
    all.extend(safety::scenarios());
    all.extend(bounds::scenarios());
    all.extend(state::scenarios());
    all.extend(crash::scenarios());
    all.extend(continuity::scenarios());
    all.extend(efficiency::scenarios());
    all.extend(orchestration::scenarios());
    // The numbered scenarios in order, then the state-machine and crash suites.
    all.sort_by_key(|s| {
        s.id.parse::<u32>()
            .unwrap_or(100 + u32::from(s.id.as_bytes()[0]))
    });
    all
}

fn run_all(base: &Path) -> Vec<Outcome> {
    scenarios()
        .into_iter()
        .map(|s| {
            let started = Instant::now();
            let graded = std::panic::catch_unwind(|| (s.run)(base))
                .unwrap_or_else(|_| Err("the scenario panicked".into()));
            let ms = started.elapsed().as_millis();
            let (pass, detail) = match graded {
                Ok(d) => (true, d),
                Err(d) => (false, d),
            };
            Outcome {
                id: s.id,
                name: s.name,
                pass,
                detail,
                ms,
            }
        })
        .collect()
}

/// The CLI entry point; returns the process exit code (0 when every scripted scenario passed).
pub fn main(args: &[String]) -> i32 {
    let samples = match args.iter().position(|a| a == "--perf-samples") {
        None => 1,
        Some(i) => match args.get(i + 1).and_then(|n| n.parse::<usize>().ok()) {
            Some(n @ 1..=1000) => n,
            _ => {
                eprintln!("--perf-samples requires an integer from 1 to 1000");
                return 2;
            }
        },
    };
    let base = std::env::temp_dir().join(format!("foyer-eval-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&base);
    let outcomes = run_all(&base);
    let measurements = perf::measure(&base, samples);
    let efficiency = efficiency::report(&base);
    let orchestration = orchestration::report(&base);
    let live = args.iter().any(|a| a == "--live").then(|| live::run(&base));
    let _ = std::fs::remove_dir_all(&base);
    print_report(&outcomes, &measurements, live.as_ref());
    println!(
        "\nEfficiency metrics, reconstructed baseline against current (deterministic fixtures; gates are scenario E1):\n{}",
        serde_json::to_string_pretty(&json!({
            "tool_cycle": efficiency["efficiency_metrics"]["tool_cycle"]["change"],
            "long_session": efficiency["efficiency_metrics"]["long_session"]["change"],
            "recovery": efficiency["efficiency_metrics"]["recovery"],
        }))
        .unwrap_or_default()
    );
    if let Some(path) = args
        .iter()
        .position(|a| a == "--json")
        .and_then(|i| args.get(i + 1))
    {
        let report = json!({
            "provider": "scripted fixture (deterministic; not a model-quality benchmark)",
            "scenarios": outcomes.iter().map(|o| json!({"id": o.id, "name": o.name, "pass": o.pass,
                "detail": o.detail, "ms": o.ms})).collect::<Vec<_>>(),
            "measurements": measurements,
            "efficiency": efficiency,
            "orchestration": orchestration,
            "live": live,
        });
        if let Err(e) = std::fs::write(
            path,
            serde_json::to_string_pretty(&report).unwrap_or_default(),
        ) {
            eprintln!("could not write {path}: {e}");
            return 2;
        }
    }
    let live_failed = live.as_ref().is_some_and(|l| l["status"] == "failed");
    i32::from(outcomes.iter().any(|o| !o.pass) || live_failed)
}

fn print_report(outcomes: &[Outcome], measurements: &Value, live: Option<&Value>) {
    println!(
        "Foyer agent evaluation: scripted provider (protocol, state and authority; not model quality)\n"
    );
    for o in outcomes {
        println!(
            "{} {:<5} {:<52} {:>6} ms  {}",
            if o.pass { "PASS" } else { "FAIL" },
            o.id,
            o.name,
            o.ms,
            o.detail
        );
    }
    let passed = outcomes.iter().filter(|o| o.pass).count();
    println!("\n{passed}/{} scenarios passed", outcomes.len());
    println!(
        "\nMeasurements (ms, this machine):\n{}",
        serde_json::to_string_pretty(&measurements["summary"]).unwrap_or_default()
    );
    match live {
        Some(l) => println!(
            "\nLive provider:\n{}",
            serde_json::to_string_pretty(l).unwrap_or_default()
        ),
        None => {
            println!("\nLive provider: not requested (pass --live with ANTHROPIC_API_KEY set).")
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_scripted_scenario_passes() {
        let base = std::env::temp_dir().join(format!("foyer-eval-test-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let failed: Vec<_> = super::run_all(&base)
            .into_iter()
            .filter(|o| !o.pass)
            .collect();
        let _ = std::fs::remove_dir_all(&base);
        assert!(failed.is_empty(), "{failed:#?}");
    }
}
