//! The loop end to end with a scripted provider, a scripted user and a fixture project. These
//! prove Foyer's own behavior (authorization, ordering, recovery facts); they say nothing
//! about how a live model behaves.

use std::sync::Arc;

use serde_json::json;

use super::fixture_repo::{FIXED, FixtureRepo};
use super::provider::Cancel;
use super::scripted::{Reply, Scripted, answer, tools};
use super::testkit::{Answer, Run, ScriptedUser, run};
use super::turn_loop::Limits;
use crate::work::turn::CallState;
use crate::work::turn_event::{Authority, Outcome};

pub(super) fn go(
    name: &str,
    replies: Vec<Reply>,
    user: ScriptedUser,
) -> (Run, Arc<Scripted>, FixtureRepo) {
    go_with(name, replies, user, Limits::default())
}

pub(super) fn go_with(
    name: &str,
    replies: Vec<Reply>,
    user: ScriptedUser,
    limits: Limits,
) -> (Run, Arc<Scripted>, FixtureRepo) {
    let repo = FixtureRepo::create(&std::env::temp_dir(), name).unwrap();
    let provider = Arc::new(Scripted::new(replies));
    let r = run(
        provider.clone(),
        repo.root.clone(),
        "fix the add function",
        user,
        limits,
        None,
        &Cancel::default(),
    );
    (r, provider, repo)
}

pub(super) fn outcome(r: &Run) -> Outcome {
    r.ended.as_ref().unwrap().outcome
}

pub(super) fn edit_call() -> (&'static str, &'static str, serde_json::Value) {
    edit_as("t2")
}

fn edit_as(id: &'static str) -> (&'static str, &'static str, serde_json::Value) {
    (
        id,
        "edit_file",
        json!({"path": "lib/math.sh", "old_text": "$1 - $2", "new_text": "$1 + $2"}),
    )
}

#[test]
fn reads_run_on_policy_and_results_return_in_order() {
    let replies = vec![
        tools(
            "Looking.",
            &[
                ("t1", "read_file", json!({"path": "lib/math.sh"})),
                ("t2", "list_files", json!({})),
            ],
        ),
        answer("`add` subtracts instead of adding."),
    ];
    let (r, provider, _) = go("read", replies, ScriptedUser::default());
    assert_eq!(outcome(&r), Outcome::Completed);
    assert!(r.user.asked.is_empty(), "reads never ask");
    let t = r.turn();
    assert!(t.calls.iter().all(|c| c.state
        == CallState::Done {
            authority: Authority::Policy,
            ok: true
        }));
    let second = &provider.requests()[1].messages;
    let results = second.last().unwrap()["content"].as_array().unwrap();
    assert_eq!(results[0]["tool_use_id"], "t1");
    assert!(results[0]["content"].as_str().unwrap().contains("$1 - $2"));
    assert_eq!(results[1]["tool_use_id"], "t2");
    let first = &provider.requests()[0].messages[0]["content"];
    assert!(
        first[0]["text"].as_str().unwrap().contains("sh test.sh"),
        "repository instructions attached"
    );
}

#[test]
fn an_allowed_edit_applies_exactly_what_was_shown() {
    let replies = vec![tools("", &[edit_call()]), answer("Fixed.")];
    let (r, _, repo) = go("edit", replies, ScriptedUser::new(vec![Answer::Allow]));
    assert_eq!(outcome(&r), Outcome::Completed);
    assert_eq!(repo.read("lib/math.sh"), FIXED);
    let call = &r.turn().calls[0];
    assert_eq!(
        call.state,
        CallState::Done {
            authority: Authority::User,
            ok: true
        }
    );
    assert!(
        call.preview
            .as_deref()
            .unwrap()
            .contains("-  echo $(( $1 - $2 ))\n+  echo $(( $1 + $2 ))")
    );
}

#[test]
fn declining_changes_nothing_and_the_same_action_is_not_asked_again() {
    let replies = vec![
        tools("", &[edit_as("e1")]),
        tools("", &[edit_as("e2")]),
        answer("Okay."),
    ];
    let (r, provider, repo) = go("decline", replies, ScriptedUser::new(vec![Answer::Decline]));
    assert_eq!(outcome(&r), Outcome::Completed);
    assert_eq!(r.user.asked.len(), 1, "no pressure after a decline");
    assert_eq!(repo.read("lib/math.sh"), super::fixture_repo::BUGGY);
    assert_eq!(r.turn().calls[0].state, CallState::Declined);
    assert!(
        matches!(&r.turn().calls[1].state, CallState::Rejected(why) if why.contains("declined this exact action"))
    );
    let told = provider.requests()[1].messages.last().unwrap().to_string();
    assert!(told.contains("The user declined this action"), "{told}");
}

#[test]
fn stale_or_forged_approvals_never_write() {
    let user = |root: std::path::PathBuf| {
        let touch =
            move || std::fs::write(root.join("lib/math.sh"), "add() { :; }\n# mine\n").unwrap();
        ScriptedUser::new(vec![Answer::Then(Box::new(touch), Box::new(Answer::Allow))])
    };
    let repo = FixtureRepo::create(&std::env::temp_dir(), "stale").unwrap();
    let provider = Arc::new(Scripted::new(vec![
        tools("", &[edit_call()]),
        answer("Hm."),
    ]));
    let r = run(
        provider,
        repo.root.clone(),
        "fix",
        user(repo.root.clone()),
        Limits::default(),
        None,
        &Cancel::default(),
    );
    assert_eq!(outcome(&r), Outcome::Completed);
    assert!(
        repo.read("lib/math.sh").contains("# mine"),
        "the user's change survives"
    );
    let call = &r.turn().calls[0];
    assert_eq!(
        call.state,
        CallState::Done {
            authority: Authority::User,
            ok: false
        }
    );
    assert!(call.result.as_deref().unwrap().contains("changed after"));

    let (r, _, repo) = go(
        "forged",
        vec![tools("", &[edit_call()]), answer("ok")],
        ScriptedUser::new(vec![Answer::AllowOther]),
    );
    assert_eq!(
        r.turn().calls[0].state,
        CallState::Declined,
        "a binding mismatch is not an approval"
    );
    assert_eq!(repo.read("lib/math.sh"), super::fixture_repo::BUGGY);
}

#[test]
fn commands_run_as_linked_steps_and_failures_go_back_to_the_model() {
    let run_tests = |id| (id, "run_command", json!({"command": "sh test.sh"}));
    let replies = vec![
        tools("", &[run_tests("r1")]),
        tools("", &[edit_call()]),
        tools("", &[run_tests("r2")]),
        answer("Tests pass."),
    ];
    let user = ScriptedUser::new(vec![Answer::Allow, Answer::Allow, Answer::Allow]);
    let (r, provider, _) = go("command", replies, user);
    assert_eq!(outcome(&r), Outcome::Completed);
    let t = r.turn();
    assert_eq!(
        t.calls[0].state,
        CallState::Done {
            authority: Authority::User,
            ok: false
        }
    );
    assert!(
        t.calls[0]
            .result
            .as_deref()
            .unwrap()
            .starts_with("Exit status 1.\nFAIL: add 2 3 = -1")
    );
    assert_eq!(
        t.calls[2].state,
        CallState::Done {
            authority: Authority::User,
            ok: true
        }
    );
    let command = t.calls[0].command.unwrap();
    let step = r.journal.session.step(command).unwrap();
    assert_eq!(step.agent_origin(), Some((1, 1)));
    let told = provider.requests()[1].messages.last().unwrap().to_string();
    assert!(
        told.contains("\"is_error\":true") && told.contains("FAIL: add"),
        "{told}"
    );
}

#[test]
fn malformed_unknown_and_outside_calls_are_rejected_without_running() {
    let mut bad = tools(
        "",
        &[
            ("t1", "read_file", json!({"path": "../outside/secret.txt"})),
            ("t2", "rm_rf", json!({})),
            ("t3", "read_file", json!({"path": 7})),
        ],
    );
    if let Reply::Events(events) = &mut bad {
        events.insert(
            0,
            super::provider::StreamEvent::ToolCall(super::provider::ProposedCall {
                index: 9,
                id: "t0".into(),
                name: "read_file".into(),
                input: Err("invalid JSON input: EOF".into()),
            }),
        );
    }
    let (r, provider, repo) = go(
        "reject",
        vec![bad, answer("Done.")],
        ScriptedUser::default(),
    );
    assert_eq!(outcome(&r), Outcome::Completed);
    let t = r.turn();
    assert_eq!(t.calls.len(), 4);
    assert!(
        t.calls
            .iter()
            .all(|c| matches!(c.state, CallState::Rejected(_))),
        "{:?}",
        t.calls
    );
    let told = provider.requests()[1].messages.last().unwrap().to_string();
    let secret = std::fs::read_to_string(repo.outside.join("secret.txt")).unwrap();
    assert!(
        !told.contains(secret.trim()),
        "nothing outside the root is read"
    );
    assert_eq!(provider.remaining(), 0);
}

#[test]
fn nothing_runs_from_a_cut_off_response_or_without_a_durable_start() {
    let replies = vec![super::scripted::response("", &[edit_call()], "max_tokens")];
    let (r, _, repo) = go("maxtokens", replies, ScriptedUser::new(vec![Answer::Allow]));
    assert_eq!(outcome(&r), Outcome::BudgetExhausted);
    assert!(r.user.asked.is_empty());
    assert_eq!(repo.read("lib/math.sh"), super::fixture_repo::BUGGY);

    let repo = FixtureRepo::create(&std::env::temp_dir(), "durable").unwrap();
    let mut journal = super::journal::MemoryJournal::new(crate::work::session::WorkSession::new(
        crate::work::ids::SessionId(1),
        super::testkit::project(&repo.root),
        0,
    ));
    journal.durable_result = Err("disk full".into());
    let provider = Arc::new(Scripted::new(vec![tools("", &[edit_call()])]));
    let r = run(
        provider,
        repo.root.clone(),
        "fix",
        ScriptedUser::new(vec![Answer::Allow]),
        Limits::default(),
        Some(journal),
        &Cancel::default(),
    );
    assert_eq!(outcome(&r), Outcome::Failed);
    assert_eq!(
        repo.read("lib/math.sh"),
        super::fixture_repo::BUGGY,
        "fail closed"
    );
}

#[test]
fn universal_render_round_trips_local_edits_without_requests_or_execution() {
    use crate::work::{
        Event, WorkSession,
        codec::{self, Decoded},
        turn_event::TurnEvent,
    };
    let (mut r, provider, repo) = go(
        "universal",
        vec![
            tools(
                "Explore this estimate.",
                &[(
                    "v1",
                    "render_visualization",
                    crate::work::universal::fixture(),
                )],
            ),
            answer("Adjust the controls."),
        ],
        ScriptedUser::default(),
    );
    assert_eq!(outcome(&r), Outcome::Completed);
    assert!(r.user.asked.is_empty());
    assert!(
        provider.requests()[0]
            .tools
            .iter()
            .any(|t| t.name == "render_visualization")
    );
    assert_eq!(
        r.turn().calls[0].state,
        CallState::Done {
            authority: Authority::Policy,
            ok: true
        }
    );
    let surface = r.turn().calls[0].surface.as_ref().unwrap();
    assert_eq!(surface.value(&surface.components[2]), 1500.);
    let requests = provider.requests().len();
    let step = r.journal.session.steps()[0].id;
    let change = |call, component: &str, value| {
        Event::Turn(TurnEvent::ValueChanged {
            step,
            call,
            component: component.into(),
            value,
        })
    };
    r.journal
        .session
        .apply(10, change(1, "hours", 30.))
        .unwrap();
    let surface = r.turn().calls[0].surface.as_ref().unwrap();
    assert_eq!(surface.value(&surface.components[2]), 2250.);
    assert_eq!(surface.value(&surface.components[3]), 2250.);
    let before = r.journal.session.export_jsonl();
    for e in [
        change(1, "hours", 41.),
        change(1, "hours", f64::NAN),
        change(1, "total", 100.),
        change(2, "hours", 10.),
        change(1, "run_command", 1.),
    ] {
        assert!(r.journal.session.apply(11, e).is_err());
        assert_eq!(r.journal.session.export_jsonl(), before);
    }
    let s = &r.journal.session;
    let mut restored = WorkSession::new(s.id, s.project.clone(), s.created_ms);
    for line in before.lines().skip(1) {
        let Decoded::Event { at, event } = codec::decode(line) else {
            panic!("undecodable event")
        };
        restored.replay(at, event).unwrap();
    }
    assert_eq!(restored.export_jsonl(), before);
    assert_eq!(restored.steps()[0].turn().unwrap(), r.turn());
    assert_eq!(
        provider.requests().len(),
        requests,
        "local changes and restoration never request a model"
    );
    assert_eq!(restored.steps().len(), 1, "no command steps");
    assert_eq!(
        repo.read("lib/math.sh"),
        crate::harness::fixture_repo::BUGGY
    );
}

#[test]
fn universal_render_rejects_unknown_actions_and_malformed_bindings() {
    let mut malicious = crate::work::universal::fixture();
    malicious["components"][0]["on_change"] = json!({"tool":"run_command","command":"touch owned"});
    let mut unknown = crate::work::universal::fixture();
    unknown["components"][2]["value"] = json!("/missing");
    let (r, _, _) = go(
        "universal-invalid",
        vec![
            tools(
                "",
                &[
                    ("bad1", "render_visualization", malicious),
                    ("bad2", "render_visualization", unknown),
                ],
            ),
            answer("Unsupported."),
        ],
        ScriptedUser::default(),
    );
    assert!(
        r.turn()
            .calls
            .iter()
            .all(|c| matches!(c.state, CallState::Rejected(_)) && c.surface.is_none())
    );
    assert!(r.user.asked.is_empty());
}

#[test]
fn provider_receives_masked_instructions_and_tool_output() {
    let repo = FixtureRepo::create(&std::env::temp_dir(), "privacy").unwrap();
    std::fs::write(repo.root.join("note.txt"), "DB_PASSWORD=fixture_value\npublic line").unwrap();
    let provider = Arc::new(Scripted::new(vec![
        tools("", &[("t1", "read_file", json!({"path": "note.txt"}))]),
        answer("Done."),
    ]));
    let result = run(
        provider.clone(),
        repo.root.clone(),
        "API_KEY=fixture_prompt",
        ScriptedUser::default(),
        Limits::default(),
        None,
        &Cancel::default(),
    );
    assert_eq!(outcome(&result), Outcome::Completed);
    let requests = provider.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        let sent = serde_json::to_string(&request.messages).unwrap();
        assert!(!sent.contains("fixture_prompt") && !sent.contains("fixture_value"));
        assert!(sent.contains("API_KEY=[redacted]"));
    }
    let last = serde_json::to_string(&requests[1].messages).unwrap();
    assert!(last.contains("DB_PASSWORD=[redacted]") && last.contains("public line"));
}
