//! The turn state machine: valid lifecycles, every rejected ordering, and round trips through
//! the JSON Lines codec and replay.

use serde_json::json;

use super::codec::{Decoded, decode, encode};
use super::event::{Event, ExitFacts, Origin};
use super::ids::{ProjectUid, SessionId};
use super::reduce::Rejected;
use super::session::{ProjectRef, WorkSession};
use super::step::StepState;
use super::turn::{CallState, TurnState};
use super::turn_event::{Authority, Outcome, TurnEvent as T, Usage};

pub(crate) fn session() -> WorkSession {
    let project = ProjectRef {
        uid: ProjectUid::parse("p").unwrap(),
        name: "p".into(),
        path: Some("/p".into()),
    };
    WorkSession::new(SessionId(7), project, 1)
}

pub(crate) fn submitted(step: u32) -> Event {
    Event::Turn(T::Submitted {
        step,
        text: "fix the bug".into(),
        provider: "anthropic".into(),
        model: "claude-opus-5-5".into(),
    })
}

fn turn(e: T) -> Event {
    Event::Turn(e)
}

fn requested(request: u32) -> Event {
    turn(T::ModelRequested {
        step: 1,
        request,
        estimate: 100,
    })
}

fn completed(request: u32, stop: &str) -> Event {
    turn(T::ModelCompleted {
        step: 1,
        request,
        stop: stop.into(),
        usage: Usage {
            input: Some(10),
            output: Some(5),
            ..Default::default()
        },
        message: json!({"role": "assistant", "content": []}),
    })
}

fn proposed(call: u32, request: u32, id: &str) -> Event {
    turn(T::ToolProposed {
        step: 1,
        call,
        request,
        index: call,
        id: id.into(),
        name: "run_command".into(),
        input: json!({"command": "cargo test"}),
    })
}

fn started(call: u32, authority: Authority) -> Event {
    turn(T::ToolStarted {
        step: 1,
        call,
        authority,
        command: None,
    })
}

fn result(call: u32) -> Event {
    turn(T::ToolCompleted {
        step: 1,
        call,
        ok: true,
        result: "ok".into(),
    })
}

fn apply_all(s: &mut WorkSession, events: Vec<Event>) {
    for (i, e) in events.into_iter().enumerate() {
        let kind = e.kind();
        s.apply(10 + i as u64, e)
            .unwrap_or_else(|r| panic!("event {i} ({kind}) rejected: {r:?}"));
    }
}

fn state(s: &WorkSession) -> TurnState {
    s.step(1).unwrap().turn().unwrap().state()
}

/// A full loop: request, text, proposal, approval, execution, result, continuation, end.
pub(crate) fn full_turn() -> Vec<Event> {
    vec![
        submitted(1),
        requested(1),
        turn(T::ModelText {
            step: 1,
            request: 1,
            index: 0,
            text: "I will run".into(),
        }),
        turn(T::ModelText {
            step: 1,
            request: 1,
            index: 0,
            text: " the tests.".into(),
        }),
        proposed(1, 1, "toolu_1"),
        completed(1, "tool_use"),
        turn(T::ToolApprovalRequested {
            step: 1,
            call: 1,
            binding: "b1".into(),
            preview: "$ cargo test".into(),
        }),
        turn(T::ToolApproved {
            step: 1,
            call: 1,
            binding: "b1".into(),
        }),
        started(1, Authority::User),
        result(1),
        requested(2),
        completed(2, "end_turn"),
        turn(T::Ended {
            step: 1,
            outcome: Outcome::Completed,
            reason: String::new(),
        }),
    ]
}

#[test]
fn a_complete_loop_projects_every_state() {
    let mut s = session();
    let events = full_turn();
    let expect = [
        TurnState::Submitted,
        TurnState::Requesting,
        TurnState::Streaming,
        TurnState::Streaming,
        TurnState::Streaming,
        TurnState::Continuing,
        TurnState::AwaitingApproval,
        TurnState::Continuing,
        TurnState::Executing,
        TurnState::Continuing,
        TurnState::Requesting,
        TurnState::Continuing,
        TurnState::Ended(Outcome::Completed),
    ];
    for (e, want) in events.into_iter().zip(expect) {
        s.apply(1, e).unwrap();
        assert_eq!(state(&s), want);
    }
    let t = s.step(1).unwrap().turn().unwrap();
    assert_eq!(t.requests[0].text(), "I will run the tests.");
    assert_eq!(t.usage().input, Some(20));
    assert_eq!(t.usage().cache_read, None, "unreported stays unreported");
    assert_eq!(
        s.step(1).unwrap().state,
        StepState::TurnEnded(Outcome::Completed)
    );
}

#[test]
fn invalid_orderings_are_rejected_and_change_nothing() {
    let mut s = session();
    assert_eq!(s.apply(1, requested(1)), Err(Rejected::UnknownStep));
    apply_all(&mut s, vec![submitted(1)]);
    assert_eq!(
        s.apply(1, requested(2)),
        Err(Rejected::OutOfOrder),
        "skips 1"
    );
    apply_all(&mut s, vec![requested(1)]);
    assert_eq!(
        s.apply(1, requested(2)),
        Err(Rejected::OutOfOrder),
        "1 in flight"
    );
    assert_eq!(
        s.apply(1, proposed(2, 1, "a")),
        Err(Rejected::OutOfOrder),
        "call 1 first"
    );
    apply_all(&mut s, vec![proposed(1, 1, "a")]);
    assert_eq!(
        s.apply(1, proposed(2, 1, "a")),
        Err(Rejected::OutOfOrder),
        "a provider id is used once"
    );
    // Never execute a call whose response has not completed.
    assert_eq!(
        s.apply(1, started(1, Authority::Policy)),
        Err(Rejected::OutOfOrder)
    );
    apply_all(&mut s, vec![completed(1, "tool_use")]);
    assert_eq!(
        s.apply(1, started(1, Authority::User)),
        Err(Rejected::OutOfOrder),
        "user authority needs an approval"
    );
    assert_eq!(
        s.apply(1, result(1)),
        Err(Rejected::OutOfOrder),
        "not running"
    );
    assert_eq!(
        s.apply(1, requested(2)),
        Err(Rejected::OutOfOrder),
        "call undecided"
    );
    apply_all(&mut s, vec![started(1, Authority::Policy), result(1)]);
    assert_eq!(
        s.apply(1, result(1)),
        Err(Rejected::OutOfOrder),
        "duplicate result"
    );
    assert_eq!(
        s.apply(
            1,
            Event::Output {
                step: 1,
                stream: super::Stream::Stdout,
                text: "x".into()
            }
        ),
        Err(Rejected::NotRunning),
        "a turn has no process output"
    );
}

#[test]
fn approvals_bind_to_what_was_asked_and_cancel_blocks_starts() {
    let mut s = session();
    apply_all(
        &mut s,
        vec![
            submitted(1),
            requested(1),
            proposed(1, 1, "a"),
            completed(1, "tool_use"),
            turn(T::ToolApprovalRequested {
                step: 1,
                call: 1,
                binding: "exact".into(),
                preview: String::new(),
            }),
        ],
    );
    let other = turn(T::ToolApproved {
        step: 1,
        call: 1,
        binding: "different".into(),
    });
    assert_eq!(s.apply(1, other), Err(Rejected::BindingMismatch));
    apply_all(
        &mut s,
        vec![
            turn(T::ToolApproved {
                step: 1,
                call: 1,
                binding: "exact".into(),
            }),
            Event::CancelRequested { step: 1 },
        ],
    );
    assert_eq!(
        s.apply(1, started(1, Authority::User)),
        Err(Rejected::OutOfOrder),
        "nothing starts after a cancel request"
    );
    apply_all(
        &mut s,
        vec![turn(T::Ended {
            step: 1,
            outcome: Outcome::Cancelled,
            reason: "stopped".into(),
        })],
    );
    let t = s.step(1).unwrap().turn().unwrap();
    assert_eq!(
        t.calls[0].state,
        CallState::NotRun,
        "approved but never ran"
    );
    assert_eq!(s.apply(1, requested(2)), Err(Rejected::NotRunning), "ended");
}

#[test]
fn a_turn_ends_only_once_running_calls_are_resolved() {
    let mut s = session();
    apply_all(
        &mut s,
        vec![
            submitted(1),
            requested(1),
            proposed(1, 1, "a"),
            completed(1, "tool_use"),
            started(1, Authority::Policy),
        ],
    );
    let end = turn(T::Ended {
        step: 1,
        outcome: Outcome::Interrupted,
        reason: "quit".into(),
    });
    assert_eq!(s.apply(1, end.clone()), Err(Rejected::OutOfOrder));
    apply_all(
        &mut s,
        vec![
            turn(T::ToolUnknown {
                step: 1,
                call: 1,
                reason: "unobserved".into(),
            }),
            end,
        ],
    );
    let t = s.step(1).unwrap().turn().unwrap();
    assert!(matches!(t.calls[0].state, CallState::Unknown(_)));
}

#[test]
fn agent_commands_run_only_as_their_running_call() {
    let mut s = session();
    apply_all(
        &mut s,
        vec![
            submitted(1),
            requested(1),
            proposed(1, 1, "a"),
            completed(1, "tool_use"),
        ],
    );
    let command = |step| Event::CommandStarted {
        step,
        line: "cargo test".into(),
        cwd: "/p".into(),
        environment: "local".into(),
        origin: Origin::Agent { turn: 1, call: 1 },
        pid: 9,
    };
    assert_eq!(
        s.apply(1, command(2)),
        Err(Rejected::OutOfOrder),
        "not started"
    );
    apply_all(
        &mut s,
        vec![turn(T::ToolStarted {
            step: 1,
            call: 1,
            authority: Authority::Policy,
            command: Some(2),
        })],
    );
    assert_eq!(
        s.apply(1, command(3)),
        Err(Rejected::OutOfOrder),
        "another step"
    );
    apply_all(
        &mut s,
        vec![
            command(2),
            Event::CommandExited {
                step: 2,
                exit: ExitFacts {
                    code: Some(0),
                    ..Default::default()
                },
            },
            result(1),
        ],
    );
    assert_eq!(s.step(2).unwrap().agent_origin(), Some((1, 1)));
}

#[test]
fn every_turn_event_round_trips_and_replays_identically() {
    let mut live = session();
    apply_all(&mut live, full_turn());
    let mut restored = session();
    for record in live.records() {
        let line = encode(&record.event, record.at_ms).to_string();
        match decode(&line) {
            Decoded::Event { at, event } => {
                assert_eq!(event, record.event, "{line}");
                restored.replay(at, event).unwrap();
            }
            other => panic!("{line}: {other:?}"),
        }
    }
    assert_eq!(live.export_jsonl(), restored.export_jsonl());
    assert_eq!(
        live.step(1).unwrap().turn(),
        restored.step(1).unwrap().turn()
    );
}
