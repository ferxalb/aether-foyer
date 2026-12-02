//! Store tests for deletion, size limits and identifiers. Shared helpers are in `tests.rs`.

use std::fs;

use super::tests::{exited, flushed, project, save, started, temp_store};
use super::*;
use crate::work::event::{Event, Stream};
use crate::work::session::WorkSession;

#[test]
fn deletion_removes_history_from_disk() {
    let paths = temp_store("delete");
    let (writer, _) = Writer::spawn(paths.clone());
    let mut kept = WorkSession::new(SessionId(7), project("p"), 0);
    let mut gone = WorkSession::new(SessionId(8), project("p"), 1);
    for s in [&mut kept, &mut gone] {
        s.apply(
            1,
            Event::InstructionRecorded {
                step: 1,
                text: "x".into(),
            },
        )
        .unwrap();
        save(&writer, s);
    }
    writer.send(Op::Delete(gone.id));
    flushed(&writer);
    let loaded = load(&paths, 0);
    assert_eq!(
        loaded.sessions.iter().map(|s| s.id).collect::<Vec<_>>(),
        [kept.id]
    );
    writer.send(Op::State(State::default().encode()));
    writer.send(Op::DeleteAll);
    flushed(&writer);
    assert!(load(&paths, 0).sessions.is_empty());
    assert!(!paths.state_file().exists());
}

#[test]
fn output_past_the_budget_is_bounded_on_disk_and_marked_after_restore() {
    let paths = temp_store("budget");
    let (writer, _) = Writer::spawn(paths.clone());
    let mut s = WorkSession::new(SessionId(9), project("p"), 0);
    s.apply(1, started(1, "yes")).unwrap();
    let chunk = ("y".repeat(1023) + "\n").repeat(16);
    for _ in 0..400 {
        s.apply(
            2,
            Event::Output {
                step: 1,
                stream: Stream::Stdout,
                text: chunk.clone(),
            },
        )
        .unwrap();
        save(&writer, &mut s);
    }
    s.apply(3, exited(1, 0)).unwrap();
    save(&writer, &mut s);
    flushed(&writer);
    let size = fs::metadata(paths.session_file(s.id)).unwrap().len();
    let budget = crate::work::budget::LOG_HEAD_BYTES + crate::work::budget::LOG_TAIL_BYTES;
    assert!(
        size < budget + 64 * 1024,
        "{size} bytes on disk for 6.4 MB of output"
    );
    let loaded = load(&paths, 0);
    let step = loaded.sessions[0].step(1).unwrap();
    assert_eq!(step.elided_bytes, 400 * chunk.len() as u64 - budget);
    assert_eq!(
        step.output.lines().filter(|l| l.elided.is_some()).count(),
        1
    );
}

#[test]
fn restored_ids_never_collide_with_new_ones() {
    let paths = temp_store("ids");
    let (writer, _) = Writer::spawn(paths.clone());
    let mut s = WorkSession::new(SessionId::fresh(|_| false), project("p"), 0);
    for step in 1..=3 {
        s.apply(
            1,
            Event::InstructionRecorded {
                step,
                text: "x".into(),
            },
        )
        .unwrap();
    }
    save(&writer, &mut s);
    flushed(&writer);
    let mut loaded = load(&paths, 0);
    let known: Vec<SessionId> = loaded.sessions.iter().map(|s| s.id).collect();
    let fresh = SessionId::fresh(|id| known.contains(&id));
    assert!(!known.contains(&fresh));
    assert_eq!(loaded.sessions[0].next_step_id(), 4);
}

#[test]
fn a_colliding_id_never_appends_to_another_sessions_file() {
    let paths = temp_store("collision");
    let (writer, _) = Writer::spawn(paths.clone());
    let mut first = WorkSession::new(SessionId(10), project("p"), 1);
    first
        .apply(
            1,
            Event::InstructionRecorded {
                step: 1,
                text: "mine".into(),
            },
        )
        .unwrap();
    save(&writer, &mut first);
    flushed(&writer);
    drop(writer);
    let before = fs::read(paths.session_file(first.id)).unwrap();
    // A later run, with a different session that drew the same id.
    let (other_writer, other_failures) = Writer::spawn(paths.clone());
    let mut other = WorkSession::new(SessionId(10), project("p"), 2);
    other
        .apply(
            1,
            Event::InstructionRecorded {
                step: 1,
                text: "theirs".into(),
            },
        )
        .unwrap();
    save(&other_writer, &mut other);
    flushed(&other_writer);
    assert_eq!(fs::read(paths.session_file(first.id)).unwrap(), before);
    assert_eq!(other_failures.try_recv().unwrap().session, Some(other.id));
}

/// The barrier answers only after the session's records are on disk and synchronized, and
/// refuses for a session that has no file or can no longer be written.
#[test]
fn the_durability_barrier_confirms_written_records_or_says_why_not() {
    let paths = temp_store("barrier");
    let (writer, _failures) = Writer::spawn(paths.clone());
    let mut session = WorkSession::new(SessionId(0xb1), project("p"), 1);
    session.apply(2, started(1, "true")).unwrap();
    save(&writer, &mut session);
    let (tx, rx) = async_channel::bounded(1);
    writer.send(Op::Barrier {
        session: session.id,
        done: tx,
    });
    assert_eq!(rx.recv_blocking().unwrap(), Ok(()));
    let text = fs::read_to_string(paths.session_file(session.id)).unwrap();
    assert!(
        text.contains("command.started"),
        "written before the answer"
    );

    let (tx, rx) = async_channel::bounded(1);
    writer.send(Op::Barrier {
        session: SessionId(0xdead),
        done: tx,
    });
    assert!(
        rx.recv_blocking().unwrap().is_err(),
        "no file, no durability"
    );
    fs::remove_dir_all(paths.root.parent().unwrap()).ok();
}
