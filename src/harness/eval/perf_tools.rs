use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use serde_json::{Value, json};

use super::perf::ms;
use crate::harness::execute::read_only;
use crate::harness::fixture_repo::{BUGGY, FixtureRepo};
use crate::harness::provider::{Cancel, ModelRequest, Provider, StreamEvent};
use crate::harness::scripted::{Reply, Scripted, answer, tools};
use crate::harness::testkit::{Answer, ScriptedUser, run};
use crate::harness::tools::{Invocation, paths::Root};
use crate::harness::turn_loop::Limits;
use crate::work::turn::CallState;
use crate::work::turn_event::Outcome;

pub(super) fn read(base: &Path) -> Value {
    let repo = FixtureRepo::create(base, "perf-read").expect("fixture");
    let root = Root::new(&repo.root).expect("root");
    let call = Invocation::ReadFile {
        path: "lib/math.sh".into(),
        start: 1,
        lines: 100,
    };
    let start = Instant::now();
    let result = read_only(&root, &call, &Cancel::default()).expect("fixture read");
    let elapsed = ms(start);
    assert!(result.contains(BUGGY.lines().next().unwrap()));
    json!({"read_ms": elapsed})
}

struct StopAfterText {
    scripted: Scripted,
    stopped: OnceLock<Instant>,
}

impl Provider for StopAfterText {
    fn name(&self) -> &'static str {
        self.scripted.name()
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, sink: &mut dyn FnMut(StreamEvent)) {
        self.scripted.stream(request, cancel, &mut |event| {
            let text = matches!(event, StreamEvent::Text { .. });
            sink(event);
            if text {
                self.stopped.set(Instant::now()).unwrap();
                cancel.request();
            }
        });
    }
}

pub(super) fn cancel(base: &Path) -> Value {
    let repo = FixtureRepo::create(base, "perf-cancel").expect("fixture");
    let provider = Arc::new(StopAfterText {
        scripted: Scripted::new(vec![Reply::Hang(vec![StreamEvent::Text {
            index: 0,
            text: "partial".into(),
        }])]),
        stopped: OnceLock::new(),
    });
    let result = run(
        provider.clone(),
        repo.root,
        "measure",
        ScriptedUser::default(),
        Limits::default(),
        None,
        &Cancel::default(),
    );
    let elapsed = ms(*provider.stopped.get().expect("stop requested"));
    let turn = result.turn();
    assert_eq!(turn.outcome.as_ref().map(|o| o.0), Some(Outcome::Cancelled));
    assert_eq!(turn.requests[0].text(), "partial");
    json!({"stop_to_turn_end_ms": elapsed})
}

/// An approved command round trip, including the two scripted requests and journal.
pub(super) fn command(base: &Path) -> Value {
    let repo = FixtureRepo::create(base, "perf-command").expect("fixture");
    let provider = Arc::new(Scripted::new(vec![
        tools(
            "",
            &[(
                "command",
                "run_command",
                json!({"command": "printf perf-command-ok"}),
            )],
        ),
        answer("done"),
    ]));
    let start = Instant::now();
    let result = run(
        provider,
        repo.root,
        "measure command execution",
        ScriptedUser::new(vec![Answer::Allow]),
        Limits::default(),
        None,
        &Cancel::default(),
    );
    let elapsed = ms(start);
    let call = &result.turn().calls[0];
    assert!(matches!(&call.state, CallState::Done { ok: true, .. }));
    assert!(call.result.as_deref().unwrap().contains("perf-command-ok"));
    json!({"approved_command_turn_ms": elapsed})
}
