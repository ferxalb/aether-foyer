//! Preserved thinking through context eviction, end to end: the real loop, context projection,
//! journal and session restore, against a stand-in for the provider's conversation check
//! (`prefix_check`). Sessions grow past a context budget calibrated from their first turn, so
//! earlier turns are left out across turns and in the middle of a turn. Every request must pass
//! the check, and the start of the conversation may change only where the window moves.

use std::path::Path;
use std::sync::Arc;

use serde_json::json;

use super::context;
use super::fixture_repo::FixtureRepo;
use super::journal::MemoryJournal;
use super::prefix_check::PrefixChecked;
use super::provider::{Cancel, ModelRequest};
use super::scripted::{Reply, answer, tools};
use super::testkit::{ScriptedUser, project, run};
use super::turn_loop::Limits;
use crate::work::codec::{Decoded, decode};
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn::Turn;
use crate::work::turn_event::Outcome;

/// Replies for one turn: `reads` reads of about 6 KiB each, then an answer.
fn script(turn: usize, reads: usize) -> Vec<Reply> {
    let mut replies: Vec<Reply> = (0..reads)
        .map(|i| {
            let id = format!("t{turn}r{i}");
            let input = json!({"path": "big.txt", "start": 1 + i * 7, "lines": 150});
            tools("Reading.", &[(id.as_str(), "read_file", input)])
        })
        .collect();
    replies.push(answer(&format!("Done with turn {turn}.")));
    replies
}

struct Session {
    repo: FixtureRepo,
    provider: Arc<PrefixChecked>,
    journal: Option<MemoryJournal>,
    limits: Limits,
}

impl Session {
    /// A session whose turns read `plan[i]` times each; turn 0 runs, then the budget is set
    /// so that about four such turns of two reads fit.
    fn start(name: &str, plan: &[usize]) -> Self {
        let repo = FixtureRepo::create(&std::env::temp_dir(), name).unwrap();
        let line = "a line of project text that the agent reads again and again";
        let big: String = (1..=400).map(|i| format!("{i:03} {line}\n")).collect();
        std::fs::write(repo.root.join("big.txt"), big).unwrap();
        let replies = plan.iter().enumerate().flat_map(|(t, r)| script(t, *r));
        let mut s = Self {
            repo,
            provider: Arc::new(PrefixChecked::new(replies.collect())),
            journal: None,
            limits: Limits::default(),
        };
        assert_eq!(s.turn(0), Outcome::Completed);
        let first = s.last_turn().requests.clone();
        let per_read = (first[plan[0]].estimate - first[0].estimate) / plan[0] as u64;
        s.limits.context_budget = first[0].estimate + 9 * per_read;
        s
    }

    fn turn(&mut self, i: usize) -> Outcome {
        let r = run(
            self.provider.clone(),
            self.repo.root.clone(),
            &format!("Turn {i}: keep going."),
            ScriptedUser::default(),
            self.limits.clone(),
            self.journal.take(),
            &Cancel::default(),
        );
        self.journal = Some(r.journal);
        let ended = r.ended.expect("the journal accepted every record");
        assert!(
            ended.outcome == Outcome::Completed,
            "turn {i}: {ended:?}; checks: {:?}",
            self.provider.verdicts().last()
        );
        ended.outcome
    }

    fn session(&self) -> &WorkSession {
        &self.journal.as_ref().unwrap().session
    }

    fn last_turn(&self) -> &Turn {
        self.session().steps().iter().rev().find_map(|s| s.turn()).unwrap()
    }

    fn turns(&self) -> Vec<Turn> {
        let steps = self.session().steps().iter();
        steps.filter_map(|s| s.turn().cloned()).collect()
    }
}

/// How many earlier turns a request left out (from its leading note).
fn omitted(request: &ModelRequest) -> usize {
    let first = request.messages[0]["content"][0]["text"].as_str().unwrap_or("");
    first
        .strip_prefix("[Foyer: ")
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Requests whose messages do not start with the previous request's (a cold cache).
fn cold(requests: &[ModelRequest]) -> usize {
    let starts = |w: &[ModelRequest]| w[1].messages.starts_with(&w[0].messages);
    requests.windows(2).filter(|w| !starts(w)).count()
}

fn moves(windows: &[usize]) -> usize {
    windows.windows(2).filter(|w| w[0] != w[1]).count()
}

/// The session as the store restores it: its log decoded and replayed.
fn restored(live: &WorkSession, root: &Path) -> WorkSession {
    let mut s = WorkSession::new(SessionId(1), project(root), 0);
    for line in live.export_jsonl().lines() {
        if let Decoded::Event { at, event } = decode(line) {
            s.replay(at, event).expect("the log replays");
        }
    }
    assert_eq!(s.export_jsonl(), live.export_jsonl());
    s
}

#[test]
fn turns_left_out_across_turns_never_invalidate_replayed_thinking() {
    let plan = [2; 14];
    let mut s = Session::start("prefix-turns", &plan);
    for i in 1..plan.len() {
        s.turn(i);
    }
    let verdicts = s.provider.verdicts();
    assert!(verdicts.iter().all(Result::is_ok), "{verdicts:?}");
    let requests = s.provider.requests();
    let windows: Vec<usize> = requests.iter().map(omitted).collect();
    assert!(windows.is_sorted(), "{windows:?}");
    assert!(*windows.last().unwrap() >= 4, "turns were left out: {windows:?}");
    let moved = moves(&windows);
    assert!(moved >= 2, "{windows:?}");
    assert!(2 * moved < plan.len(), "a block at a time, not every turn: {windows:?}");
    assert_eq!(cold(&requests), moved, "the prefix changes only where the window moves");
    let replayed = verdicts.last().unwrap().clone().unwrap();
    assert!(replayed >= 3, "thinking inside the window is still replayed: {replayed}");
    s.repo.remove();
}

#[test]
fn a_turn_that_outgrows_the_budget_strips_its_own_invalidated_thinking() {
    let plan = [2, 2, 2, 7];
    let mut s = Session::start("prefix-midturn", &plan);
    for i in 1..plan.len() {
        s.turn(i);
    }
    let verdicts = s.provider.verdicts();
    assert!(verdicts.iter().all(Result::is_ok), "{verdicts:?}");
    let requests = s.provider.requests();
    let last: Vec<usize> = requests[requests.len() - 8..].iter().map(omitted).collect();
    assert_eq!(last[0], 0, "the long turn starts with every earlier turn: {last:?}");
    assert!(moves(&last) >= 1, "the window moved inside the turn: {last:?}");
    assert!(last.is_sorted(), "{last:?}");
    assert_eq!(cold(&requests), moves(&requests.iter().map(omitted).collect::<Vec<_>>()));
    s.repo.remove();
}

#[test]
fn a_restored_session_projects_and_continues_exactly_like_the_live_one() {
    let plan = [2; 10];
    let mut s = Session::start("prefix-restore", &plan);
    for i in 1..plan.len() - 1 {
        s.turn(i);
    }
    let before = s.provider.requests();
    assert!(omitted(before.last().unwrap()) > 0, "the session left turns out");
    let live = s.turns();
    let again = restored(s.session(), &s.repo.root);
    let steps = again.steps().iter();
    let restored_turns: Vec<Turn> = steps.filter_map(|st| st.turn().cloned()).collect();
    let next = Turn::new("next".into(), "scripted".into(), "fixture-model".into());
    let budget = s.limits.context_budget;
    let projection = |turns: &[Turn]| {
        let earlier: Vec<&Turn> = turns.iter().collect();
        context::messages(&earlier, &next, 0, budget).unwrap()
    };
    assert_eq!(projection(&live), projection(&restored_turns));

    s.journal = Some(MemoryJournal::new(again));
    s.turn(plan.len() - 1);
    let verdicts = s.provider.verdicts();
    assert!(verdicts.iter().all(Result::is_ok), "{verdicts:?}");
    let after = s.provider.requests();
    let first = &after[before.len()];
    assert!(
        first.messages.starts_with(&before.last().unwrap().messages)
            || omitted(first) != omitted(before.last().unwrap()),
        "after the restore the conversation continues from the same prefix"
    );
    assert!(verdicts[before.len()].clone().unwrap() > 0, "restored thinking is replayed");
    s.repo.remove();
}
