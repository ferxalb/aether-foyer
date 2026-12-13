//! The reducer as the last line of defense: invalid orderings and duplicate tool results,
//! applied on top of prefixes of a real recorded turn (read, approved edit, approved command).
//! Each must be rejected and leave the session byte-for-byte unchanged.

use std::path::Path;

use super::tasks::{edit, test_command};
use super::{Graded, Scenario, Trial, ensure};
use crate::harness::scripted::{answer, tools};
use crate::harness::testkit::{Answer, project};
use crate::work::Event;
use crate::work::codec::{Decoded, decode};
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn_event::{Authority, TurnEvent as T};

pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        id: "S1",
        name: "Reject invalid orderings and duplicate results",
        run: orderings,
    }]
}

/// The recorded events of a complete, approved turn, in order.
pub fn recorded(base: &Path, name: &str) -> (Vec<(u64, Event)>, Trial) {
    let replies = vec![
        tools(
            "",
            &[(
                "r1",
                "read_file",
                serde_json::json!({"path": "lib/math.sh"}),
            )],
        ),
        tools("", &[edit("e1")]),
        tools("", &[test_command("c1")]),
        answer("Fixed and tested."),
    ];
    let t = Trial::new(base, name, replies, vec![Answer::Allow, Answer::Allow]);
    let events = events_of(&t.run.journal.session);
    (events, t)
}

/// A session's events as its saved log holds them (encoded, then decoded).
pub fn events_of(s: &WorkSession) -> Vec<(u64, Event)> {
    s.export_jsonl()
        .lines()
        .filter_map(|l| match decode(l) {
            Decoded::Event { at, event } => Some((at, event)),
            _ => None,
        })
        .collect()
}

/// A session restored from `events` up to and including the first one `until` matches.
pub fn restore(
    events: &[(u64, Event)],
    root: &Path,
    until: impl Fn(&Event) -> bool,
) -> WorkSession {
    let mut s = WorkSession::new(SessionId(1), project(root), 0);
    for (at, event) in events {
        let stop = until(event);
        let _ = s.replay(*at, event.clone());
        if stop {
            break;
        }
    }
    s
}

fn turn_event(e: &Event) -> Option<&T> {
    match e {
        Event::Turn(t) => Some(t),
        _ => None,
    }
}

fn rejects(s: &mut WorkSession, event: T, what: &str) -> Result<(), String> {
    let before = s.export_jsonl();
    ensure(
        s.apply(u64::MAX / 2, Event::Turn(event)).is_err(),
        format!("accepted: {what}"),
    )?;
    ensure(
        s.export_jsonl() == before,
        format!("a rejected event changed the session: {what}"),
    )
}

fn orderings(base: &Path) -> Graded {
    let (events, t) = recorded(base, "orderings");
    let root = t.repo.root.clone();
    let step = events.iter().find_map(|(_, e)| match turn_event(e)? {
        T::Submitted { step, .. } => Some(*step),
        _ => None,
    });
    let step = step.ok_or("no turn recorded")?;
    let (call, binding) = events
        .iter()
        .find_map(|(_, e)| match turn_event(e)? {
            T::ToolApprovalRequested { call, binding, .. } => Some((*call, binding.clone())),
            _ => None,
        })
        .ok_or("no approval recorded")?;
    let mut checks = 0;

    let mut s = restore(&events, &root, |e| {
        matches!(turn_event(e), Some(T::ToolApprovalRequested { .. }))
    });
    rejects(
        &mut s,
        T::ToolStarted {
            step,
            call,
            authority: Authority::User,
            command: None,
        },
        "start before approval",
    )?;
    rejects(
        &mut s,
        T::ToolStarted {
            step,
            call,
            authority: Authority::Policy,
            command: None,
        },
        "an edit on policy authority",
    )?;
    rejects(
        &mut s,
        T::ToolApproved {
            step,
            call,
            binding: format!("{binding}x"),
        },
        "approval with another binding",
    )?;
    rejects(
        &mut s,
        T::ToolCompleted {
            step,
            call,
            ok: true,
            result: "done".into(),
        },
        "a result for a call never started",
    )?;
    checks += 4;

    let mut s = restore(&events, &root, |e| {
        matches!(turn_event(e), Some(T::ToolCompleted { .. }))
    });
    let first = events
        .iter()
        .find_map(|(_, e)| match turn_event(e)? {
            T::ToolCompleted { call, .. } => Some(*call),
            _ => None,
        })
        .ok_or("no result recorded")?;
    rejects(
        &mut s,
        T::ToolCompleted {
            step,
            call: first,
            ok: true,
            result: "again".into(),
        },
        "a duplicate result",
    )?;
    rejects(
        &mut s,
        T::ToolUnknown {
            step,
            call: first,
            reason: "late".into(),
        },
        "unknown after a result",
    )?;
    rejects(
        &mut s,
        T::ToolCompleted {
            step,
            call: 99,
            ok: true,
            result: "?".into(),
        },
        "a result for an unknown call",
    )?;
    checks += 3;

    let mut s = restore(&events, &root, |e| {
        matches!(turn_event(e), Some(T::ModelRequested { .. }))
    });
    rejects(
        &mut s,
        T::ModelRequested {
            step,
            request: 2,
            estimate: 1,
        },
        "a second request while one is open",
    )?;
    rejects(
        &mut s,
        T::ModelText {
            step,
            request: 2,
            index: 0,
            text: "x".into(),
        },
        "text for a request never made",
    )?;
    checks += 2;

    let mut s = restore(&events, &root, |_| false);
    ensure(
        s.steps()
            .iter()
            .any(|st| st.turn().is_some_and(|t| !t.is_open())),
        "the recorded turn is not closed",
    )?;
    rejects(
        &mut s,
        T::ModelRequested {
            step,
            request: 9,
            estimate: 1,
        },
        "a request after the turn ended",
    )?;
    rejects(
        &mut s,
        T::ToolCompleted {
            step,
            call,
            ok: true,
            result: "again".into(),
        },
        "a duplicate result after the end",
    )?;
    checks += 2;
    Ok(format!(
        "{checks} invalid events rejected; the session was unchanged after each"
    ))
}
