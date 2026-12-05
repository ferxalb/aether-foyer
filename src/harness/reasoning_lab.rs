//! Drivers for the reasoning-continuity tests: stand-ins for the two providers' responses and
//! a session in a fixture project driven turn by turn with the real loop and journal.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::context;
use super::fixture_repo::FixtureRepo;
use super::journal::MemoryJournal;
use super::prefix_check::PrefixChecked;
use super::provider::{Cancel, ModelRequest, OPENAI_REASONING, Provider, StreamEvent};
use super::scripted::{Reply, Scripted, answer, tools};
use super::testkit::{ScriptedUser, project, run_as};
use super::turn_loop::Limits;
use crate::work::codec::{Decoded, decode};
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;
use crate::work::turn::Turn;
use crate::work::turn_event::Outcome;

/// A stand-in for the OpenAI adapter: every response opens with an encrypted reasoning item.
pub(super) struct OpenAiLike {
    pub(super) inner: Scripted,
    made: AtomicUsize,
}

impl Provider for OpenAiLike {
    fn name(&self) -> &'static str {
        "openai"
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        self.inner.stream(request, cancel, &mut |event| {
            out(match event {
                StreamEvent::Text { index, text } => StreamEvent::Text {
                    index: index + 1,
                    text,
                },
                StreamEvent::ToolCall(mut call) => {
                    call.index += 1;
                    StreamEvent::ToolCall(call)
                }
                StreamEvent::Completed(mut done) => {
                    let n = self.made.fetch_add(1, Ordering::SeqCst);
                    if let Some(content) = done.message["content"].as_array_mut() {
                        content.insert(
                            0,
                            json!({"type": OPENAI_REASONING, "item": {
                            "type": "reasoning", "id": format!("rs_{n}"), "summary": [],
                            "encrypted_content": format!("enc-{n}==")}}),
                        );
                    }
                    StreamEvent::Completed(done)
                }
                other => other,
            })
        });
    }
}

#[derive(Clone, Copy)]
pub(super) enum Who {
    Claude(&'static str),
    OpenAi(&'static str),
}

impl Who {
    pub(super) fn model(self) -> &'static str {
        match self {
            Who::Claude(m) | Who::OpenAi(m) => m,
        }
    }

    pub(super) fn provider(self) -> &'static str {
        match self {
            Who::Claude(_) => "scripted",
            Who::OpenAi(_) => "openai",
        }
    }
}

pub(super) enum Fake {
    Claude(Arc<PrefixChecked>),
    OpenAi(Arc<OpenAiLike>),
}

impl Fake {
    pub(super) fn new(who: Who, replies: Vec<Reply>) -> Self {
        match who {
            Who::Claude(_) => Fake::Claude(Arc::new(PrefixChecked::new(replies))),
            Who::OpenAi(_) => Fake::OpenAi(Arc::new(OpenAiLike {
                inner: Scripted::new(replies),
                made: AtomicUsize::new(0),
            })),
        }
    }

    pub(super) fn provider(&self) -> Arc<dyn Provider> {
        match self {
            Fake::Claude(p) => p.clone(),
            Fake::OpenAi(p) => p.clone(),
        }
    }

    pub(super) fn requests(&self) -> Vec<ModelRequest> {
        match self {
            Fake::Claude(p) => p.requests(),
            Fake::OpenAi(p) => p.inner.requests(),
        }
    }

    /// What the conversation check said about each request (OpenAI has no such check).
    pub(super) fn verdicts(&self) -> Vec<Result<usize, String>> {
        match self {
            Fake::Claude(p) => p.verdicts(),
            Fake::OpenAi(_) => Vec::new(),
        }
    }
}

/// One session in a fixture project, driven turn by turn with the real loop.
pub(super) struct Lab {
    pub(super) repo: FixtureRepo,
    pub(super) journal: Option<MemoryJournal>,
    turns: usize,
}

impl Lab {
    pub(super) fn new(name: &str) -> Self {
        let repo = FixtureRepo::create(&std::env::temp_dir(), name).unwrap();
        Self {
            repo,
            journal: None,
            turns: 0,
        }
    }

    /// A turn by `who` with `cycles` tool cycles, then an answer (`cycles + 1` requests).
    pub(super) fn turn(&mut self, who: Who, cycles: usize) -> Fake {
        let n = self.turns;
        self.turns += 1;
        let mut replies: Vec<Reply> = (0..cycles)
            .map(|i| {
                let id = format!("t{n}c{i}");
                tools(
                    "Reading.",
                    &[(id.as_str(), "read_file", json!({"path": "lib/math.sh"}))],
                )
            })
            .collect();
        replies.push(answer(&format!("Done {n}.")));
        let fake = Fake::new(who, replies);
        let (ended, journal, _) = run_as(
            fake.provider(),
            (who.model(), None),
            self.repo.root.clone(),
            &format!("Turn {n}: go."),
            ScriptedUser::default(),
            Limits::default(),
            self.journal.take(),
            &Cancel::default(),
        );
        self.journal = Some(journal);
        let ended = ended.expect("the journal accepted every record");
        assert_eq!(ended.outcome, Outcome::Completed, "turn {n}: {ended:?}");
        fake
    }

    pub(super) fn session(&self) -> &WorkSession {
        &self.journal.as_ref().unwrap().session
    }

    pub(super) fn turns(&self) -> Vec<Turn> {
        self.session()
            .steps()
            .iter()
            .filter_map(|s| s.turn().cloned())
            .collect()
    }

    /// The session as the store restores it: its log decoded and replayed.
    pub(super) fn restored(&self) -> WorkSession {
        let live = self.session();
        let mut s = WorkSession::new(SessionId(1), project(&self.repo.root), 0);
        for line in live.export_jsonl().lines() {
            if let Decoded::Event { at, event } = decode(line) {
                s.replay(at, event).expect("the log replays");
            }
        }
        assert_eq!(s.export_jsonl(), live.export_jsonl());
        s
    }
}

pub(super) fn project_for(turns: &[Turn], who: Who) -> Vec<Value> {
    let earlier: Vec<&Turn> = turns.iter().collect();
    let next = Turn::new("next".into(), who.provider().into(), who.model().into());
    context::messages(&earlier, &next, 0, u64::MAX).unwrap().0
}
