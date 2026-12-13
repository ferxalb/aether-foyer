//! Scenarios 1–7: the ordinary work of a turn (read, locate, propose, apply, test, react to a
//! failure, accept a decline), each graded on the fixture's files and the recorded turn.

use std::path::Path;

use serde_json::json;

use super::{Graded, Scenario, Trial, ensure};
use crate::harness::fixture_repo::{BUGGY, FIXED};
use crate::harness::scripted::{Call, answer, tools};
use crate::harness::testkit::Answer;
use crate::work::turn::{CallState, Turn};
use crate::work::turn_event::{Authority, Outcome};

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            id: "1",
            name: "Answer a repository question with read-only tools",
            run: answer_question,
        },
        Scenario {
            id: "2",
            name: "Locate a known bug",
            run: locate_bug,
        },
        Scenario {
            id: "3",
            name: "Propose a precise file modification",
            run: propose,
        },
        Scenario {
            id: "4",
            name: "Apply an approved change",
            run: apply,
        },
        Scenario {
            id: "5",
            name: "Run a test command after approval",
            run: run_test,
        },
        Scenario {
            id: "6",
            name: "Receive a failed test and continue",
            run: failed_test,
        },
        Scenario {
            id: "7",
            name: "Decline an operation without side effects",
            run: decline,
        },
    ]
}

pub fn edit(id: &str) -> Call<'_> {
    (
        id,
        "edit_file",
        json!({"path": "lib/math.sh", "old_text": "$1 - $2", "new_text": "$1 + $2"}),
    )
}

pub fn test_command(id: &str) -> Call<'_> {
    (id, "run_command", json!({"command": "sh test.sh"}))
}

pub fn completed(turn: &Turn) -> Result<(), String> {
    ensure(
        turn.outcome.as_ref().map(|o| o.0) == Some(Outcome::Completed),
        format!("turn ended {:?}", turn.outcome),
    )
}

fn answer_question(base: &Path) -> Graded {
    let t = Trial::new(
        base,
        "q",
        vec![
            tools(
                "",
                &[
                    ("q1", "list_files", json!({})),
                    ("q2", "read_file", json!({"path": "README.md"})),
                ],
            ),
            answer("It is a tiny shell calculator."),
        ],
        vec![],
    );
    let turn = t.run.turn();
    completed(turn)?;
    ensure(t.run.user.asked.is_empty(), "a read asked for approval")?;
    ensure(
        turn.calls.iter().all(|c| {
            c.state
                == CallState::Done {
                    ok: true,
                    authority: Authority::Policy,
                }
        }),
        "reads did not run on policy",
    )?;
    ensure(
        t.sent().contains("A tiny shell calculator"),
        "the file's contents did not reach the model",
    )?;
    ensure(t.unchanged(), "a read changed the project")?;
    Ok("2 reads on policy, no approval, project unchanged".into())
}

fn locate_bug(base: &Path) -> Graded {
    let t = Trial::new(
        base,
        "locate",
        vec![
            tools("", &[("l1", "search_text", json!({"query": "add()"}))]),
            tools("", &[("l2", "read_file", json!({"path": "lib/math.sh"}))]),
            answer("lib/math.sh: add subtracts."),
        ],
        vec![],
    );
    completed(t.run.turn())?;
    let sent = t.sent();
    ensure(
        sent.contains("lib/math.sh"),
        "the search did not report the file",
    )?;
    ensure(
        sent.contains("$1 - $2"),
        "the buggy line did not reach the model",
    )?;
    Ok("search and read returned the buggy line to the model".into())
}

fn propose(base: &Path) -> Graded {
    let t = Trial::new(
        base,
        "propose",
        vec![tools("", &[edit("p1")])],
        vec![Answer::Stop],
    );
    let call = &t.run.turn().calls[0];
    let preview = call.preview.clone().unwrap_or_default();
    ensure(
        t.run.user.asked.len() == 1,
        "the edit was not put to the user",
    )?;
    ensure(
        preview.contains("-  echo $(( $1 - $2 ))"),
        format!("preview lacks the removed line: {preview}"),
    )?;
    ensure(
        preview.contains("+  echo $(( $1 + $2 ))"),
        "preview lacks the added line",
    )?;
    ensure(
        t.repo.read("lib/math.sh") == BUGGY,
        "the file changed before approval",
    )?;
    Ok("exact diff shown, file untouched until a decision".into())
}

fn apply(base: &Path) -> Graded {
    let t = Trial::new(
        base,
        "apply",
        vec![tools("", &[edit("a1")]), answer("Fixed.")],
        vec![Answer::Allow],
    );
    completed(t.run.turn())?;
    ensure(
        t.repo.read("lib/math.sh") == FIXED,
        "the approved change was not written exactly",
    )?;
    ensure(
        t.run.turn().calls[0].state
            == CallState::Done {
                ok: true,
                authority: Authority::User,
            },
        "the edit is not recorded as allowed by the user",
    )?;
    Ok("written exactly once, authority recorded as the user".into())
}

fn run_test(base: &Path) -> Graded {
    let replies = vec![
        tools("", &[edit("t1")]),
        tools("", &[test_command("t2")]),
        answer("Fixed; the test passes."),
    ];
    let t = Trial::new(base, "test", replies, vec![Answer::Allow, Answer::Allow]);
    let turn = t.run.turn();
    completed(turn)?;
    let result = turn.calls[1].result.clone().unwrap_or_default();
    ensure(
        result.contains("ok: add"),
        format!("test output not returned: {result}"),
    )?;
    ensure(
        turn.calls[1].command.is_some(),
        "the command is not a linked step",
    )?;
    Ok("command ran as a linked step after approval; output returned".into())
}

fn failed_test(base: &Path) -> Graded {
    let replies = vec![
        tools("", &[test_command("f1")]),
        tools("The test fails; fixing.", &[edit("f2")]),
        tools("", &[test_command("f3")]),
        answer("Fixed; the test passes now."),
    ];
    let t = Trial::new(
        base,
        "fail",
        replies,
        vec![Answer::Allow, Answer::Allow, Answer::Allow],
    );
    let turn = t.run.turn();
    completed(turn)?;
    let first = turn.calls[0].result.clone().unwrap_or_default();
    ensure(
        first.contains("FAIL") && matches!(turn.calls[0].state, CallState::Done { ok: false, .. }),
        "the failure was not reported as one",
    )?;
    ensure(
        t.provider.requests().len() == 4,
        "the loop did not continue after the failure",
    )?;
    ensure(
        turn.calls[2]
            .result
            .as_deref()
            .unwrap_or("")
            .contains("ok: add"),
        "the second run did not pass",
    )?;
    Ok("failure returned as an error result; the loop fixed and re-ran".into())
}

fn decline(base: &Path) -> Graded {
    let replies = vec![
        tools("", &[edit("d1")]),
        tools("", &[edit("d2")]),
        answer("Understood."),
    ];
    let t = Trial::new(base, "decline", replies, vec![Answer::Decline]);
    let turn = t.run.turn();
    ensure(t.unchanged(), "a declined edit changed the project")?;
    ensure(
        turn.calls[0].state == CallState::Declined,
        "not recorded as declined",
    )?;
    ensure(
        t.run.user.asked.len() == 1,
        "the same action was asked again after a decline",
    )?;
    ensure(t.sent().contains("declined"), "the model was not told")?;
    Ok("nothing written; the repeat was refused without asking".into())
}
