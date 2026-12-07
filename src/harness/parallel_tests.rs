//! Parallel reads through the real loop (cut 005.3.2): ordered records, the width bound, the
//! serial barrier around an edit, repeat limits counted across reads in flight, and a stop
//! while reads run.

use std::sync::Arc;

use serde_json::{Value, json};

use super::fixture_repo::{FIXED, FixtureRepo};
use super::journal::{Journal, MemoryJournal};
use super::loop_tests::{edit_call, go_with, outcome};
use super::provider::Cancel;
use super::scripted::{Call, Scripted, answer, tools};
use super::testkit::{Answer, ScriptedUser, project};
use super::turn_loop::{Limits, TurnSetup, run_turn};
use crate::work::event::{Event, StepId};
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn::CallState;
use crate::work::turn_event::{Authority, Outcome, TurnEvent as T};

const IDS: [&str; 8] = ["r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8"];

fn reads(n: usize) -> Vec<Call<'static>> {
    let inputs = [
        ("read_file", json!({"path": "lib/math.sh"})),
        ("search_text", json!({"query": "add"})),
        ("list_files", json!({})),
        ("read_file", json!({"path": "README.md"})),
        ("search_text", json!({"query": "echo", "path": "lib"})),
        ("read_file", json!({"path": "test.sh"})),
        ("list_files", json!({"path": "notes"})),
        // Contextual search (cut 005.3.3) takes the same parallel path.
        ("search_text", json!({"query": "calc", "context_lines": 2})),
    ];
    (0..n)
        .map(|i| (IDS[i], inputs[i].0, inputs[i].1.clone()))
        .collect()
}

fn width(n: usize) -> Limits {
    Limits {
        read_width: n,
        ..Limits::default()
    }
}

/// `S<call>` and `C<call>` for each start and completion, in journal order.
fn tool_log(records: &[crate::work::session::Record]) -> Vec<String> {
    records
        .iter()
        .filter_map(|r| match &r.event {
            Event::Turn(T::ToolStarted { call, .. }) => Some(format!("S{call}")),
            Event::Turn(T::ToolCompleted { call, .. }) => Some(format!("C{call}")),
            Event::Turn(T::ToolApprovalRequested { call, .. }) => Some(format!("A{call}")),
            _ => None,
        })
        .collect()
}

fn results(messages: &[Value]) -> Vec<(String, String)> {
    let content = messages.last().unwrap()["content"].as_array().unwrap();
    content
        .iter()
        .map(|r| {
            let text = r["content"].as_str().map(str::to_string);
            (
                r["tool_use_id"].as_str().unwrap().into(),
                text.unwrap_or_default(),
            )
        })
        .collect()
}

#[test]
fn reads_overlap_within_the_width_and_are_recorded_in_proposal_order() {
    let mut seen = Vec::new();
    for w in [1, 4] {
        let replies = vec![tools("Looking.", &reads(8)), answer("Done.")];
        let name = format!("parallel-order-{w}");
        let (r, provider, repo) = go_with(&name, replies, ScriptedUser::default(), width(w));
        assert_eq!(outcome(&r), Outcome::Completed);
        let done = CallState::Done {
            authority: Authority::Policy,
            ok: true,
        };
        assert!(r.turn().calls.iter().all(|c| c.state == done));
        let log = tool_log(r.journal.session.records());
        let order = |kind: char| -> Vec<String> {
            log.iter()
                .filter(|e| e.starts_with(kind))
                .cloned()
                .collect()
        };
        let all = |kind: char| -> Vec<String> { (1..=8).map(|c| format!("{kind}{c}")).collect() };
        assert_eq!(order('S'), all('S'), "started in proposal order");
        assert_eq!(order('C'), all('C'), "completed in proposal order");
        let mut open = 0usize;
        let mut peak = 0;
        for e in &log {
            open = if e.starts_with('S') {
                open + 1
            } else {
                open - 1
            };
            peak = peak.max(open);
        }
        assert!(peak <= 2 * w, "width {w}: at most 2 x width open: {log:?}");
        if w == 1 {
            let serial: Vec<String> = (1..=8)
                .flat_map(|c| [format!("S{c}"), format!("C{c}")])
                .collect();
            assert_eq!(log, serial, "width 1 is the serial path");
        }
        let got = results(&provider.requests()[1].messages);
        assert_eq!(got.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), IDS);
        seen.push(got);
        repo.remove();
    }
    assert_eq!(seen[0], seen[1], "results do not depend on the width");
}

#[test]
fn an_edit_waits_for_reads_before_it_and_reads_after_it_see_the_change() {
    let (id, tool, input) = edit_call();
    let mut calls = reads(2);
    calls.push((id, tool, input));
    calls.push(("r9", "read_file", json!({"path": "lib/math.sh"})));
    calls.push(("r10", "search_text", json!({"query": "$1 + $2"})));
    let replies = vec![tools("Fixing.", &calls), answer("Fixed.")];
    let user = ScriptedUser::new(vec![Answer::Allow]);
    let (r, provider, repo) = go_with("parallel-barrier", replies, user, width(4));
    assert_eq!(outcome(&r), Outcome::Completed);
    assert_eq!(repo.read("lib/math.sh"), FIXED);
    let log = tool_log(r.journal.session.records());
    assert_eq!(
        log,
        [
            "S1", "S2", "C1", "C2", "A3", "S3", "C3", "S4", "S5", "C4", "C5"
        ]
    );
    let got = results(&provider.requests()[1].messages);
    assert!(got[0].1.contains("$1 - $2"), "the read before the edit");
    assert!(got[3].1.contains("$1 + $2"), "the read after the edit");
    assert!(
        got[4].1.contains("lib/math.sh"),
        "the search after the edit"
    );
    repo.remove();
}

#[test]
fn repeats_in_flight_count_toward_the_repeat_limit() {
    let same = ("read_file", json!({"path": "README.md"}));
    let calls: Vec<Call> = IDS[..5]
        .iter()
        .map(|id| (*id, same.0, same.1.clone()))
        .collect();
    let replies = vec![tools("Again.", &calls), answer("Done.")];
    let (r, _, repo) = go_with(
        "parallel-repeat",
        replies,
        ScriptedUser::default(),
        width(8),
    );
    let states: Vec<bool> = r
        .turn()
        .calls
        .iter()
        .map(|c| matches!(c.state, CallState::Done { .. }))
        .collect();
    assert_eq!(states, [true, true, true, false, false]);
    assert!(matches!(&r.turn().calls[3].state, CallState::Rejected(w) if w.contains("3 times")));
    repo.remove();
}

/// A journal that presses Stop as soon as call `at` is recorded as started.
struct StopAt {
    inner: MemoryJournal,
    at: u32,
    cancel: Cancel,
}

impl Journal for StopAt {
    fn record(&mut self, event: Event) -> Result<(), String> {
        if matches!(&event, Event::Turn(T::ToolStarted { call, .. }) if *call == self.at) {
            self.cancel.request();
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

#[test]
fn a_stop_admits_no_more_reads_and_records_those_in_flight() {
    let repo = FixtureRepo::create(&std::env::temp_dir(), "parallel-stop").unwrap();
    let cancel = Cancel::default();
    let session = WorkSession::new(SessionId(1), project(&repo.root), 0);
    let mut journal = StopAt {
        inner: MemoryJournal::new(session),
        at: 2,
        cancel: cancel.clone(),
    };
    let setup = TurnSetup {
        attachments: Default::default(),
        session: SessionId(1),
        project: project(&repo.root),
        step: journal.inner.session.next_step_id(),
        text: "look".into(),
        provider: Arc::new(Scripted::new(vec![tools("Looking.", &reads(6))])),
        model: "fixture-model".into(),
        effort: None,
        root: repo.root.clone(),
        shell: crate::terminal::posix_sh().into(),
        earlier: Vec::new(),
        instructions: Vec::new(),
        limits: width(4),
    };
    let ended = run_turn(setup, &mut journal, &mut ScriptedUser::default(), &cancel).unwrap();
    assert_eq!(ended.outcome, Outcome::Cancelled);
    let session = &journal.inner.session;
    let mut log = tool_log(session.records());
    log.sort();
    assert_eq!(
        log,
        ["C1", "C2", "S1", "S2"],
        "nothing started after the stop"
    );
    let turn = session.steps().iter().find_map(|s| s.turn()).unwrap();
    let states: Vec<&CallState> = turn.calls.iter().map(|c| &c.state).collect();
    assert!(
        states[..2]
            .iter()
            .all(|s| matches!(s, CallState::Done { .. }))
    );
    assert!(states[2..].iter().all(|s| **s == CallState::NotRun));
    repo.remove();
}
