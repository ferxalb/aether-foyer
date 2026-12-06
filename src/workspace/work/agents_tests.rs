//! The agents section of the log, through the real UI: a turn delegates, the agent shows while it
//! runs, and clicking Stop on its row stops that agent while the turn goes on. The provider is
//! scripted (no network, no key); this proves Foyer's handling, not a live model's behavior.

use serde_json::json;

use super::super::test_support::*;
use super::agent_tests::{setup, wait_ended};
use super::tests::{click, with_session};
use crate::harness::scripted::{Reply, answer, tools};
use crate::work::turn_event::Outcome;
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn stop_on_an_agent_row_stops_that_agent_and_the_turn_goes_on(cx: &mut TestAppContext) {
    let replies = vec![
        // The turn starts one agent and waits for it; the agent's only response never ends.
        tools(
            "Delegating.",
            &[
                ("s1", "spawn_agent", json!({"task": "look at everything"})),
                (
                    "w1",
                    "await_agent",
                    json!({"agent": "a1", "timeout_secs": 30}),
                ),
            ],
        ),
        Reply::Hang(Vec::new()),
        answer("The agent was stopped; I carried on."),
    ];
    let (view, cx, repo) = setup(cx, "ui-agent-stop", replies);
    cx.simulate_input("survey the project");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "the agent to be recorded", |cx| {
        with_session(&view, cx, |s| {
            s.steps()
                .iter()
                .find_map(|st| st.turn())
                .is_some_and(|t| t.agents.iter().any(|a| a.running()))
        })
    });
    draw(cx);
    draw(cx);
    let step = with_session(&view, cx, |s| {
        s.steps()
            .iter()
            .find(|st| st.turn().is_some())
            .map(|st| st.id)
    })
    .expect("a turn step");
    click(cx, &format!("work-agent-stop-{step}-1"));
    wait_ended(&view, cx);
    let (how, completed) = with_session(&view, cx, |s| {
        let turn = s.steps().iter().find_map(|st| st.turn()).unwrap();
        (
            turn.agents[0].end.as_ref().map(|e| e.outcome),
            turn.outcome.as_ref().map(|o| o.0),
        )
    });
    assert_eq!(
        how,
        Some(Outcome::Cancelled),
        "the clicked agent was stopped"
    );
    assert_eq!(
        completed,
        Some(Outcome::Completed),
        "the turn itself went on"
    );
    repo.remove();
}
