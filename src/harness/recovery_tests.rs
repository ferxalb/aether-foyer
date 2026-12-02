//! Crash simulation at every record boundary of a real turn (read, approved edit, approved
//! command, continuation): the log is cut after each record, restored and recovered. Recovery
//! must close every turn, mark started-but-unfinished calls unknown, never run anything,
//! leave a context the provider accepts (a result for every proposed call), and require a
//! fresh approval for anything the model proposes again.

use std::sync::Arc;

use serde_json::{Value, json};

use super::context;
use super::fixture_repo::FixtureRepo;
use super::journal::MemoryJournal;
use super::provider::Cancel;
use super::scripted::{Scripted, answer, tools};
use super::testkit::{Answer, ScriptedUser, project, run};
use super::turn_loop::Limits;
use crate::work::Interruption;
use crate::work::codec::{Decoded, decode};
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn::{CallState, Turn};
use crate::work::turn_event::Outcome;

fn full_run(repo: &FixtureRepo) -> Vec<String> {
    let replies = vec![
        tools(
            "Reading.",
            &[("r1", "read_file", json!({"path": "lib/math.sh"}))],
        ),
        tools(
            "",
            &[(
                "e1",
                "edit_file",
                json!({"path": "lib/math.sh", "old_text": "$1 - $2", "new_text": "$1 + $2"}),
            )],
        ),
        tools(
            "",
            &[("c1", "run_command", json!({"command": "sh test.sh"}))],
        ),
        answer("Fixed and verified by the test."),
    ];
    let user = ScriptedUser::new(vec![Answer::Allow, Answer::Allow]);
    let provider = Arc::new(Scripted::new(replies));
    let r = run(
        provider,
        repo.root.clone(),
        "fix add",
        user,
        Limits::default(),
        None,
        &Cancel::default(),
    );
    assert_eq!(r.ended.as_ref().unwrap().outcome, Outcome::Completed);
    r.journal
        .session
        .export_jsonl()
        .lines()
        .skip(1)
        .map(str::to_string)
        .collect()
}

fn restore(lines: &[String], repo: &FixtureRepo) -> WorkSession {
    let mut s = WorkSession::new(SessionId(1), project(&repo.root), 0);
    for line in lines {
        let Decoded::Event { at, event } = decode(line) else {
            panic!("{line}")
        };
        s.replay(at, event).unwrap();
    }
    s
}

/// Every `tool_use` in an assistant message is answered in the next user message.
fn answered(messages: &[Value]) -> bool {
    messages.windows(2).all(|pair| {
        let ids: Vec<&Value> = pair[0]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "tool_use")
            .map(|b| &b["id"])
            .collect();
        let results: Vec<&Value> = pair[1]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "tool_result")
            .map(|b| &b["tool_use_id"])
            .collect();
        pair[0]["role"] != "assistant" || ids.iter().all(|id| results.contains(id))
    })
}

#[test]
fn a_crash_after_any_record_recovers_without_running_anything() {
    let repo = FixtureRepo::create(&std::env::temp_dir(), "crash").unwrap();
    let lines = full_run(&repo);
    assert!(lines.len() > 20, "{}", lines.len());
    for cut in 1..=lines.len() {
        let before = repo.read("lib/math.sh");
        let mut s = restore(&lines[..cut], &repo);
        let started: Vec<u32> = turn(&s)
            .calls
            .iter()
            .filter(|c| matches!(c.state, CallState::Running { .. }))
            .map(|c| c.call)
            .collect();
        let open: Vec<u32> = turn(&s)
            .calls
            .iter()
            .filter(|c| c.state.is_open())
            .map(|c| c.call)
            .collect();
        s.interrupt_running(5, Interruption::Unobserved);
        let t = turn(&s);
        assert!(
            !t.is_open() && s.running_steps().next().is_none(),
            "cut {cut}"
        );
        for c in &t.calls {
            if started.contains(&c.call) {
                assert!(
                    matches!(c.state, CallState::Unknown(_)),
                    "cut {cut}: {:?}",
                    c.state
                );
            }
            if open.contains(&c.call) {
                assert_eq!(
                    c.state,
                    CallState::NotRun,
                    "cut {cut}: pending approvals never run"
                );
            }
        }
        assert_eq!(
            repo.read("lib/math.sh"),
            before,
            "cut {cut}: recovery ran nothing"
        );
        let (messages, _) = context::messages(&[], t, 0, u64::MAX).unwrap();
        assert!(answered(&messages), "cut {cut}: {messages:?}");
        let recovered: Vec<String> = s
            .export_jsonl()
            .lines()
            .skip(1)
            .map(str::to_string)
            .collect();
        let again = restore(&recovered, &repo);
        assert_eq!(again.export_jsonl(), s.export_jsonl(), "cut {cut}");
    }
}

fn turn(s: &WorkSession) -> &Turn {
    s.steps().iter().find_map(|st| st.turn()).unwrap()
}

#[test]
fn continuing_after_an_unknown_outcome_needs_a_fresh_approval() {
    let repo = FixtureRepo::create(&std::env::temp_dir(), "resume").unwrap();
    let lines = full_run(&repo);
    std::fs::write(repo.root.join("lib/math.sh"), super::fixture_repo::BUGGY).unwrap();
    // Cut right after the edit's `tool.started`: it may or may not have been written.
    let cut = lines
        .iter()
        .position(|l| l.contains("\"tool.started\"") && l.contains("\"user\""))
        .unwrap()
        + 1;
    let mut s = restore(&lines[..cut], &repo);
    s.interrupt_running(5, Interruption::Unobserved);
    let edit = json!({"path": "lib/math.sh", "old_text": "$1 - $2", "new_text": "$1 + $2"});
    let provider = Arc::new(Scripted::new(vec![
        tools("", &[("e9", "edit_file", edit)]),
        answer("Done."),
    ]));
    let journal = MemoryJournal::new(s);
    let user = ScriptedUser::new(vec![Answer::Allow]);
    let r = run(
        provider.clone(),
        repo.root.clone(),
        "continue",
        user,
        Limits::default(),
        Some(journal),
        &Cancel::default(),
    );
    assert_eq!(r.ended.as_ref().unwrap().outcome, Outcome::Completed);
    assert_eq!(
        r.user.asked.len(),
        1,
        "the earlier approval does not carry over"
    );
    let sent = provider.requests()[0].messages.clone();
    let text = serde_json::to_string(&sent).unwrap();
    assert!(text.contains("Outcome unknown (unobserved)"), "{text}");
    assert!(
        text.contains("the previous turn ended as interrupted"),
        "{text}"
    );
    assert!(answered(&sent));
    assert_eq!(repo.read("lib/math.sh"), super::fixture_repo::FIXED);
}
