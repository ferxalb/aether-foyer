use super::*;
use crate::work::Stream;

fn started(session: &mut WorkSession, line: &str) -> StepId {
    let step = session.next_step_id();
    session.apply(
        10,
        Event::CommandStarted {
            step,
            line: line.into(),
            cwd: "/p".into(),
            environment: "local".into(),
            origin: Origin::User,
            pid: 99,
        },
    );
    step
}

fn exited(session: &mut WorkSession, step: StepId, code: Option<i32>, signal: Option<i32>) {
    session.apply(
        50,
        Event::CommandExited {
            step,
            exit: ExitFacts { code, signal },
        },
    );
}

#[test]
fn command_lifecycle_projects_to_a_step() {
    let mut s = WorkSession::new(SessionId(1), 7, 0);
    assert_eq!(s.status(), SessionStatus::Empty);
    let step = started(&mut s, "cargo test");
    assert_eq!(s.status(), SessionStatus::Running);
    s.apply(
        20,
        Event::Output {
            step,
            stream: Stream::Stdout,
            text: "ok\n".into(),
        },
    );
    exited(&mut s, step, Some(0), None);
    let st = s.step(step).unwrap();
    assert_eq!(st.state, StepState::Succeeded);
    assert_eq!(st.pid, Some(99));
    assert_eq!(st.duration_ms(), Some(40));
    assert_eq!(st.output.text(), "ok");
    assert_eq!(s.status(), SessionStatus::Done);
    assert_eq!(s.title(), "cargo test");
    assert_eq!(s.log().len(), 3);
}

#[test]
fn failure_is_the_real_exit_code_and_marks_the_session() {
    let mut s = WorkSession::new(SessionId(1), 7, 0);
    let step = started(&mut s, "false");
    exited(&mut s, step, Some(1), None);
    assert_eq!(s.step(step).unwrap().state, StepState::Failed { code: 1 });
    assert_eq!(s.status(), SessionStatus::Failed);
    // A later success clears the attention.
    let next = started(&mut s, "true");
    exited(&mut s, next, Some(0), None);
    assert_eq!(s.status(), SessionStatus::Done);
}

#[test]
fn cancel_request_alone_never_ends_a_step() {
    let mut s = WorkSession::new(SessionId(1), 7, 0);
    let step = started(&mut s, "sleep 9");
    s.apply(30, Event::CancelRequested { step });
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
    let f = |code, signal| ExitFacts { code, signal };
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
}

#[test]
fn spawn_failure_and_instructions_are_steps_too() {
    let mut s = WorkSession::new(SessionId(1), 7, 0);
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
    );
    assert!(s.step(a).unwrap().state.is_failure());
    assert_eq!(s.status(), SessionStatus::Failed);
    let b = s.next_step_id();
    s.apply(
        2,
        Event::InstructionRecorded {
            step: b,
            text: "explain the failure".into(),
        },
    );
    assert_eq!(s.step(b).unwrap().state, StepState::NotSent);
    assert_eq!(
        s.status(),
        SessionStatus::Failed,
        "an instruction does not hide a failure"
    );
}

#[test]
fn log_output_is_bounded_and_elision_is_recorded() {
    let mut s = WorkSession::new(SessionId(1), 7, 0);
    let step = started(&mut s, "yes");
    let chunk = "y\n".repeat(64 * 1024);
    for _ in 0..12 {
        s.apply(
            20,
            Event::Output {
                step,
                stream: Stream::Stdout,
                text: chunk.clone(),
            },
        );
    }
    exited(&mut s, step, None, Some(15));
    let elided: Vec<_> = s
        .log()
        .iter()
        .filter_map(|r| match r.event {
            Event::OutputElided { bytes, .. } => Some(bytes),
            _ => None,
        })
        .collect();
    assert_eq!(elided, [4 * chunk.len()]);
    let jsonl = s.export_jsonl();
    let lines: Vec<serde_json::Value> = jsonl
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[0]["type"], "session");
    assert_eq!(lines.last().unwrap()["type"], "command.exited");
    assert!(lines.iter().all(|l| l["v"] == 1));
}

#[test]
fn long_first_lines_make_short_titles() {
    let mut s = WorkSession::new(SessionId(1), 7, 0);
    let step = s.next_step_id();
    let text = "a".repeat(80) + "\nsecond line";
    s.apply(0, Event::InstructionRecorded { step, text });
    assert_eq!(s.title().chars().count(), 49);
    assert!(s.title().ends_with('…'));
}
