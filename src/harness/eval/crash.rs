//! Scenario 12 and the crash simulations. A real turn (read, approved edit, approved command
//! that appends to `ran.log`, answer) is recorded; its log is then cut after every record, as
//! a crash would leave it, restored and recovered. Cuts are grouped by the boundary they fall
//! on: authorization, execution, or result recording. Recovery must never run anything (the
//! project and `ran.log` stay exactly as the crash left them), must close the turn, mark calls
//! that started but never finished as unknown and pending approvals as not run, leave a
//! conversation the provider accepts, and replay to the same state again.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::state::restore;
use super::tasks::edit;
use super::{Graded, Scenario, Trial, ensure, tree};
use crate::harness::context;
use crate::harness::journal::MemoryJournal;
use crate::harness::provider::Cancel;
use crate::harness::scripted::{Call, Scripted, answer, tools};
use crate::harness::testkit::{Answer, ScriptedUser, run};
use crate::harness::turn_loop::Limits;
use crate::work::turn::{CallState, Turn};
use crate::work::{Event, Interruption, WorkSession};

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            id: "12",
            name: "Recover after a crash with an uncertain tool outcome",
            run: uncertain,
        },
        Scenario {
            id: "C1",
            name: "Crash at every authorization/execution/result boundary",
            run: every_boundary,
        },
    ]
}

fn marked_command(id: &str) -> Call<'_> {
    (
        id,
        "run_command",
        json!({"command": "echo ran >> ran.log; sh test.sh"}),
    )
}

fn recorded(base: &Path, name: &str) -> (Vec<(u64, Event)>, Trial) {
    let replies = vec![
        tools("", &[("r1", "read_file", json!({"path": "lib/math.sh"}))]),
        tools("", &[edit("e1")]),
        tools("", &[marked_command("c1")]),
        answer("Fixed and tested."),
    ];
    let t = Trial::new(base, name, replies, vec![Answer::Allow, Answer::Allow]);
    let events = super::state::events_of(&t.run.journal.session);
    (events, t)
}

fn turn(s: &WorkSession) -> Option<&Turn> {
    s.steps().iter().rev().find_map(|st| st.turn())
}

fn runs(root: &Path) -> usize {
    std::fs::read_to_string(root.join("ran.log"))
        .unwrap_or_default()
        .lines()
        .count()
}

/// Every `tool_use` in an assistant message is answered in the next message.
fn answered(messages: &[Value]) -> bool {
    let ids = |m: &Value, kind: &str, key: &str| -> Vec<Value> {
        m["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == kind)
            .map(|b| b[key].clone())
            .collect()
    };
    messages.windows(2).all(|pair| {
        pair[0]["role"] != "assistant" || {
            let results = ids(&pair[1], "tool_result", "tool_use_id");
            ids(&pair[0], "tool_use", "id")
                .iter()
                .all(|id| results.contains(id))
        }
    })
}

fn boundary(kind: &str) -> &'static str {
    match kind {
        "tool.proposed" | "tool.approval_requested" | "tool.approved" | "tool.declined" => {
            "authorization"
        }
        "tool.started"
        | "command.started"
        | "command.output"
        | "command.exited"
        | "command.spawn_failed" => "execution",
        "tool.completed" | "tool.rejected" | "model.completed" | "model.requested"
        | "model.text" => "result",
        _ => "other",
    }
}

/// Restores `cut` records, recovers, and checks every recovery guarantee.
fn recover_at(events: &[(u64, Event)], cut: usize, root: &Path) -> Result<WorkSession, String> {
    let mut s = restore(&events[..cut], root, |_| false);
    let Some(before_turn) = turn(&s).cloned() else {
        return Ok(s);
    };
    let files = tree(root);
    s.interrupt_running(u64::MAX / 4, Interruption::Unobserved);
    let t = turn(&s).ok_or("turn lost")?;
    ensure(
        !t.is_open() && s.running_steps().next().is_none(),
        format!("cut {cut}: still open"),
    )?;
    for (old, new) in before_turn.calls.iter().zip(&t.calls) {
        match &old.state {
            CallState::Running { .. } => ensure(
                matches!(new.state, CallState::Unknown(_)),
                format!("cut {cut}: {:?}", new.state),
            )?,
            s if s.is_open() => ensure(
                new.state == CallState::NotRun,
                format!("cut {cut}: pending ran"),
            )?,
            _ => {}
        }
    }
    ensure(
        tree(root) == files,
        format!("cut {cut}: recovery changed the project"),
    )?;
    let (messages, _) = context::messages(&[], t, 0, u64::MAX)?;
    ensure(
        answered(&messages),
        format!("cut {cut}: a tool_use has no result"),
    )?;
    let again = restore(&super::state::events_of(&s), root, |_| false);
    ensure(
        again.export_jsonl() == s.export_jsonl(),
        format!("cut {cut}: replay differs"),
    )?;
    Ok(s)
}

fn every_boundary(base: &Path) -> Graded {
    let (events, t) = recorded(base, "crash");
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for cut in 1..=events.len() {
        recover_at(&events, cut, &t.repo.root)?;
        *counts
            .entry(boundary(events[cut - 1].1.kind()))
            .or_default() += 1;
    }
    ensure(runs(&t.repo.root) == 1, "the command ran more than once")?;
    ensure(
        counts.contains_key("authorization")
            && counts.contains_key("execution")
            && counts.contains_key("result"),
        format!("{counts:?}"),
    )?;
    Ok(format!(
        "{} cuts recovered ({counts:?}); nothing re-ran; ran.log = 1 line",
        events.len()
    ))
}

fn uncertain(base: &Path) -> Graded {
    let (events, t) = recorded(base, "uncertain");
    let root = &t.repo.root;
    let cut = events
        .iter()
        .rposition(|(_, e)| e.kind() == "tool.started")
        .ok_or("no started call")?
        + 1;
    let s = recover_at(&events, cut, root)?;
    let call = turn(&s)
        .and_then(|t| t.calls.iter().find(|c| c.name == "run_command"))
        .ok_or("no command")?;
    ensure(
        matches!(call.state, CallState::Unknown(_)),
        format!("{:?}", call.state),
    )?;
    let ran = runs(root);

    let provider = Arc::new(Scripted::new(vec![
        tools("", &[marked_command("c9")]),
        answer("Re-ran it."),
    ]));
    let user = ScriptedUser::new(vec![Answer::Allow]);
    let r = run(
        provider.clone(),
        root.clone(),
        "continue",
        user,
        Limits::default(),
        Some(MemoryJournal::new(s)),
        &Cancel::default(),
    );
    ensure(
        r.user.asked.len() == 1,
        "the command ran again without a fresh approval",
    )?;
    let sent = serde_json::to_string(&provider.requests()[0].messages).unwrap_or_default();
    ensure(
        sent.contains("Outcome unknown"),
        "the model was not told the outcome is unknown",
    )?;
    ensure(
        runs(root) == ran + 1,
        "the command ran other than once, after the fresh approval",
    )?;
    Ok(
        "unknown outcome recorded, not re-run by recovery; re-running needed a fresh approval"
            .into(),
    )
}
