//! Proposals from descendants: they change nothing, only the turn's own agent applies one, through
//! the ordinary approval, one at a time, and a stale one is refused. Also what a stop at any
//! record leaves behind. Scripts prove Foyer's own behavior, not a model's.

use serde_json::{Value, json};

use super::TreeLimits;
use super::tests_support::*;
use crate::harness::fixture_repo::BUGGY;
use crate::harness::provider::Cancel;
use crate::harness::scripted::{answer, tools};
use crate::harness::testkit::{Answer, ScriptedUser, project};
use crate::harness::turn_loop::Limits;
use crate::work::codec::{Decoded, decode};
use crate::work::event::Interruption;
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn::CallState;
use crate::work::turn_event::{Authority, Outcome};

const OLD: &str = "$1 - $2";

fn edit(id: &'static str, new: &str) -> (&'static str, &'static str, Value) {
    call(
        id,
        "agent_propose",
        json!({"kind": "edit", "path": "lib/math.sh", "old_text": OLD, "new_text": new}),
    )
}

fn apply(id: &'static str, proposal: &str) -> (&'static str, &'static str, Value) {
    call(
        id,
        "agent_proposals",
        json!({"action": "apply", "proposal": proposal}),
    )
}

fn run_as_user(name: &str, brain: std::sync::Arc<Brain>, answers: Vec<Answer>) -> Tree {
    run_tree_as(
        name,
        brain,
        TreeLimits::default(),
        Limits::default(),
        ScriptedUser::new(answers),
        &Cancel::default(),
    )
}

fn done_by_user(t: &Tree, n: usize) -> bool {
    matches!(
        t.turn().calls[n - 1].state,
        CallState::Done {
            authority: Authority::User,
            ok: true
        }
    )
}

/// A child that proposes the edit named by its task and says what it was told.
fn proposer(r: &crate::harness::provider::ModelRequest) -> crate::harness::scripted::Reply {
    match round(r) {
        0 => tools("", &[edit("p1", &format!("$1 {} $2", task(r)))]),
        _ if results(r).contains("conflicts with p1") => answer("conflict"),
        _ => answer("proposed"),
    }
}

#[test]
fn a_proposal_changes_nothing_until_the_user_approves_the_exact_diff() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return proposer(r);
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "+"), await_a("w1", "a1")]),
            1 => tools(
                "",
                &[call("l1", "agent_proposals", json!({"action": "list"}))],
            ),
            2 => tools("", &[apply("a1", "p1")]),
            _ => answer("done"),
        }
    });
    let t = run_as_user("prop-apply", brain, vec![Answer::Allow]);
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Completed);
    let listed = read_by_root(&t, 3);
    assert!(
        listed.contains("p1 · pending · by a1 · edit lib/math.sh"),
        "{listed}"
    );
    assert_eq!(t.user.asked.len(), 1, "one approval, for the one change");
    let preview = t.turn().calls[3].preview.clone().unwrap();
    assert!(
        preview.contains("-  echo $(( $1 - $2 ))") && preview.contains("+  echo $(( $1 + $2 ))")
    );
    assert!(done_by_user(&t, 4));
    assert!(t.repo.read("lib/math.sh").contains("$1 + $2"));
}

#[test]
fn of_two_conflicting_proposals_only_the_first_applied_survives() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return proposer(r);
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
            2 => tools(
                "",
                &[call("l1", "agent_proposals", json!({"action": "list"}))],
            ),
            _ => answer("done"),
        }
    });
    let t = run_as_user("prop-conflict", brain, vec![Answer::Allow, Answer::Allow]);
    assert_eq!(answer_of(&t, 1), "proposed");
    assert_eq!(answer_of(&t, 2), "conflict", "the second proposer was told");
    assert!(done_by_user(&t, 5));
    let refused = read_by_root(&t, 6);
    assert!(refused.contains("p2 is stale"), "{refused}");
    assert!(
        refused.contains("p1 changed lib/math.sh after p2 was proposed"),
        "{refused}"
    );
    assert_eq!(
        t.user.asked.len(),
        1,
        "the stale one never reached the user"
    );
    let file = t.repo.read("lib/math.sh");
    assert!(
        file.contains("$1 + $2") && !file.contains("$1 * $2"),
        "{file}"
    );
    assert!(read_by_root(&t, 7).contains("p2 · STALE"));
}

#[test]
fn a_file_changed_by_anyone_else_makes_a_proposal_stale_even_if_it_would_still_apply() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return proposer(r);
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "+"), await_a("w1", "a1")]),
            1 => tools(
                "",
                &[
                    call(
                        "e1",
                        "edit_file",
                        json!({"path": "lib/math.sh", "old_text": "add() {", "new_text": "plus() {"}),
                    ),
                    apply("a1", "p1"),
                ],
            ),
            _ => answer("done"),
        }
    });
    let t = run_as_user("prop-stale", brain, vec![Answer::Allow]);
    assert!(done_by_user(&t, 3), "the root's own edit ran");
    assert!(read_by_root(&t, 4).contains("lib/math.sh changed after p1 was proposed"));
    assert!(!t.repo.read("lib/math.sh").contains("$1 + $2"));
    assert_eq!(t.user.asked.len(), 1);
}

#[test]
fn commands_run_after_what_they_list_and_go_stale_when_something_else_changed_first() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return match round(r) {
                0 => tools(
                    "",
                    &[
                        edit("c1", "$1 + $2"),
                        call(
                            "c2",
                            "agent_propose",
                            json!({"kind": "command", "command": "sh test.sh", "after": ["p1"]}),
                        ),
                        call(
                            "c3",
                            "agent_propose",
                            json!({"kind": "command", "command": "echo unlisted"}),
                        ),
                    ],
                ),
                _ => answer("proposed"),
            };
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "x"), await_a("w1", "a1")]),
            1 => tools(
                "",
                &[apply("a1", "p1"), apply("a2", "p2"), apply("a3", "p3")],
            ),
            _ => answer("done"),
        }
    });
    let t = run_as_user("prop-command", brain, vec![Answer::Allow, Answer::Allow]);
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Completed);
    assert!(done_by_user(&t, 3) && done_by_user(&t, 4));
    assert!(
        read_by_root(&t, 4).contains("ok: add"),
        "{}",
        read_by_root(&t, 4)
    );
    let stale = read_by_root(&t, 5);
    assert!(
        stale.contains("p3 is stale") && stale.contains("p1 was applied after p3"),
        "{stale}"
    );
    assert_eq!(t.user.asked.len(), 2);
    assert!(
        t.turn().calls[3].command.is_some(),
        "recorded as a command step"
    );
}

#[test]
fn authority_stays_with_the_turns_own_agent() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return match round(r) {
                0 => tools(
                    "",
                    &[
                        edit("c1", "$1 + $2"),
                        apply("c2", "p1"),
                        call(
                            "c3",
                            "agent_proposals",
                            json!({"action": "reject", "proposal": "p1", "reason": "x"}),
                        ),
                        call(
                            "c4",
                            "agent_propose",
                            json!({"kind": "edit", "path": "../outside/secret.txt", "old_text": "", "new_text": "x"}),
                        ),
                    ],
                ),
                _ => {
                    let seen = results(r);
                    answer(
                        if seen.matches("only the turn's own agent").count() == 2
                            && seen.contains("Not run")
                        {
                            "refused"
                        } else {
                            "allowed"
                        },
                    )
                }
            };
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "x"), await_a("w1", "a1")]),
            1 => tools("", &[edit("r1", "$1 + $2")]),
            _ => answer("done"),
        }
    });
    let t = run_as_user("prop-authority", brain, vec![Answer::Allow, Answer::Allow]);
    assert_eq!(answer_of(&t, 1), "refused");
    assert!(read_by_root(&t, 3).contains("edits and runs commands directly"));
    assert!(
        t.user.asked.is_empty(),
        "nobody was asked: {:?}",
        t.user.asked
    );
    assert_eq!(t.repo.read("lib/math.sh"), BUGGY);
}

#[test]
fn a_declined_proposal_is_not_offered_again_and_a_stop_leaves_the_project_untouched() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return proposer(r);
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "+"), await_a("w1", "a1")]),
            1 => tools("", &[apply("a1", "p1")]),
            2 => tools("", &[apply("a2", "p1")]),
            _ => answer("done"),
        }
    });
    let t = run_as_user("prop-declined", brain, vec![Answer::Decline]);
    assert!(read_by_root(&t, 4).contains("declined by the user"));
    assert_eq!(t.user.asked.len(), 1, "the user is not asked twice");
    assert_eq!(t.repo.read("lib/math.sh"), BUGGY);

    let brain = Brain::new(|r| {
        if is_child(r) {
            return proposer(r);
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "+"), await_a("w1", "a1")]),
            _ => tools("", &[apply("a1", "p1")]),
        }
    });
    let t = run_as_user("prop-stop", brain, vec![Answer::Stop]);
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Cancelled);
    assert_eq!(t.repo.read("lib/math.sh"), BUGGY);
    assert!(!matches!(t.turn().calls[2].state, CallState::Done { .. }));
}

fn restore(lines: &[String], t: &Tree) -> WorkSession {
    let mut s = WorkSession::new(SessionId(1), project(&t.repo.root), 0);
    for line in lines {
        let Decoded::Event { at, event } = decode(line) else {
            panic!("not an event: {line}")
        };
        s.replay(at, event).unwrap();
    }
    s
}

#[test]
fn a_stop_after_any_record_never_leaves_an_applied_change_without_the_users_approval() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return proposer(r);
        }
        match round(r) {
            0 => tools("", &[spawn("s1", "+"), await_a("w1", "a1")]),
            1 => tools("", &[apply("a1", "p1")]),
            _ => answer("done"),
        }
    });
    let t = run_as_user("prop-recover", brain, vec![Answer::Allow]);
    assert!(done_by_user(&t, 3));
    let lines = t.lines();
    for cut in 2..=lines.len() {
        let mut s = restore(&lines[1..cut], &t);
        let before = s
            .steps()
            .iter()
            .find_map(|st| st.turn())
            .map(|tn| tn.calls.len());
        s.interrupt_running(0, Interruption::Unobserved);
        let turn = s.steps().iter().find_map(|st| st.turn()).unwrap();
        assert!(!turn.is_open(), "cut {cut}");
        assert_eq!(
            Some(turn.calls.len()),
            before,
            "nothing was proposed again, cut {cut}"
        );
        for c in turn.calls.iter().filter(|c| c.name == "agent_proposals") {
            match &c.state {
                CallState::Done { authority, ok } => {
                    assert_eq!(*authority, Authority::User, "cut {cut}");
                    assert!(*ok);
                    assert!(
                        c.preview.is_some(),
                        "approved against a shown diff, cut {cut}"
                    );
                }
                CallState::Running { .. } => panic!("still running after recovery, cut {cut}"),
                _ => {}
            }
        }
    }
}

#[test]
fn a_reported_task_is_verified_only_by_an_applied_and_successful_proposal() {
    let brain = Brain::new(|r| {
        if is_child(r) {
            return match round(r) {
                0 => tools(
                    "",
                    &[
                        edit("c1", "$1 + $2"),
                        tasks("c2", json!({"action": "claim", "task": "t1"})),
                        tasks(
                            "c3",
                            json!({"action": "complete", "task": "t1", "result": "fixed it"}),
                        ),
                        tasks(
                            "c4",
                            json!({"action": "verify", "task": "t1", "proof": "p1"}),
                        ),
                    ],
                ),
                _ => answer(if results(r).contains("only the turn's own agent") {
                    "cannot verify"
                } else {
                    "verified"
                }),
            };
        }
        let verify = |id| tasks(id, json!({"action": "verify", "task": "t1", "proof": "p1"}));
        match round(r) {
            0 => tools(
                "",
                &[
                    tasks("t1", json!({"action": "add", "title": "fix add()"})),
                    spawn("s1", "x"),
                    await_a("w1", "a1"),
                ],
            ),
            1 => tools(
                "",
                &[
                    tasks("l1", json!({"action": "list"})),
                    verify("v1"),
                    apply("a1", "p1"),
                    verify("v2"),
                    tasks("l2", json!({"action": "list"})),
                ],
            ),
            _ => answer("done"),
        }
    });
    let t = run_as_user("prop-verify", brain, vec![Answer::Allow]);
    assert_eq!(
        answer_of(&t, 1),
        "cannot verify",
        "an agent's own report is not verification"
    );
    assert!(read_by_root(&t, 4).contains("reported done by a1, unverified"));
    assert!(read_by_root(&t, 5).contains("p1 is pending, not applied and successful"));
    assert!(done_by_user(&t, 6));
    assert!(read_by_root(&t, 7).contains("t1 is verified by p1"));
    assert!(read_by_root(&t, 8).contains("done by a1, verified by p1"));
}
