//! The component gallery's fixture session: one of each thing the work timeline draws (Markdown
//! blocks, code, a command with standard error, a failed command, a model failure, a diff waiting
//! for approval and an interrupted turn). Every text says it is a fixture; nothing ran.

use serde_json::json;

use super::event::{Event, ExitFacts, Origin, Stream};
use super::session::WorkSession;
use super::synthetic::{close_turn, open_turn};
use super::turn_event::{Authority, Outcome, TurnEvent};

pub const MARKDOWN: &str = "## Gallery: a model response (fixture)\n\nParagraph text with `inline code`, **strong** and _emphasis_. A link stays text: [OpenMono](https://openmono.com).\n\n### Lists\n\n- A bullet with `--flag` and `=>` kept literal\n  - nested once\n1. numbered\n2. continues\n\n> A quoted note from the fixture.\n\n---\n\n```rust\nfn add(a: i32, b: i32) -> i32 {\n    a + b // != a - b\n}\n```\n";

const DIFF: &str = "--- a/lib/math.sh\n+++ b/lib/math.sh\n@@ -1,4 +1,4 @@\n # Fixture library\n add() {\n-  echo $(( $1 - $2 ))\n+  echo $(( $1 + $2 ))\n }\n";

pub fn gallery(session: &mut WorkSession, at_ms: u64) {
    let apply = |s: &mut WorkSession, e: Event| {
        let _ = s.apply(at_ms, e);
    };
    // A command with standard output and standard error.
    let step = session.next_step_id();
    apply(session, started(step, "sh build.sh   # fixture"));
    apply(session, Event::Output { step, stream: Stream::Stdout, text: "compiling 12 files\nlinking\n".into() });
    apply(session, Event::Output { step, stream: Stream::Stderr, text: "warning: unused variable `x`\n".into() });
    apply(session, exited(step, 0));
    // A failed command.
    let step = session.next_step_id();
    apply(session, started(step, "sh test.sh   # fixture"));
    apply(session, Event::Output { step, stream: Stream::Stderr, text: "FAIL add: expected 5, got -1\n".into() });
    apply(session, exited(step, 1));
    // A turn with every Markdown block, a read call and a model failure on its second request.
    let step = session.next_step_id();
    for e in open_turn(step, "Show every block the timeline draws") {
        apply(session, Event::Turn(e));
    }
    apply(session, Event::Turn(TurnEvent::ModelText { step, request: 1, index: 0, text: MARKDOWN.into() }));
    for e in close_turn(step) {
        apply(session, Event::Turn(e));
    }
    // Routine reads, folded into one activity line, then the answer.
    let step = session.next_step_id();
    for e in open_turn(step, "Look around the project (fixture)") {
        apply(session, Event::Turn(e));
    }
    let reads = [
        ("list_files", json!({})),
        ("read_file", json!({"path": "lib/math.sh"})),
        ("read_file", json!({"path": "test.sh"})),
        ("search_text", json!({"query": "add"})),
    ];
    for (i, (name, input)) in reads.iter().enumerate() {
        let call = i as u32 + 1;
        let (name, input) = (name.to_string(), input.clone());
        let e = TurnEvent::ToolProposed { step, call, request: 1, index: call, id: format!("g-{call}"), name, input };
        apply(session, Event::Turn(e));
    }
    let [completed, ended] = <[TurnEvent; 2]>::try_from(close_turn(step)).ok().unwrap();
    apply(session, Event::Turn(completed));
    for call in 1..=reads.len() as u32 {
        let started = TurnEvent::ToolStarted { step, call, authority: Authority::Policy, command: None };
        apply(session, Event::Turn(started));
        let result = "fixture contents".into();
        apply(session, Event::Turn(TurnEvent::ToolCompleted { step, call, ok: true, result }));
    }
    apply(session, Event::Turn(ended));
    // An interrupted turn.
    let step = session.next_step_id();
    for e in open_turn(step, "Summarize the log (fixture)") {
        apply(session, Event::Turn(e));
    }
    let text = "Reading the build log first.".to_string();
    apply(session, Event::Turn(TurnEvent::ModelText { step, request: 1, index: 0, text }));
    let reason = "Fixture: Foyer stopped while this turn was running.".to_string();
    apply(session, Event::Turn(TurnEvent::Ended { step, outcome: Outcome::Interrupted, reason }));
    // Left open, waiting for approval of an exact diff. No agent is running in the gallery, so
    // its buttons answer nothing.
    let step = session.next_step_id();
    for e in open_turn(step, "Fix add (fixture approval: its buttons answer nothing)") {
        apply(session, Event::Turn(e));
    }
    let text = "The operator is wrong. This is the change:".to_string();
    apply(session, Event::Turn(TurnEvent::ModelText { step, request: 1, index: 0, text }));
    let input = json!({"path": "lib/math.sh", "old_text": "$1 - $2", "new_text": "$1 + $2"});
    apply(
        session,
        Event::Turn(TurnEvent::ToolProposed {
            step,
            call: 1,
            request: 1,
            index: 1,
            id: "gallery-edit".into(),
            name: "edit_file".into(),
            input,
        }),
    );
    apply(
        session,
        Event::Turn(TurnEvent::ToolApprovalRequested {
            step,
            call: 1,
            binding: "fixture-binding".into(),
            preview: DIFF.into(),
        }),
    );
}

fn started(step: u32, line: &str) -> Event {
    Event::CommandStarted {
        step,
        line: line.into(),
        cwd: "/fixture".into(),
        environment: "local".into(),
        origin: Origin::User,
        pid: 0,
    }
}

fn exited(step: u32, code: i32) -> Event {
    Event::CommandExited { step, exit: ExitFacts { code: Some(code), signal: None, forced: false, lingering: false } }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_gallery_fixture_is_accepted_and_waits_for_approval() {
        use crate::work::session::{ProjectRef, SessionId};
        use crate::work::turn::CallState;
        let project = ProjectRef { uid: crate::work::ids::ProjectUid::fresh(), name: "p".into(), path: None };
        let mut s = super::WorkSession::new(SessionId::fresh(|_| false), project, 0);
        super::gallery(&mut s, 1);
        assert_eq!(s.steps().len(), 6);
        let last = s.steps().last().unwrap().turn().unwrap();
        assert!(matches!(last.calls[0].state, CallState::AwaitingApproval { .. }));
        let reads = s.steps()[3].turn().unwrap();
        assert!(reads.calls.iter().all(|c| matches!(c.state, CallState::Done { ok: true, .. })));
    }
}
