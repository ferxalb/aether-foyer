//! Session recovery: six real turns through the loop (the first one declines a command), the
//! saved log decoded and replayed as after a relaunch, and the next request projected from the
//! live session and from the restored one. They must match byte for byte under both profiles,
//! and the profiles differ only in what they keep of the turns the budget left out.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use super::Profile;
use crate::harness::context::Projector;
use crate::harness::eval::perf::ms;
use crate::harness::eval::state::{events_of, restore};
use crate::harness::fixture_repo::FixtureRepo;
use crate::harness::journal::MemoryJournal;
use crate::harness::provider::Cancel;
use crate::harness::scripted::{Scripted, answer, tools};
use crate::harness::testkit::{Answer, ScriptedUser, run};
use crate::harness::turn_loop::Limits;
use crate::work::session::WorkSession;
use crate::work::turn::Turn;

/// Six turns of about 800 estimated tokens each do not fit; the digest's room does.
const BUDGET: u64 = 3_000;
const KEPT: [&str; 2] = ["rm -rf build", "never touch vendor/"];

pub(super) struct Recovery {
    /// The restored session's log is the live session's, byte for byte.
    pub identical_session: bool,
    /// The request projected from the restored session is the live session's.
    pub identical_projection: bool,
    pub facts_visible: usize,
    pub restore_ms: f64,
    pub projection_ms: f64,
    pub log_bytes: usize,
}

impl Recovery {
    pub(super) fn json(&self) -> Value {
        json!({"turns": 6, "budget": BUDGET, "identical_session": self.identical_session,
            "identical_projection": self.identical_projection,
            "facts_visible": self.facts_visible, "facts_recorded": KEPT.len(),
            "decode_and_replay_ms": self.restore_ms, "projection_ms": self.projection_ms,
            "log_bytes": self.log_bytes})
    }
}

/// One turn of the session, continuing `journal`.
fn step(repo: &FixtureRepo, journal: Option<MemoryJournal>, i: usize) -> MemoryJournal {
    let (text, replies, answers) = if i == 0 {
        (
            "Clean up. You must never touch vendor/.".to_string(),
            vec![
                tools(
                    "",
                    &[("d1", "run_command", json!({"command": "rm -rf build"}))],
                ),
                answer("Declined, so I left it."),
            ],
            vec![Answer::Decline],
        )
    } else {
        (
            format!("step {i}"),
            vec![answer(&"recover ".repeat(300))],
            Vec::new(),
        )
    };
    run(
        Arc::new(Scripted::new(replies)),
        repo.root.clone(),
        &text,
        ScriptedUser::new(answers),
        Limits::default(),
        journal,
        &Cancel::default(),
    )
    .journal
}

/// The next request's messages, as `profile` projects them.
fn project(profile: Profile, session: &WorkSession) -> Result<String, String> {
    let earlier: Vec<&Turn> = session.steps().iter().filter_map(|s| s.turn()).collect();
    let now = Turn::new("next".into(), "scripted".into(), "fixture-model".into());
    let mut projector = match profile {
        Profile::Reconstructed => Projector::window_only(&earlier),
        Profile::Current => Projector::new(&earlier),
    };
    let (messages, _) = projector.messages(&now, 0, BUDGET)?;
    Ok(serde_json::to_string(&messages).unwrap_or_default())
}

pub(super) fn run_recovery(base: &Path, profile: Profile) -> Result<Recovery, String> {
    let repo = FixtureRepo::create(base, &format!("eff-recovery-{}", profile.name()))
        .map_err(|e| e.to_string())?;
    let mut journal = None;
    for i in 0..6 {
        journal = Some(step(&repo, journal.take(), i));
    }
    let live = journal.ok_or("no session")?.session;
    let log = live.export_jsonl();
    let started = Instant::now();
    let restored = restore(&events_of(&live), &repo.root, |_| false);
    let restore_ms = ms(started);
    let from_live = project(profile, &live)?;
    let started = Instant::now();
    let from_restored = project(profile, &restored)?;
    let projection_ms = ms(started);
    let recovery = Recovery {
        identical_session: restored.export_jsonl() == log,
        identical_projection: from_live == from_restored,
        facts_visible: KEPT.iter().filter(|f| from_restored.contains(**f)).count(),
        restore_ms,
        projection_ms,
        log_bytes: log.len(),
    };
    repo.remove();
    Ok(recovery)
}
