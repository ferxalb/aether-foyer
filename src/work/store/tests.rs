use std::time::Duration;

use super::*;
use crate::work::codec::encode;
use crate::work::event::{Event, ExitFacts, Interruption, Origin, Stream};
use crate::work::ids::ProjectUid;
use crate::work::session::{ProjectRef, SessionStatus, StepState, WorkSession};

pub(super) fn temp_store(name: &str) -> StorePaths {
    let root = std::env::temp_dir().join(format!("foyer-store-{name}-{}", std::process::id()));
    fs::remove_dir_all(&root).ok();
    StorePaths::new(root.join("work"))
}

pub(super) fn project(uid: &str) -> ProjectRef {
    ProjectRef {
        uid: ProjectUid::parse(uid).unwrap(),
        name: uid.into(),
        path: Some("/p".into()),
    }
}

pub(super) fn started(step: u32, line: &str) -> Event {
    Event::CommandStarted {
        step,
        line: line.into(),
        cwd: "/p".into(),
        environment: "local".into(),
        origin: Origin::User,
        pid: 4242,
    }
}

pub(super) fn exited(step: u32, code: i32) -> Event {
    Event::CommandExited {
        step,
        exit: ExitFacts {
            code: Some(code),
            ..Default::default()
        },
    }
}

/// Hands a session's unsaved records to the writer, as the work surface does.
pub(super) fn save(writer: &Writer, session: &mut WorkSession) {
    let lines = session
        .unsaved()
        .iter()
        .map(|r| encode(&r.event, r.at_ms).to_string())
        .collect();
    writer.send(Op::Append {
        header: session.header(),
        lines,
        sync: true,
    });
    session.mark_saved();
}

pub(super) fn flushed(writer: &Writer) {
    assert!(writer.flush(Duration::from_secs(10)));
}

#[test]
fn sessions_survive_a_restart_with_their_steps_and_times() {
    let paths = temp_store("restart");
    let (writer, failures) = Writer::spawn(paths.clone());
    let mut a = WorkSession::new(SessionId(0xa), project("one"), 100);
    for (at, event) in [
        (110, started(1, "cargo test")),
        (
            120,
            Event::Output {
                step: 1,
                stream: Stream::Stdout,
                text: "ok\n".into(),
            },
        ),
        (130, exited(1, 0)),
        (140, started(2, "false")),
        (150, exited(2, 1)),
        (
            160,
            Event::InstructionRecorded {
                step: 3,
                text: "why did it fail?".into(),
            },
        ),
    ] {
        a.apply(at, event).unwrap();
    }
    save(&writer, &mut a);
    let mut b = WorkSession::new(SessionId(0xb), project("two"), 200);
    b.apply(
        210,
        Event::InstructionRecorded {
            step: 1,
            text: "plan".into(),
        },
    )
    .unwrap();
    save(&writer, &mut b);
    flushed(&writer);
    assert!(failures.try_recv().is_err());

    let loaded = load(&paths, 999);
    assert_eq!(loaded.sessions.len(), 2);
    assert!(loaded.unreadable.is_empty());
    let r = &loaded.sessions[0];
    assert_eq!((r.id, r.created_ms, &r.project), (a.id, 100, &a.project));
    assert_eq!(r.steps().len(), 3);
    assert_eq!(r.step(1).unwrap().state, StepState::Succeeded);
    assert_eq!(r.step(1).unwrap().output.text(), "ok");
    assert_eq!(r.step(1).unwrap().started_ms, 110);
    assert_eq!(r.step(1).unwrap().duration_ms(), Some(20));
    assert_eq!(r.step(2).unwrap().state, StepState::Failed { code: 1 });
    assert_eq!(r.step(3).unwrap().state, StepState::NotSent);
    assert_eq!(r.status(), SessionStatus::Failed);
    assert_eq!(loaded.sessions[1].status(), SessionStatus::Recorded);
    assert!(r.unsaved().is_empty(), "nothing to recover");
    assert_eq!(
        r.export_jsonl(),
        a.export_jsonl(),
        "the log is reproduced exactly"
    );
}

#[cfg(unix)]
#[test]
fn storage_is_owner_only_and_loosened_permissions_are_tightened() {
    use std::os::unix::fs::PermissionsExt as _;
    let paths = temp_store("perms");
    fs::create_dir_all(paths.sessions()).unwrap();
    fs::set_permissions(&paths.root, fs::Permissions::from_mode(0o755)).unwrap();
    let (writer, _) = Writer::spawn(paths.clone());
    let mut s = WorkSession::new(SessionId(1), project("p"), 0);
    s.apply(
        1,
        Event::InstructionRecorded {
            step: 1,
            text: "secret".into(),
        },
    )
    .unwrap();
    save(&writer, &mut s);
    writer.send(Op::State(State::default().encode()));
    flushed(&writer);
    let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&paths.root), 0o700);
    assert_eq!(mode(&paths.sessions()), 0o700);
    assert_eq!(mode(&paths.session_file(s.id)), 0o600);
    assert_eq!(mode(&paths.state_file()), 0o600);
}

#[test]
fn running_commands_are_restored_as_interrupted_and_never_rerun() {
    let paths = temp_store("interrupted");
    let marker = paths.root.with_file_name("replayed-marker");
    let (writer, _) = Writer::spawn(paths.clone());
    let mut s = WorkSession::new(SessionId(3), project("p"), 0);
    s.apply(1, started(1, &format!("touch {}", marker.display())))
        .unwrap();
    s.apply(2, Event::CancelRequested { step: 1 }).unwrap();
    save(&writer, &mut s);
    flushed(&writer);
    drop(writer); // Foyer stops without an end record, as in a crash.

    let mut loaded = load(&paths, 500);
    assert_eq!(loaded.recovered, 1);
    let r = &mut loaded.sessions[0];
    let step = r.step(1).unwrap();
    assert_eq!(
        step.state,
        StepState::Interrupted {
            reason: Interruption::Unobserved
        }
    );
    assert!(
        step.cancel_requested,
        "the request is history, not a result"
    );
    assert_eq!(step.exit, None);
    assert_eq!(r.status(), SessionStatus::Interrupted);
    assert!(!marker.exists(), "replay must not execute anything");
    assert_eq!(
        r.unsaved().len(),
        1,
        "the interruption is recorded explicitly"
    );

    let (writer, _) = Writer::spawn(paths.clone());
    save(&writer, r);
    flushed(&writer);
    let again = load(&paths, 900);
    assert_eq!(again.recovered, 0, "recovery happens once");
    assert_eq!(again.sessions[0].records().last().unwrap().at_ms, 500);
}

#[test]
fn a_cut_off_last_line_is_kept_and_the_next_append_starts_cleanly() {
    let paths = temp_store("partial");
    let (writer, _) = Writer::spawn(paths.clone());
    let mut s = WorkSession::new(SessionId(4), project("p"), 0);
    s.apply(1, started(1, "make")).unwrap();
    save(&writer, &mut s);
    flushed(&writer);
    drop(writer);
    let file = paths.session_file(s.id);
    let mut bytes = fs::read(&file).unwrap();
    let cut = r#"{"v":1,"at":2,"type":"output","step":1,"stream":"stdout","te"#;
    bytes.extend_from_slice(cut.as_bytes());
    fs::write(&file, &bytes).unwrap();

    let mut loaded = load(&paths, 10);
    let r = &mut loaded.sessions[0];
    assert!(r.skipped.incomplete);
    assert_eq!(r.skipped.unsupported, 0);
    assert_eq!(
        r.step(1).unwrap().state,
        StepState::Interrupted {
            reason: Interruption::Unobserved
        }
    );

    let (writer, _) = Writer::spawn(paths.clone());
    save(&writer, r);
    flushed(&writer);
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains(&format!("{cut}\n")),
        "the fragment is preserved on its own line"
    );
    let again = load(&paths, 20);
    let r = &again.sessions[0];
    assert!(!r.skipped.incomplete);
    assert_eq!(r.skipped.unsupported, 1);
    assert_eq!(r.status(), SessionStatus::Interrupted);
}

#[test]
fn unreadable_newer_and_contradictory_records_are_skipped_and_preserved() {
    let paths = temp_store("corrupt");
    paths.prepare().unwrap();
    let id = SessionId(5);
    let header =
        crate::work::codec::encode_header(&WorkSession::new(id, project("p"), 0).header(), None);
    let lines = [
        header.to_string(),
        encode(&started(1, "ls"), 1).to_string(),
        "{not json".into(),
        r#"{"v":2,"at":2,"type":"output","step":1,"stream":"stdout","text":"from the future"}"#
            .into(),
        r#"{"v":1,"at":2,"type":"tool.proposed","step":1}"#.into(),
        encode(&exited(7, 0), 3).to_string(),
        encode(&exited(1, 0), 4).to_string(),
    ];
    let original = lines.join("\n") + "\n";
    fs::write(paths.session_file(id), &original).unwrap();
    fs::write(
        paths.sessions().join("0000000000000009.jsonl"),
        "no header\n",
    )
    .unwrap();
    fs::write(paths.sessions().join("notes.txt"), "ignored").unwrap();

    let loaded = load(&paths, 10);
    assert_eq!(loaded.sessions.len(), 1);
    let r = &loaded.sessions[0];
    assert_eq!(r.skipped.unsupported, 3);
    assert_eq!(r.skipped.rejected, 1);
    assert_eq!(r.step(1).unwrap().state, StepState::Succeeded);
    assert_eq!(
        loaded.unreadable,
        [paths.sessions().join("0000000000000009.jsonl")]
    );
    assert_eq!(
        fs::read_to_string(paths.session_file(id)).unwrap(),
        original,
        "never rewritten"
    );
}

#[test]
fn a_write_failure_is_reported_once_and_stops_that_session() {
    let paths = temp_store("failure");
    fs::create_dir_all(&paths.root).unwrap();
    // A file where the sessions directory should be: every append fails, even as root.
    fs::write(paths.sessions(), "in the way").unwrap();
    let (writer, failures) = Writer::spawn(paths.clone());
    let mut s = WorkSession::new(SessionId(6), project("p"), 0);
    s.apply(1, started(1, "ls")).unwrap();
    save(&writer, &mut s);
    s.apply(2, exited(1, 0)).unwrap();
    save(&writer, &mut s);
    flushed(&writer);
    let failure = failures.try_recv().expect("reported");
    assert_eq!(failure.session, Some(s.id));
    assert!(!failure.message.is_empty());
    assert!(
        failures.try_recv().is_err(),
        "reported once; later appends are not attempted"
    );
}

#[test]
fn universal_control_edits_survive_writer_restart_and_remain_interactive() {
    use crate::work::{
        synthetic,
        turn_event::{Authority, TurnEvent as T},
    };
    let paths = temp_store("universal");
    let (writer, failures) = Writer::spawn(paths.clone());
    let mut s = WorkSession::new(SessionId(0xc), project("universal"), 100);
    for event in synthetic::open_turn(1, "Estimate") {
        s.apply(101, Event::Turn(event)).unwrap();
    }
    s.apply(
        102,
        Event::Turn(T::ToolProposed {
            step: 1,
            call: 1,
            request: 1,
            index: 0,
            id: "v1".into(),
            name: "render_visualization".into(),
            input: crate::work::universal::fixture(),
        }),
    )
    .unwrap();
    let mut close = synthetic::close_turn(1).into_iter();
    s.apply(103, Event::Turn(close.next().unwrap())).unwrap();
    s.apply(
        104,
        Event::Turn(T::ToolStarted {
            step: 1,
            call: 1,
            authority: Authority::Policy,
            command: None,
        }),
    )
    .unwrap();
    s.apply(
        105,
        Event::Turn(T::ToolCompleted {
            step: 1,
            call: 1,
            ok: true,
            result: "Published".into(),
        }),
    )
    .unwrap();
    s.apply(106, Event::Turn(close.next().unwrap())).unwrap();
    save(&writer, &mut s);
    s.apply(
        107,
        Event::Turn(T::ValueChanged {
            step: 1,
            call: 1,
            component: "hours".into(),
            value: 30.,
        }),
    )
    .unwrap();
    save(&writer, &mut s);
    flushed(&writer);
    drop(writer);
    assert!(failures.try_recv().is_err());
    let mut loaded = load(&paths, 999);
    assert!(loaded.unreadable.is_empty());
    let restored = &mut loaded.sessions[0];
    assert!(!restored.skipped.any());
    assert_eq!(restored.export_jsonl(), s.export_jsonl());
    let surface = restored.step(1).unwrap().turn().unwrap().calls[0]
        .surface
        .as_ref()
        .unwrap();
    assert_eq!(surface.value(&surface.components[2]), 2250.);
    restored
        .apply(
            1000,
            Event::Turn(T::ValueChanged {
                step: 1,
                call: 1,
                component: "rate".into(),
                value: 100.,
            }),
        )
        .unwrap();
    let surface = restored.step(1).unwrap().turn().unwrap().calls[0]
        .surface
        .as_ref()
        .unwrap();
    assert_eq!(surface.value(&surface.components[2]), 3000.);
    assert_eq!(restored.steps().len(), 1);
}

include!("universal_tree_tests.rs");
