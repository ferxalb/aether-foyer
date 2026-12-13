//! Which model and provider an agent runs on: inherited by default, routed only to what the
//! caller configured, and never to another provider without the user's approval. Scripts prove
//! Foyer's own behavior, not a model's.

use std::sync::Arc;

use serde_json::json;

use super::tests_support::*;
use super::{Route, Routing, TreeLimits};
use crate::harness::provider::{Cancel, Provider};
use crate::harness::scripted::{answer, tools};
use crate::harness::testkit::ScriptedUser;
use crate::harness::turn_loop::Limits;
use crate::work::turn_event::Outcome;

fn route(name: &str, model: &str, provider: Option<Arc<dyn Provider>>) -> Route {
    Route {
        name: name.into(),
        model: model.into(),
        effort: None,
        provider,
    }
}

fn spawner(route: Option<&'static str>) -> Arc<Brain> {
    Brain::new(move |r| {
        if is_child(r) {
            return answer("child answer");
        }
        match round(r) {
            0 => {
                let mut input = json!({"task": "look around"});
                if let Some(route) = route {
                    input["route"] = json!(route);
                }
                tools("", &[call("s1", "spawn_agent", input), await_a("w1", "a1")])
            }
            _ => answer("done"),
        }
    })
}

fn run(name: &str, brain: Arc<Brain>, routing: Routing) -> Tree {
    run_tree_routed(
        name,
        brain,
        TreeLimits::default(),
        Limits::default(),
        routing,
        ScriptedUser::default(),
        &Cancel::default(),
    )
}

fn models(brain: &Brain) -> (Vec<String>, Vec<String>) {
    let all = brain.requests();
    let pick = |child: bool| {
        all.iter()
            .filter(|r| is_child(r) == child)
            .map(|r| r.model.clone())
            .collect()
    };
    (pick(false), pick(true))
}

fn spawn_schema(brain: &Brain) -> String {
    let first = &brain.requests()[0];
    let spec = first
        .tools
        .iter()
        .find(|s| s.name == "spawn_agent")
        .unwrap();
    spec.schema.to_string()
}

#[test]
fn without_routes_an_agent_inherits_and_the_spawn_tool_is_what_it_was() {
    let brain = spawner(None);
    let t = run("route-inherit", brain.clone(), Routing::default());
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Completed);
    let (root, child) = models(&brain);
    assert_eq!(
        (root, child),
        (
            vec!["fixture-model".to_string(); 2],
            vec!["fixture-model".to_string()]
        )
    );
    assert!(!spawn_schema(&brain).contains("route"));
}

#[test]
fn a_named_route_changes_the_model_on_the_same_provider() {
    let brain = spawner(Some("fast"));
    let routing = Routing::default().route(route("fast", "fast-model", None));
    let t = run("route-named", brain.clone(), routing);
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Completed);
    let (root, child) = models(&brain);
    assert_eq!(root, ["fixture-model", "fixture-model"]);
    assert_eq!(child, ["fast-model"]);
    assert!(spawn_schema(&brain).contains("\"enum\":[\"fast\"]"));
}

#[test]
fn a_default_route_applies_unless_the_spawn_names_another() {
    let brain = spawner(None);
    let routing = Routing::default()
        .route(route("fast", "fast-model", None))
        .default_route("fast");
    let t = run("route-default", brain.clone(), routing);
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Completed);
    assert_eq!(models(&brain).1, ["fast-model"]);
}

#[test]
fn an_unknown_route_refuses_the_spawn_and_starts_nothing() {
    let brain = spawner(Some("slow"));
    let routing = Routing::default().route(route("fast", "fast-model", None));
    let t = run("route-unknown", brain.clone(), routing);
    let why = read_by_root(&t, 1);
    assert!(
        why.contains("Not started") && why.contains("available: fast"),
        "{why}"
    );
    assert!(models(&brain).1.is_empty(), "no child request was sent");
}

#[test]
fn another_provider_is_refused_without_approval_and_receives_nothing() {
    let elsewhere = Brain::at("https://other.test", |_| answer("elsewhere says hi"));
    let other: Arc<dyn Provider> = elsewhere.clone();
    let brain = spawner(Some("elsewhere"));
    let routing = Routing::default().route(route("elsewhere", "other-model", Some(other)));
    let t = run("route-refused", brain.clone(), routing);
    let why = read_by_root(&t, 1);
    assert!(
        why.contains("would send this project's data to scripted at https://other.test"),
        "{why}"
    );
    assert!(why.contains("not approved"), "{why}");
    assert!(elsewhere.requests().is_empty(), "no project data left");
    assert!(models(&brain).1.is_empty());
}

#[test]
fn an_approved_endpoint_serves_the_agent_and_only_the_agent() {
    let elsewhere = Brain::at("https://other.test", |_| answer("elsewhere says hi"));
    let other: Arc<dyn Provider> = elsewhere.clone();
    let brain = spawner(Some("elsewhere"));
    let routing = Routing::default()
        .route(route("elsewhere", "other-model", Some(other)))
        .approve_endpoint("scripted", "https://other.test");
    let t = run("route-approved", brain.clone(), routing);
    assert_eq!(t.ended.as_ref().unwrap().outcome, Outcome::Completed);
    assert!(read_by_root(&t, 2).contains("elsewhere says hi"));
    let sent = elsewhere.requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].model, "other-model");
    assert!(
        models(&brain).1.is_empty(),
        "the parent's provider saw no child request"
    );
}

#[test]
fn approving_a_name_or_another_endpoint_does_not_approve_this_one() {
    for approval in [
        ("scripted", "https://home.test"),
        ("other", "https://other.test"),
    ] {
        let elsewhere = Brain::at("https://other.test", |_| answer("elsewhere says hi"));
        let other: Arc<dyn Provider> = elsewhere.clone();
        let brain = spawner(Some("elsewhere"));
        let routing = Routing::default()
            .route(route("elsewhere", "other-model", Some(other)))
            .approve_endpoint(approval.0, approval.1);
        let t = run("route-wrong-approval", brain.clone(), routing);
        assert!(read_by_root(&t, 1).contains("not approved"), "{approval:?}");
        assert!(elsewhere.requests().is_empty());
    }
}
