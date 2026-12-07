//! Exercise cancellation through the real approved-tool path while output is queued.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::perf::ms;
use crate::harness::fixture_repo::FixtureRepo;
use crate::harness::journal::{Journal, MemoryJournal};
use crate::harness::provider::Cancel;
use crate::harness::scripted::{Scripted, tools};
use crate::harness::testkit::{Answer, ScriptedUser, project};
use crate::harness::turn_loop::{Limits, TurnSetup, run_turn};
use crate::work::event::{Event, StepId};
use crate::work::ids::SessionId;
use crate::work::process_group;
use crate::work::session::WorkSession;
use crate::work::turn_event::Outcome;

struct StopOnOutput {
    inner: MemoryJournal,
    cancel: Cancel,
    command: Option<(StepId, u32)>,
    stop: Option<Instant>,
    command_stop_recorded: bool,
}

impl Journal for StopOnOutput {
    fn record(&mut self, event: Event) -> Result<(), String> {
        match &event {
            Event::CommandStarted { step, pid, .. } => self.command = Some((*step, *pid)),
            Event::Output { .. } if self.stop.is_none() => {
                // Let the continuous producer fill the queue before asking it to stop.
                std::thread::sleep(Duration::from_millis(30));
                self.stop = Some(Instant::now());
                self.cancel.request();
            }
            Event::Output { .. } if !self.command_stop_recorded => {
                return Err("tool consumed queued output before recording the stop".into());
            }
            Event::CancelRequested { step } if self.command.is_some_and(|(id, _)| id == *step) => {
                self.command_stop_recorded = true;
            }
            _ => {}
        }
        self.inner.record(event)
    }

    fn durable(&mut self, cancel: &Cancel) -> Result<(), String> {
        self.inner.durable(cancel)
    }

    fn next_step(&mut self, cancel: &Cancel) -> Result<StepId, String> {
        self.inner.next_step(cancel)
    }
}

pub(super) fn measure(base: &Path) -> Value {
    let repo = FixtureRepo::create(base, "perf-cancel-tool").unwrap();
    let cancel = Cancel::default();
    let session = SessionId(1);
    let project = project(&repo.root);
    let mut memory = MemoryJournal::new(WorkSession::new(session, project.clone(), 0));
    let step = memory.session.next_step_id();
    let mut journal = StopOnOutput {
        inner: memory,
        cancel: cancel.clone(),
        command: None,
        stop: None,
        command_stop_recorded: false,
    };
    let setup = TurnSetup {
        attachments: Default::default(),
        session,
        project,
        step,
        text: "Measure a cancelled command.".into(),
        provider: Arc::new(Scripted::new(vec![tools(
            "",
            &[(
                "command",
                "run_command",
                json!({"command": "exec yes fixture", "timeout_secs": 4}),
            )],
        )])),
        model: "fixture".into(),
        effort: None,
        root: repo.root,
        shell: crate::terminal::posix_sh().into(),
        earlier: Vec::new(),
        instructions: Vec::new(),
        limits: Limits::default(),
    };
    let mut user = ScriptedUser::new(vec![Answer::Allow]);
    let ended = run_turn(setup, &mut journal, &mut user, &cancel).expect("tool turn");
    let latency = ms(journal.stop.expect("command emitted output"));
    assert_eq!(ended.outcome, Outcome::Cancelled);
    assert!(journal.command_stop_recorded);
    let (_, pid) = journal.command.expect("command started");
    assert!(!process_group::alive(pid));
    json!({"stop_to_turn_end_ms": latency, "remaining_live_process_group": false})
}
