use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::fixture_repo::{BUGGY, FixtureRepo};
use super::journal::{Journal, MemoryJournal};
use super::loop_tests::edit_call;
use super::provider::{Cancel, ModelRequest, Provider, Stop, StreamEvent};
use super::scripted::{Scripted, answer, tools};
use super::testkit::{Answer, ScriptedUser, project, run};
use super::turn_loop::{Limits, TurnSetup, run_turn};
use crate::work::event::{Event, StepId};
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn::CallState;
use crate::work::turn_event::Outcome;

const BUDGET: Duration = Duration::from_secs(1);

fn limits() -> Limits {
    Limits {
        wall_clock: BUDGET,
        ..Limits::default()
    }
}

#[test]
fn first_stop_cause_wins_across_clones() {
    let clock = Cancel::manual();
    let turn = clock.with_budget(BUDGET);
    clock.request();
    clock.advance(BUDGET);
    assert_eq!(turn.stop(), Some(Stop::User));

    let clock = Cancel::manual();
    let turn = clock.with_budget(BUDGET);
    clock.advance(BUDGET);
    assert_eq!(turn.stop(), Some(Stop::Deadline));
    clock.request();
    assert_eq!(turn.stop(), Some(Stop::Deadline));
}

struct LateCompletion;

impl Provider for LateCompletion {
    fn name(&self) -> &'static str {
        "fixture"
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        let provider = Scripted::new(vec![answer("Partial text")]);
        provider.stream(request, cancel, &mut |event| {
            if matches!(event, StreamEvent::Completed(_)) {
                cancel.advance(BUDGET);
            }
            out(event);
        });
    }
}

#[test]
fn late_completion_is_ignored_and_buffered_text_survives() {
    let repo = FixtureRepo::create(&std::env::temp_dir(), "deadline-stream").unwrap();
    let result = run(
        Arc::new(LateCompletion),
        repo.root.clone(),
        "test",
        ScriptedUser::default(),
        limits(),
        None,
        &Cancel::manual(),
    );
    let turn = result.turn();
    let request = turn.last_request().unwrap();
    assert_eq!(request.text(), "Partial text");
    assert!(request.message.is_none());
    assert!(request.failure.as_ref().unwrap().partial);
    assert_eq!(result.ended.unwrap().outcome, Outcome::BudgetExhausted);
    repo.remove();
}

#[test]
fn late_allow_cannot_start_an_edit_or_the_next_call() {
    let repo = FixtureRepo::create(&std::env::temp_dir(), "deadline-approval").unwrap();
    let clock = Cancel::manual();
    let trigger = clock.clone();
    let user = ScriptedUser::new(vec![Answer::Then(
        Box::new(move || trigger.advance(BUDGET)),
        Box::new(Answer::Allow),
    )]);
    let provider = Arc::new(Scripted::new(vec![tools(
        "",
        &[
            edit_call(),
            (
                "next",
                "run_command",
                json!({"command": "touch unexpected"}),
            ),
        ],
    )]));
    let result = run(
        provider.clone(),
        repo.root.clone(),
        "test",
        user,
        limits(),
        None,
        &clock,
    );
    assert!(
        result
            .turn()
            .calls
            .iter()
            .all(|call| call.state == CallState::NotRun)
    );
    assert!(!result.turn().cancel_requested);
    assert_eq!(result.ended.unwrap().outcome, Outcome::BudgetExhausted);
    assert_eq!(provider.requests().len(), 1);
    assert_eq!(repo.read("lib/math.sh"), BUGGY);
    assert!(!repo.root.join("unexpected").exists());
    repo.remove();
}

#[derive(Clone, Copy, PartialEq)]
enum ExpireAt {
    Reservation,
    Durable,
    CommandStarted,
}

struct ExpiringJournal {
    inner: MemoryJournal,
    clock: Cancel,
    at: ExpireAt,
}

impl Journal for ExpiringJournal {
    fn record(&mut self, event: Event) -> Result<(), String> {
        if self.at == ExpireAt::CommandStarted
            && let Event::CommandStarted { pid, .. } = &event
        {
            self.clock.advance(BUDGET);
            // Keep the turn inside record() until the independent command watcher has stopped it.
            let start = std::time::Instant::now();
            while crate::work::process_group::alive(*pid) {
                assert!(start.elapsed() < Duration::from_secs(8));
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.inner.record(event)
    }

    fn durable(&mut self, _: &Cancel) -> Result<(), String> {
        if self.at == ExpireAt::Durable {
            self.clock.advance(BUDGET);
        }
        Ok(())
    }

    fn next_step(&mut self, _: &Cancel) -> Result<StepId, String> {
        if self.at == ExpireAt::Reservation {
            self.clock.advance(BUDGET);
        }
        Ok(self.inner.session.next_step_id())
    }
}

fn command_expiry(at: ExpireAt, name: &str) -> Vec<Event> {
    let repo = FixtureRepo::create(&std::env::temp_dir(), name).unwrap();
    let project = project(&repo.root);
    let session = SessionId(1);
    let clock = Cancel::manual();
    let mut journal = ExpiringJournal {
        inner: MemoryJournal::new(WorkSession::new(session, project.clone(), 0)),
        clock: clock.clone(),
        at,
    };
    let step = journal.inner.session.next_step_id();
    let setup = TurnSetup {
        attachments: Default::default(),
        session,
        project,
        step,
        text: "test".into(),
        provider: Arc::new(Scripted::new(vec![tools(
            "",
            &[(
                "command",
                "run_command",
                json!({"command": "exec sleep 30"}),
            )],
        )])),
        model: "fixture".into(),
        effort: None,
        root: repo.root.clone(),
        shell: crate::terminal::posix_sh().into(),
        earlier: vec![],
        instructions: vec![],
        limits: limits(),
    };
    let ended = run_turn(
        setup,
        &mut journal,
        &mut ScriptedUser::new(vec![Answer::Allow]),
        &clock,
    )
    .unwrap();
    assert_eq!(ended.outcome, Outcome::BudgetExhausted);
    assert!(!clock.requested());
    repo.remove();
    journal
        .inner
        .session
        .records()
        .iter()
        .map(|record| record.event.clone())
        .collect()
}

#[test]
fn late_reservation_and_durable_ack_never_spawn_the_command() {
    use crate::work::turn_event::TurnEvent as T;

    let reserved = command_expiry(ExpireAt::Reservation, "deadline-reservation");
    let durable = command_expiry(ExpireAt::Durable, "deadline-durable");
    let started = |e: &Event| matches!(e, Event::Turn(T::ToolStarted { .. }));
    assert!(!reserved.iter().any(started));
    assert!(durable.iter().any(started));
    assert!(
        durable
            .iter()
            .any(|e| matches!(e, Event::Turn(T::ToolCompleted {
        ok: false, result, ..
    }) if result.starts_with("Not run:")))
    );
    for events in [reserved, durable] {
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::CommandStarted { .. }))
        );
    }
}

#[test]
fn an_admitted_command_records_its_actual_exit_before_budget_exhaustion() {
    let events = command_expiry(ExpireAt::CommandStarted, "deadline-command");
    let exit = events
        .iter()
        .position(|e| matches!(e, Event::CommandExited { .. }))
        .unwrap();
    let stopped = events
        .iter()
        .position(|e| matches!(e, Event::CancelRequested { .. }))
        .unwrap();
    assert!(stopped < exit);
    assert_eq!(events.last().unwrap().kind(), "turn.ended");
}

struct SpendOnCompletion(Scripted);

impl Provider for SpendOnCompletion {
    fn name(&self) -> &'static str {
        "fixture"
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        self.0.stream(request, cancel, &mut |event| {
            if matches!(event, StreamEvent::Completed(_)) {
                cancel.advance(BUDGET * 3 / 4);
            }
            out(event);
        });
    }
}

#[test]
fn a_follow_up_request_spends_the_remaining_turn_budget() {
    let repo = FixtureRepo::create(&std::env::temp_dir(), "deadline-follow-up").unwrap();
    let provider = Arc::new(SpendOnCompletion(Scripted::new(vec![
        tools("", &[("read", "read_file", json!({"path": "lib/math.sh"}))]),
        answer("A late answer."),
    ])));
    let result = run(
        provider.clone(),
        repo.root.clone(),
        "test",
        ScriptedUser::default(),
        limits(),
        None,
        &Cancel::manual(),
    );
    assert_eq!(provider.0.requests().len(), 2);
    let turn = result.turn();
    assert!(matches!(
        turn.calls[0].state,
        CallState::Done { ok: true, .. }
    ));
    assert!(turn.requests[0].message.is_some());
    assert!(turn.requests[1].message.is_none());
    assert_eq!(result.ended.unwrap().outcome, Outcome::BudgetExhausted);
    repo.remove();
}
