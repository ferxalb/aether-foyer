//! Deterministic synthetic histories for performance measurements, UI tests and the
//! `history` demo: commands with output, and agent turns with Markdown text and tool calls,
//! applied through [`WorkSession::apply`] like any other record. Labeled as fixtures wherever
//! they are shown; nothing here runs a process or contacts a model.

use serde_json::json;

use super::event::{Event, ExitFacts, Origin, Stream};
use super::session::WorkSession;
use super::turn_event::{Outcome, TurnEvent, Usage};

pub const PROVIDER: &str = "synthetic fixture";

/// Appends `units` presentation items: every fourth one an agent turn, the others commands.
pub fn fill(session: &mut WorkSession, units: usize, at_ms: u64) {
    for unit in 0..units {
        if unit % 4 == 3 {
            turn(session, unit, at_ms);
        } else {
            command(session, unit, 3, at_ms);
        }
    }
}

/// A finished command step with `lines` lines of output.
pub fn command(session: &mut WorkSession, unit: usize, lines: usize, at_ms: u64) {
    let step = session.next_step_id();
    let mut apply = |e| {
        let _ = session.apply(at_ms, e);
    };
    apply(Event::CommandStarted {
        step,
        line: format!("echo fixture-{unit}"),
        cwd: "/fixture".into(),
        environment: "local".into(),
        origin: Origin::User,
        pid: 0,
    });
    let text: String = (0..lines).map(|l| format!("fixture {unit} line {l}\n")).collect();
    apply(Event::Output { step, stream: Stream::Stdout, text });
    let exit = ExitFacts { code: Some(0), signal: None, forced: false, lingering: false };
    apply(Event::CommandExited { step, exit });
}

/// A finished agent turn: a Markdown answer with a code block and one rejected tool call.
pub fn turn(session: &mut WorkSession, unit: usize, at_ms: u64) {
    let step = session.next_step_id();
    let text = format!(
        "## Fixture answer {unit}\n\nThe `add` helper is **wrong**; see the code:\n\n```sh\nadd() {{ echo $(( $1 - $2 )); }}\n```\n\n- check the test\n- fix the operator\n"
    );
    for event in open_turn(step, &format!("question {unit}"))
        .into_iter()
        .chain([
            TurnEvent::ModelText { step, request: 1, index: 0, text },
            TurnEvent::ToolProposed {
                step,
                call: 1,
                request: 1,
                index: 1,
                id: format!("fx-{unit}"),
                name: "read_file".into(),
                input: json!({"path": "lib/math.sh"}),
            },
            TurnEvent::ToolRejected { step, call: 1, reason: "fixture".into() },
        ])
        .chain(close_turn(step))
    {
        let _ = session.apply(at_ms, Event::Turn(event));
    }
}

/// The records that open turn `step` and its first model request.
pub fn open_turn(step: u32, question: &str) -> Vec<TurnEvent> {
    vec![
        TurnEvent::Submitted {
            step,
            text: question.into(),
            provider: PROVIDER.into(),
            model: PROVIDER.into(),
        },
        TurnEvent::ModelRequested { step, request: 1, estimate: 0 },
    ]
}

/// The records that complete request 1 and end turn `step`.
pub fn close_turn(step: u32) -> Vec<TurnEvent> {
    vec![
        TurnEvent::ModelCompleted {
            step,
            request: 1,
            stop: "end_turn".into(),
            usage: Usage::default(),
            message: json!({"role": "assistant", "content": []}),
        },
        TurnEvent::Ended { step, outcome: Outcome::Completed, reason: String::new() },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::session::{ProjectRef, SessionId};

    #[test]
    fn every_fixture_record_is_accepted() {
        let project = ProjectRef { uid: crate::work::ids::ProjectUid::fresh(), name: "p".into(), path: None };
        let mut s = WorkSession::new(SessionId::fresh(|_| false), project, 0);
        fill(&mut s, 8, 1);
        assert_eq!(s.steps().len(), 8);
        let turns: Vec<_> = s.steps().iter().filter_map(|st| st.turn()).collect();
        assert_eq!(turns.len(), 2);
        assert!(turns.iter().all(|t| !t.is_open() && t.calls.len() == 1));
        assert!(s.steps().iter().all(|st| st.turn().is_some() || st.output.len() == 3));
    }
}
