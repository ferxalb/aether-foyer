//! Shared by the candidate and ab3ccb0. Keep this probe compatible with both kernels.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use super::fixture_repo::FixtureRepo;
use super::journal::MemoryJournal;
use super::provider::Cancel;
use super::scripted::{Reply, Scripted, answer, tools};
use super::testkit::project;
use super::turn_loop::{Ask, Decider, Decision, Limits, TurnSetup, run_turn};
use crate::work::event::Event;
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn_event::{Outcome, TurnEvent};

const BUDGET: Duration = Duration::from_millis(80);
const DELAY: Duration = Duration::from_millis(300);
const SAMPLES: usize = 30;

struct User(Duration);

impl Decider for User {
    fn decide(&mut self, ask: &Ask, cancel: &Cancel) -> Decision {
        if cancel.sleep(self.0) {
            Decision::Stop
        } else {
            Decision::Allow(ask.binding.into())
        }
    }
}

fn sample(repo: &FixtureRepo, phase: &str) -> (Duration, Outcome) {
    let (reply, approval) = match phase {
        "provider" => {
            let Reply::Events(events) = answer("Done.") else {
                unreachable!()
            };
            (Reply::Paced(events, DELAY), Duration::ZERO)
        }
        "approval" => (
            tools(
                "",
                &[(
                    "edit",
                    "edit_file",
                    json!({
                        "path": "lib/math.sh",
                        "old_text": "$1 - $2",
                        "new_text": "$1 + $2"
                    }),
                )],
            ),
            DELAY,
        ),
        "command" => (
            tools(
                "",
                &[(
                    "command",
                    "run_command",
                    json!({"command": "exec sleep 0.3"}),
                )],
            ),
            Duration::ZERO,
        ),
        _ => unreachable!(),
    };
    let project = project(&repo.root);
    let session = SessionId(1);
    let mut journal = MemoryJournal::new(WorkSession::new(session, project.clone(), 0));
    let setup = TurnSetup {
        attachments: Default::default(),
        session,
        project,
        step: journal.session.next_step_id(),
        text: "deadline probe".into(),
        provider: Arc::new(Scripted::new(vec![reply, answer("Done.")])),
        model: "fixture".into(),
        effort: None,
        root: repo.root.clone(),
        shell: crate::terminal::posix_sh().into(),
        earlier: vec![],
        instructions: vec![],
        limits: Limits {
            wall_clock: BUDGET,
            ..Limits::default()
        },
    };
    let start = Instant::now();
    let ended = run_turn(setup, &mut journal, &mut User(approval), &Cancel::default()).unwrap();
    let overshoot = start.elapsed().saturating_sub(BUDGET);
    assert!(
        journal.session.records().iter().any(|record| match phase {
            "provider" => matches!(record.event, Event::Turn(TurnEvent::ModelRequested { .. })),
            "approval" => matches!(
                record.event,
                Event::Turn(TurnEvent::ToolApprovalRequested { .. })
            ),
            "command" => matches!(record.event, Event::CommandStarted { .. }),
            _ => false,
        }),
        "the turn did not reach {phase}"
    );
    (overshoot, ended.outcome)
}

#[test]
#[ignore = "same-runner deadline overshoot measurement"]
fn perf_deadline_overshoot() {
    let baseline = std::env::var("AETHER_DEADLINE_REV").as_deref() == Ok("ab3ccb0");
    for phase in ["provider", "approval", "command"] {
        let mut overshoot = Vec::with_capacity(SAMPLES);
        for i in 0..=SAMPLES {
            let repo = FixtureRepo::create(&std::env::temp_dir(), "perf-deadline").unwrap();
            let (elapsed, outcome) = sample(&repo, phase);
            repo.remove();
            let expected = if baseline && phase == "provider" {
                Outcome::Completed
            } else {
                Outcome::BudgetExhausted
            };
            assert_eq!(outcome, expected, "{phase}");
            if i > 0 {
                overshoot.push(elapsed.as_secs_f64() * 1000.0);
            }
        }
        let mut sorted = overshoot.clone();
        sorted.sort_by(f64::total_cmp);
        println!(
            "deadline-overshoot {}",
            json!({
                "phase": phase,
                "budget_ms": BUDGET.as_millis(),
                "p50_ms": sorted[14],
                "p95_ms": sorted[28],
                "samples_ms": overshoot,
            })
        );
    }
}
