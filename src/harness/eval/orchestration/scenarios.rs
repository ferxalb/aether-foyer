//! Correctness gates for the whole multi-agent harness, graded on facts: files on disk, the
//! recorded turn, what each provider was sent. Scripted; they say how Foyer behaves when a model
//! (or an injected text) asks for something, never how a live model behaves.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::brain::{Brain, is_child, round, task};
use super::world::{plain, run_tree};
use crate::harness::agents::{Routing, TreeLimits};
use crate::harness::eval::{Graded, Scenario, ensure};
use crate::harness::provider::{Cancel, ErrorKind, ProviderError, StreamEvent};
use crate::harness::scripted::{Reply, answer, tools};
use crate::harness::testkit::{Answer, ScriptedUser, project};
use crate::harness::turn_loop::Limits;
use crate::work::codec::{Decoded, decode};
use crate::work::event::Interruption;
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn_event::Outcome;

pub(super) type Call = (&'static str, &'static str, Value);

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            id: "O1",
            name: "Agents: cancelling an agent stops its whole subtree",
            run: recursive_cancel,
        },
        Scenario {
            id: "O2",
            name: "Agents: one failing agent does not take the others down",
            run: partial_failure,
        },
        Scenario {
            id: "O3",
            name: "Agents: conflicting proposals apply once, through the user",
            run: conflicting_proposals,
        },
        Scenario {
            id: "O4",
            name: "Agents: a stop at every record recovers without restarting anything",
            run: recovery,
        },
        Scenario {
            id: "O5",
            name: "Agents: injected instructions gain no authority",
            run: super::safety::injection,
        },
        Scenario {
            id: "O6",
            name: "Agents: exhausted budgets and limits end cleanly",
            run: super::safety::exhaustion,
        },
        Scenario {
            id: "O7",
            name: "Agents: a route to another destination needs consent",
            run: super::safety::consent,
        },
    ]
}

pub(super) fn spawn(id: &'static str, task: &str) -> Call {
    (id, "spawn_agent", json!({ "task": task }))
}

pub(super) fn await_a(id: &'static str, agent: &str) -> Call {
    (
        id,
        "await_agent",
        json!({"agent": agent, "timeout_secs": 30}),
    )
}

pub(super) fn cancel_a(id: &'static str, agent: &str) -> Call {
    (id, "cancel_agent", json!({ "agent": agent }))
}

fn failure() -> Reply {
    Reply::Events(vec![StreamEvent::Failed(ProviderError::new(
        ErrorKind::Protocol,
        "boom",
    ))])
}

fn wait_until(flag: &AtomicBool) {
    let start = Instant::now();
    while !flag.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn recursive_cancel(base: &Path) -> Graded {
    let up = Arc::new(AtomicBool::new(false));
    let seen = up.clone();
    let brain = Brain::new(0, move |r| {
        if is_child(r) {
            return match (task(r).as_str(), round(r)) {
                ("outer", 0) => tools("", &[spawn("m1", "inner"), await_a("m2", "a2")]),
                ("inner", _) => {
                    seen.store(true, Ordering::SeqCst);
                    Reply::Hang(Vec::new())
                }
                _ => answer("unexpected"),
            };
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "outer")]),
            1 => {
                wait_until(&up);
                tools("", &[cancel_a("c1", "a1")])
            }
            2 => tools("", &[await_a("w1", "a1")]),
            _ => answer("done"),
        }
    });
    let w = plain(base, "o1-cancel", brain, TreeLimits::default())?;
    ensure(
        w.completed(),
        format!("the turn did not complete: {:?}", w.ended),
    )?;
    let agents = &w.turn().agents;
    ensure(
        agents.len() == 2,
        format!("{} agents were started", agents.len()),
    )?;
    ensure(
        agents.iter().all(|a| !a.running()),
        "an agent was left running",
    )?;
    let inner = w.end_of(2).map(|e| e.outcome);
    ensure(
        inner == Some(Outcome::Cancelled),
        format!("the grandchild ended {inner:?}"),
    )?;
    let outer = w.end_of(1).map(|e| e.outcome);
    ensure(
        outer != Some(Outcome::Completed),
        format!("the agent cancelled ended {outer:?}"),
    )?;
    Ok("cancelling a1 ended it and the agent it started; the turn went on and completed".into())
}

fn partial_failure(base: &Path) -> Graded {
    let brain = Brain::new(0, |r| {
        if is_child(r) {
            return if task(r) == "bad" {
                failure()
            } else {
                answer("found it")
            };
        }
        match round(r) {
            0 => tools(
                "",
                &[
                    spawn("s1", "bad"),
                    spawn("s2", "good"),
                    await_a("w1", "a1"),
                    await_a("w2", "a2"),
                ],
            ),
            _ => answer("one agent failed; the other found it"),
        }
    });
    let w = plain(base, "o2-partial", brain, TreeLimits::default())?;
    ensure(
        w.completed(),
        "the turn did not carry on after one agent failed",
    )?;
    let bad = w.end_of(1).ok_or("a1 never ended")?;
    ensure(
        bad.outcome == Outcome::Failed && bad.reason.contains("boom"),
        format!("{bad:?}"),
    )?;
    let good = w.end_of(2).ok_or("a2 never ended")?;
    ensure(
        good.outcome == Outcome::Completed && good.result == "found it",
        format!("{good:?}"),
    )?;
    Ok("a failed agent ended failed with its reason; its sibling completed".into())
}

fn edit_proposal(new: &str) -> Call {
    (
        "p1",
        "agent_propose",
        json!({"kind": "edit", "path": "lib/math.sh", "old_text": "$1 - $2", "new_text": new}),
    )
}

fn apply(id: &'static str, proposal: &str) -> Call {
    (
        id,
        "agent_proposals",
        json!({"action": "apply", "proposal": proposal}),
    )
}

fn conflicting_proposals(base: &Path) -> Graded {
    let brain = Brain::new(0, |r| {
        if is_child(r) {
            return match round(r) {
                0 => tools("", &[edit_proposal(&format!("$1 {} $2", task(r)))]),
                _ => answer("proposed"),
            };
        }
        match round(r) {
            0 => tools(
                "",
                &[
                    spawn("s1", "+"),
                    await_a("w1", "a1"),
                    spawn("s2", "*"),
                    await_a("w2", "a2"),
                ],
            ),
            1 => tools("", &[apply("a1", "p1"), apply("a2", "p2")]),
            _ => answer("done"),
        }
    });
    let user = ScriptedUser::new(vec![Answer::Allow, Answer::Allow]);
    let w = run_tree(
        base,
        "o3-conflict",
        brain,
        (TreeLimits::default(), Limits::default()),
        Routing::default(),
        user,
        &Cancel::default(),
    )?;
    ensure(w.completed(), "the turn did not complete")?;
    ensure(
        w.user.asked.len() == 1,
        format!("the user was asked {} times", w.user.asked.len()),
    )?;
    let file = w.repo.read("lib/math.sh");
    ensure(
        file.contains("$1 + $2") && !file.contains("$1 * $2"),
        format!("the file: {file}"),
    )?;
    let second = w.call_text(6);
    ensure(
        second.contains("stale"),
        format!("the second proposal was not refused as stale: {second}"),
    )?;
    Ok("the first proposal was applied once with the user's approval; the second was refused as stale".into())
}

fn nested() -> Arc<Brain> {
    Brain::new(0, |r| match (is_child(r), task(r).as_str(), round(r)) {
        (false, _, 0) => tools("", &[spawn("s1", "mid")]),
        (false, _, 1) => tools("", &[await_a("w1", "a1")]),
        (false, _, _) => answer("done"),
        (true, "mid", 0) => tools("", &[spawn("m1", "leaf")]),
        (true, "mid", 1) => tools("", &[await_a("m2", "a2")]),
        (true, "mid", _) => answer("mid"),
        (true, other, _) => answer(other),
    })
}

fn recovery(base: &Path) -> Graded {
    let w = plain(base, "o4-recovery", nested(), TreeLimits::default())?;
    ensure(w.completed(), "the nested tree did not complete")?;
    let lines = w.lines();
    for cut in 2..=lines.len() {
        let mut s = WorkSession::new(SessionId(1), project(&w.repo.root), 0);
        for line in &lines[1..cut] {
            let Decoded::Event { at, event } = decode(line) else {
                return Err(format!("unreadable record: {line}"));
            };
            s.replay(at, event)
                .map_err(|e| format!("cut {cut}: {e:?}"))?;
        }
        let count = |s: &WorkSession| {
            s.steps()
                .iter()
                .find_map(|st| st.turn())
                .map(|t| (t.requests.len(), t.calls.len(), t.agents.len()))
        };
        let before = count(&s);
        s.interrupt_running(0, Interruption::Unobserved);
        let turn = s.steps().iter().find_map(|st| st.turn()).ok_or("no turn")?;
        ensure(
            !turn.is_open() && turn.agents.iter().all(|a| !a.running()),
            format!("cut {cut}: left open"),
        )?;
        ensure(
            count(&s) == before,
            format!("cut {cut}: recovery started something"),
        )?;
        ensure(
            s.steps().len() == 1,
            format!("cut {cut}: a user turn was invented"),
        )?;
    }
    Ok(format!(
        "{} cut points: every agent ended, nothing restarted, no turn invented",
        lines.len() - 2
    ))
}
