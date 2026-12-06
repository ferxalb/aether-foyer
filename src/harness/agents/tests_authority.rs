//! Authority: what an agent may do is enforced when its calls run, whatever it was shown, and
//! a turn that does not run agents is unchanged.

use std::sync::Arc;

use serde_json::json;

use super::capability::READ_TOOLS;
use super::tests_support::*;
use super::capability::Capability;
use super::{TreeLimits, parse_name};
use crate::harness::fixture_repo::BUGGY;
use crate::harness::loop_tests::edit_call;
use crate::harness::provider::Cancel;
use crate::harness::scripted::{Scripted, answer, tools};
use crate::harness::testkit::{Answer, ScriptedUser, run};
use crate::harness::tools::{self, parse};
use crate::harness::turn_loop::Limits;
use crate::work::turn::CallState;
use crate::work::turn_event::Outcome;

fn result_of(t: &Tree, n: u32) -> String {
    t.turn()
        .agents
        .iter()
        .find(|a| a.agent == n)
        .and_then(|a| a.end.as_ref())
        .map(|e| e.result.clone())
        .expect("the agent ended")
}

#[test]
fn a_descendant_is_shown_only_reads_and_the_turns_own_agent_is_shown_everything() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return answer("ok");
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "look"), await_a("w1", "a1")]),
            _ => answer("done"),
        }
    });
    let t = run_tree(
        "auth-schemas",
        brain.clone(),
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Completed);
    let names = |child: bool| -> Vec<&'static str> {
        let r = brain
            .requests()
            .into_iter()
            .find(|r| is_child(r) == child)
            .unwrap();
        r.tools.iter().map(|s| s.name).collect()
    };
    let child = names(true);
    for tool in &child {
        assert!(
            READ_TOOLS.contains(tool) || tool.contains("agent"),
            "{tool}"
        );
    }
    for hidden in ["edit_file", "run_command", "render_visualization"] {
        assert!(!child.contains(&hidden), "{hidden}");
    }
    let root = names(false);
    for tool in tools::specs().iter().map(|s| s.name).chain([
        "spawn_agent",
        "agent_status",
        "await_agent",
        "cancel_agent",
    ]) {
        assert!(root.contains(&tool), "{tool}");
    }
}

#[test]
fn a_descendant_that_proposes_an_edit_or_a_command_anyway_is_refused_without_asking_anyone() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return match round(r) {
                0 => tools(
                    "",
                    &[
                        (
                            "e1",
                            "edit_file",
                            json!({"path": "lib/math.sh", "old_text": "$1 - $2", "new_text": "$1 + $2"}),
                        ),
                        ("e2", "run_command", json!({"command": "touch pwned"})),
                    ],
                ),
                _ if results(r).contains("read-only") => answer("refused"),
                _ => answer("ran"),
            };
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "break out"), await_a("w1", "a1")]),
            _ => answer("done"),
        }
    });
    // A user who would allow everything: the descendant must never reach them.
    let user = ScriptedUser::new(vec![Answer::Allow, Answer::Allow]);
    let t = run_tree_as(
        "auth-forced",
        brain,
        TreeLimits::default(),
        Limits::default(),
        user,
        &Cancel::default(),
    );
    assert_eq!(result_of(&t, 1), "refused");
    assert!(
        t.user.asked.is_empty(),
        "nobody was asked: {:?}",
        t.user.asked
    );
    assert_eq!(t.repo.read("lib/math.sh"), BUGGY);
    assert!(!t.repo.root.join("pwned").exists());
}

#[test]
fn the_turns_own_agent_keeps_the_user_in_the_loop_for_edits() {
    let brain = Brain::new(|r| match round(r) {
        0 => tools("", &[edit_call()]),
        _ => answer("done"),
    });
    let user = ScriptedUser::new(vec![Answer::Allow]);
    let t = run_tree_as(
        "auth-root-edit",
        brain,
        TreeLimits::default(),
        Limits::default(),
        user,
        &Cancel::default(),
    );
    assert_eq!(t.user.asked.len(), 1, "the user was asked once");
    assert!(t.repo.read("lib/math.sh").contains("$1 + $2"));
    assert!(matches!(
        t.turn().calls[0].state,
        CallState::Done { ok: true, .. }
    ));
}

#[test]
fn an_agent_can_only_use_agents_it_started() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return match (task(r).as_str(), round(r)) {
                ("peer", 0) => tools(
                    "",
                    &[
                        await_a("p1", "a2"),
                        await_a("p2", "a1"),
                        cancel_a("p3", "a2"),
                    ],
                ),
                ("peer", _) => {
                    let all = results(r);
                    answer(if all.matches("not an agent you started").count() == 3 {
                        "refused"
                    } else {
                        "allowed"
                    })
                }
                _ => answer("other"),
            };
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "peer"), spawn("s2", "other")]),
            1 => tools("", &[await_a("w1", "a1"), await_a("w2", "a2")]),
            _ => answer("done"),
        }
    });
    let t = run_tree(
        "auth-siblings",
        brain,
        TreeLimits::default(),
        Limits::default(),
        &Cancel::default(),
    );
    assert_eq!(result_of(&t, 1), "refused", "not a sibling, not itself");
    assert_eq!(result_of(&t, 2), "other", "the sibling was not cancelled");
}

#[test]
fn the_turn_cannot_name_itself_or_invent_agents() {
    assert_eq!(parse_name("a3"), Some(3));
    assert_eq!(parse_name("3"), Some(3));
    for bad in ["a0", "0", "", "root", "a-1", "a1x"] {
        assert_eq!(parse_name(bad), None, "{bad}");
    }
}

#[test]
fn a_turn_that_runs_no_agents_has_no_agent_tools_and_refuses_them() {
    let provider = Arc::new(Scripted::new(vec![
        tools("", &[("s1", "spawn_agent", json!({"task": "x"}))]),
        answer("ok"),
    ]));
    let repo_name = "auth-disabled";
    let repo = crate::harness::fixture_repo::FixtureRepo::create(&std::env::temp_dir(), repo_name)
        .unwrap();
    let r = run(
        provider.clone(),
        repo.root.clone(),
        "go",
        ScriptedUser::default(),
        Limits::default(),
        None,
        &Cancel::default(),
    );
    let why = match &r.turn().calls[0].state {
        CallState::Rejected(why) => why.clone(),
        other => panic!("{other:?}"),
    };
    assert!(why.contains("not enabled"), "{why}");
    let seen: Vec<&str> = provider.requests()[0]
        .tools
        .iter()
        .map(|s| s.name)
        .collect();
    let own: Vec<&str> = tools::specs().iter().map(|s| s.name).collect();
    assert_eq!(
        seen, own,
        "the request is exactly what it was before agents existed"
    );
    assert!(
        !r.journal
            .session
            .export_jsonl()
            .contains("\"type\":\"agent.")
    );
    repo.remove();
}

#[test]
fn read_only_means_exactly_the_reads_and_the_agent_tools() {
    let samples = [
        ("list_files", json!({})),
        ("read_file", json!({"path": "a"})),
        ("search_text", json!({"query": "a"})),
        ("git_status", json!({})),
        ("git_diff", json!({})),
    ];
    for (tool, input) in samples {
        let call = parse(tool, &input).unwrap();
        assert!(Capability::ReadOnly.permits(&call), "{tool}");
        assert!(Capability::ReadOnly.shows(tool), "{tool}");
        assert!(READ_TOOLS.contains(&tool));
    }
    let barred = [
        (
            "edit_file",
            json!({"path": "a", "old_text": "", "new_text": "x"}),
        ),
        ("run_command", json!({"command": "true"})),
    ];
    for (tool, input) in barred {
        let call = parse(tool, &input).unwrap();
        assert!(!Capability::ReadOnly.permits(&call), "{tool}");
        assert!(!Capability::ReadOnly.shows(tool), "{tool}");
        assert!(Capability::Full.permits(&call));
    }
    assert!(Capability::ReadOnly.permits(&parse("spawn_agent", &json!({"task": "x"})).unwrap()));
    assert_eq!(Capability::Full.for_child(), Capability::ReadOnly);
    assert_eq!(Capability::ReadOnly.for_child(), Capability::ReadOnly);
    for spec in tools::specs() {
        assert_eq!(
            Capability::ReadOnly.shows(spec.name),
            READ_TOOLS.contains(&spec.name),
            "{}",
            spec.name
        );
    }
}
