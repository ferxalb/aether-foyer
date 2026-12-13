//! The ordering rules for sub-agent events (cut 005.4.1).

use super::event::Event;
use super::reduce::Rejected;
use super::turn_event::{Outcome, TurnEvent as T};
use super::turn_tests::{session, submitted};

fn spawned(agent: u32, parent: u32) -> Event {
    Event::Turn(T::AgentSpawned {
        step: 1,
        agent,
        parent,
        depth: if parent == 0 { 1 } else { 2 },
        call: 1,
        task: "look".into(),
        model: "m".into(),
    })
}

fn ended(agent: u32) -> Event {
    Event::Turn(T::AgentEnded {
        step: 1,
        agent,
        outcome: Outcome::Completed,
        reason: String::new(),
        result: "found".into(),
        requests: 1,
        calls: 0,
        output_tokens: 10,
        usage: Default::default(),
    })
}

fn turn_ended() -> Event {
    Event::Turn(T::Ended {
        step: 1,
        outcome: Outcome::Completed,
        reason: String::new(),
    })
}

fn open() -> super::session::WorkSession {
    let mut s = session();
    s.apply(1, submitted(1)).unwrap();
    s
}

#[test]
fn agents_are_numbered_in_order_start_under_a_known_parent_and_end_once() {
    let mut s = open();
    assert_eq!(
        s.apply(2, spawned(2, 0)),
        Err(Rejected::OutOfOrder),
        "numbered from 1"
    );
    s.apply(2, spawned(1, 0)).unwrap();
    assert_eq!(
        s.apply(3, spawned(1, 0)),
        Err(Rejected::OutOfOrder),
        "no repeated number"
    );
    assert_eq!(
        s.apply(3, spawned(3, 0)),
        Err(Rejected::OutOfOrder),
        "no gap"
    );
    assert_eq!(
        s.apply(3, spawned(2, 7)),
        Err(Rejected::OutOfOrder),
        "unknown parent"
    );
    s.apply(3, spawned(2, 1)).unwrap();
    assert_eq!(
        s.apply(4, ended(9)),
        Err(Rejected::OutOfOrder),
        "unknown agent"
    );
    s.apply(4, ended(2)).unwrap();
    assert_eq!(
        s.apply(5, ended(2)),
        Err(Rejected::OutOfOrder),
        "one end only"
    );
}

#[test]
fn a_turn_cannot_end_while_an_agent_runs() {
    let mut s = open();
    s.apply(2, spawned(1, 0)).unwrap();
    assert_eq!(s.apply(3, turn_ended()), Err(Rejected::OutOfOrder));
    s.apply(3, ended(1)).unwrap();
    s.apply(4, turn_ended()).unwrap();
    assert_eq!(
        s.apply(5, spawned(2, 0)),
        Err(Rejected::NotRunning),
        "nothing after the end"
    );
}

#[test]
fn recovery_ends_running_agents_as_interrupted_before_the_turn() {
    use super::event::Interruption;
    let mut s = open();
    s.apply(2, spawned(1, 0)).unwrap();
    s.apply(3, spawned(2, 1)).unwrap();
    s.apply(4, ended(2)).unwrap();
    s.interrupt_running(5, Interruption::Quit);
    let turn = s.steps()[0].turn().unwrap();
    assert!(!turn.is_open());
    let how: Vec<Outcome> = turn
        .agents
        .iter()
        .map(|a| a.end.as_ref().unwrap().outcome)
        .collect();
    assert_eq!(how, [Outcome::Interrupted, Outcome::Completed]);
}
