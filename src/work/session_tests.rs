use super::*;
use crate::work::budget::{LOG_HEAD_BYTES, LOG_TAIL_BYTES};
use crate::work::event::ExitFacts;
use crate::work::reduce::Rejected;
use crate::work::step::exit_state;
use crate::work::{Origin, Stream};

pub(crate) fn project() -> ProjectRef {
    ProjectRef {
        uid: ProjectUid::parse("p1").unwrap(),
        name: "p".into(),
        path: Some("/p".into()),
    }
}

fn session() -> WorkSession {
    WorkSession::new(SessionId(1), project(), 0)
}

fn started(session: &mut WorkSession, line: &str) -> StepId {
    let step = session.next_step_id();
    session
        .apply(
            10,
            Event::CommandStarted {
                step,
                line: line.into(),
                cwd: "/p".into(),
                environment: "local".into(),
                origin: Origin::User,
                pid: 99,
            },
        )
        .unwrap();
    step
}

fn exited(session: &mut WorkSession, step: StepId, code: Option<i32>, signal: Option<i32>) {
    let exit = ExitFacts {
        code,
        signal,
        forced: false,
        lingering: false,
    };
    session
        .apply(50, Event::CommandExited { step, exit })
        .unwrap();
}

fn output(session: &mut WorkSession, step: StepId, text: &str) {
    let event = Event::Output {
        step,
        stream: Stream::Stdout,
        text: text.into(),
    };
    session.apply(20, event).unwrap();
}

#[test]
fn command_lifecycle_projects_to_a_step() {
    let mut s = session();
    assert_eq!(s.status(), SessionStatus::Empty);
    let step = started(&mut s, "cargo test");
    assert_eq!(s.status(), SessionStatus::Running);
    output(&mut s, step, "ok\n");
    exited(&mut s, step, Some(0), None);
    let st = s.step(step).unwrap();
    assert_eq!(st.state, StepState::Succeeded);
    assert_eq!(st.pid, Some(99));
    assert_eq!(st.duration_ms(), Some(40));
    assert_eq!(st.output.text(), "ok");
    assert_eq!(s.status(), SessionStatus::Done);
    assert_eq!(s.title(), "cargo test");
    assert_eq!(s.records().len(), 3);
}

#[test]
fn failure_is_the_real_exit_code_and_marks_the_session() {
    let mut s = session();
    let step = started(&mut s, "false");
    exited(&mut s, step, Some(1), None);
    assert_eq!(s.step(step).unwrap().state, StepState::Failed { code: 1 });
    assert_eq!(s.status(), SessionStatus::Failed);
    let next = started(&mut s, "true");
    exited(&mut s, next, Some(0), None);
    assert_eq!(s.status(), SessionStatus::Done);
}

#[test]
fn cancel_request_alone_never_ends_a_step() {
    let mut s = session();
    let step = started(&mut s, "sleep 9");
    s.apply(30, Event::CancelRequested { step }).unwrap();
    let st = s.step(step).unwrap();
    assert!(
        st.state.is_running(),
        "still running until the OS reports the exit"
    );
    assert!(st.cancel_requested);
    assert_eq!(s.status(), SessionStatus::Running);
    exited(&mut s, step, None, Some(15));
    assert_eq!(s.step(step).unwrap().state, StepState::Cancelled);
}

#[test]
fn exit_states_follow_os_facts() {
    let f = |code, signal| ExitFacts {
        code,
        signal,
        forced: false,
        lingering: false,
    };
    assert_eq!(
        exit_state(f(Some(0), None), true),
        StepState::Succeeded,
        "finished first"
    );
    assert_eq!(exit_state(f(Some(143), None), true), StepState::Cancelled);
    assert_eq!(
        exit_state(f(None, Some(9)), false),
        StepState::Killed { signal: 9 }
    );
    assert_eq!(
        exit_state(f(Some(2), None), false),
        StepState::Failed { code: 2 }
    );
    let forced = ExitFacts {
        forced: true,
        ..f(Some(0), None)
    };
    assert_eq!(
        exit_state(forced, true),
        StepState::Cancelled,
        "the rest had to be killed"
    );
}

#[test]
fn spawn_failure_and_instructions_are_steps_too() {
    let mut s = session();
    let a = s.next_step_id();
    s.apply(
        1,
        Event::CommandSpawnFailed {
            step: a,
            line: "ls".into(),
            cwd: "/gone".into(),
            environment: "local".into(),
            origin: Origin::User,
            error: "Folder not found".into(),
        },
    )
    .unwrap();
    assert!(s.step(a).unwrap().state.is_failure());
    assert_eq!(s.status(), SessionStatus::Failed);
    let b = s.next_step_id();
    s.apply(
        2,
        Event::InstructionRecorded {
            step: b,
            text: "explain the failure".into(),
        },
    )
    .unwrap();
    assert_eq!(s.step(b).unwrap().state, StepState::NotSent);
    assert_eq!(
        s.status(),
        SessionStatus::Failed,
        "an instruction does not hide a failure"
    );
}

/// Review finding 4: a session holding only unsent instructions has not finished anything.
#[test]
fn instruction_only_sessions_are_recorded_not_done() {
    let mut s = session();
    let step = s.next_step_id();
    s.apply(
        1,
        Event::InstructionRecorded {
            step,
            text: "refactor the parser".into(),
        },
    )
    .unwrap();
    assert_eq!(s.status(), SessionStatus::Recorded);
    assert_ne!(s.status(), SessionStatus::Done);
}

/// Review finding 3: the log keeps the beginning and the end, with one explicit gap between.
#[test]
fn log_keeps_head_and_tail_and_records_the_gap_where_it_is() {
    let mut s = session();
    let step = started(&mut s, "yes");
    let chunk = "y\n".repeat(32 * 1024); // 64 KiB
    let chunks = 24; // 1.5 MiB
    for _ in 0..chunks {
        output(&mut s, step, &chunk);
    }
    exited(&mut s, step, None, Some(15));
    let kinds: Vec<&str> = s.records().iter().map(|r| r.event.kind()).collect();
    let gap = kinds
        .iter()
        .position(|k| *k == "output.elided")
        .expect("gap recorded");
    assert!(kinds[1..gap].iter().all(|k| *k == "output"));
    assert!(
        kinds[gap + 1..kinds.len() - 1]
            .iter()
            .all(|k| *k == "output")
    );
    assert_eq!(kinds.last(), Some(&"command.exited"));
    let st = s.step(step).unwrap();
    let total = (chunks * chunk.len()) as u64;
    assert_eq!(st.logged_bytes, LOG_HEAD_BYTES + LOG_TAIL_BYTES);
    assert_eq!(st.elided_bytes, total - LOG_HEAD_BYTES - LOG_TAIL_BYTES);
    let jsonl = s.export_jsonl();
    let lines: Vec<serde_json::Value> = jsonl
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[0]["type"], "session");
    assert!(lines.iter().all(|l| l["v"] == 1));
}

#[test]
fn replaying_a_log_reproduces_it_exactly() {
    let mut live = session();
    let step = started(&mut live, "yes");
    // 1 KiB lines: the restored tail fits the display's line limit, so the gap stays visible.
    let chunk = ("y".repeat(1023) + "\n").repeat(64);
    for _ in 0..20 {
        output(&mut live, step, &chunk);
    }
    exited(&mut live, step, Some(0), None);
    let mut restored = session();
    for r in live.records() {
        restored.replay(r.at_ms, r.event.clone()).unwrap();
    }
    assert_eq!(restored.records().len(), live.records().len());
    let st = restored.step(step).unwrap();
    assert_eq!(st.state, StepState::Succeeded);
    assert_eq!(st.elided_bytes, live.step(step).unwrap().elided_bytes);
    assert!(
        st.output.lines().any(|l| l.elided.is_some()),
        "the gap is shown after restore"
    );
    assert_eq!(
        restored.next_step_id(),
        step + 1,
        "restored ids are never reused"
    );
}

#[test]
fn events_that_contradict_the_log_are_rejected_and_change_nothing() {
    let mut s = session();
    let exit = ExitFacts::default();
    assert_eq!(
        s.apply(1, Event::CommandExited { step: 4, exit }),
        Err(Rejected::UnknownStep)
    );
    let step = started(&mut s, "true");
    exited(&mut s, step, Some(0), None);
    assert_eq!(
        s.apply(1, Event::CancelRequested { step }),
        Err(Rejected::NotRunning)
    );
    assert_eq!(
        s.apply(1, Event::CommandExited { step, exit }),
        Err(Rejected::NotRunning)
    );
    let dup = Event::InstructionRecorded {
        step,
        text: "x".into(),
    };
    assert_eq!(s.apply(1, dup), Err(Rejected::DuplicateStep));
    let zero = Event::InstructionRecorded {
        step: 0,
        text: "x".into(),
    };
    assert_eq!(s.apply(1, zero), Err(Rejected::ZeroStep));
    assert_eq!(s.records().len(), 2);
}

#[test]
fn interruption_is_its_own_outcome() {
    let mut s = session();
    let step = started(&mut s, "sleep 99");
    output(&mut s, step, "partial");
    s.interrupt_running(70, Interruption::Quit);
    let st = s.step(step).unwrap();
    assert_eq!(
        st.state,
        StepState::Interrupted {
            reason: Interruption::Quit
        }
    );
    assert_eq!(st.exit, None, "no exit was observed");
    assert_eq!(st.duration_ms(), None, "the end time is unknown");
    assert_eq!(st.output.text(), "partial");
    assert_eq!(s.status(), SessionStatus::Interrupted);
}

#[test]
fn saved_cursor_tracks_what_storage_has() {
    let mut s = session();
    let step = started(&mut s, "true");
    assert_eq!(s.unsaved().len(), 1);
    s.mark_saved();
    exited(&mut s, step, Some(0), None);
    assert_eq!(s.unsaved().len(), 1);
    assert_eq!(s.unsaved()[0].event.kind(), "command.exited");
}

#[test]
fn long_first_lines_make_short_titles() {
    let mut s = session();
    let step = s.next_step_id();
    let text = "a".repeat(80) + "\nsecond line";
    s.apply(0, Event::InstructionRecorded { step, text })
        .unwrap();
    assert_eq!(s.title().chars().count(), 49);
    assert!(s.title().ends_with('…'));
}
