//! Deterministic drivers for the loop: a scripted user ([`ScriptedUser`]) and a runner that
//! executes one turn against a fixture project with an in-memory journal. Used by the loop's
//! tests and by the evaluation harness.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use super::journal::MemoryJournal;
use super::provider::{Cancel, Provider};
use super::turn_loop::{Ask, Decider, Decision, Ended, Instructions, Limits, TurnSetup, run_turn};
use crate::work::ids::{ProjectUid, SessionId};
use crate::work::session::{ProjectRef, WorkSession};
use crate::work::turn::Turn;

/// One scripted answer to an approval request.
pub enum Answer {
    Allow,
    Decline,
    Stop,
    /// Answer with a binding other than the one shown (a forged or stale approval).
    AllowOther,
    /// Run something first (e.g. change the file), then answer.
    Then(Box<dyn FnMut() + Send>, Box<Answer>),
}

#[derive(Default)]
pub struct ScriptedUser {
    pub answers: VecDeque<Answer>,
    /// Approval requests seen: `(call, binding)`.
    pub asked: Vec<(u32, String)>,
    /// A cancel to request when asked (simulates pressing Stop while a request is pending).
    pub stop_with: Option<Cancel>,
}

impl ScriptedUser {
    pub fn new(answers: Vec<Answer>) -> Self {
        Self {
            answers: answers.into(),
            ..Self::default()
        }
    }
}

fn resolve(answer: Answer, binding: &str) -> Decision {
    match answer {
        Answer::Allow => Decision::Allow(binding.into()),
        Answer::AllowOther => Decision::Allow(format!("{binding}-other")),
        Answer::Decline => Decision::Decline,
        Answer::Stop => Decision::Stop,
        Answer::Then(mut first, then) => {
            first();
            resolve(*then, binding)
        }
    }
}

impl Decider for ScriptedUser {
    fn decide(&mut self, ask: &Ask, _cancel: &Cancel) -> Decision {
        let binding = ask.binding;
        self.asked.push((ask.call, binding.into()));
        if let Some(cancel) = &self.stop_with {
            cancel.request();
            return Decision::Stop;
        }
        // No scripted answer: the user never allows by default.
        resolve(self.answers.pop_front().unwrap_or(Answer::Decline), binding)
    }
}

pub fn project(root: &std::path::Path) -> ProjectRef {
    ProjectRef {
        uid: ProjectUid::parse("fixture").expect("valid uid"),
        name: "calc".into(),
        path: Some(root.display().to_string()),
    }
}

pub struct Run {
    #[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
    pub ended: Result<Ended, String>,
    pub journal: MemoryJournal,
    pub user: ScriptedUser,
}

impl Run {
    pub fn turn(&self) -> &Turn {
        let step = self
            .journal
            .session
            .steps()
            .iter()
            .rev()
            .find_map(|s| s.turn());
        step.expect("a turn was recorded")
    }
}

/// Runs one turn of `text` with `provider` in `root`, answering approvals from `user`.
pub fn run(
    provider: Arc<dyn Provider>,
    root: PathBuf,
    text: &str,
    user: ScriptedUser,
    limits: Limits,
    journal: Option<MemoryJournal>,
    cancel: &Cancel,
) -> Run {
    let (ended, journal, user) = run_as(
        provider,
        ("fixture-model", None),
        root,
        text,
        user,
        limits,
        journal,
        cancel,
    );
    Run {
        ended,
        journal,
        user,
    }
}

/// [`run`] with any decider and a named model and effort (the live evaluation).
#[allow(clippy::too_many_arguments)]
pub fn run_as<D: Decider>(
    provider: Arc<dyn Provider>,
    (model, effort): (&str, Option<&str>),
    root: PathBuf,
    text: &str,
    user: D,
    limits: Limits,
    journal: Option<MemoryJournal>,
    cancel: &Cancel,
) -> (Result<Ended, String>, MemoryJournal, D) {
    let mut journal = journal
        .unwrap_or_else(|| MemoryJournal::new(WorkSession::new(SessionId(1), project(&root), 0)));
    let earlier: Vec<Turn> = journal
        .session
        .steps()
        .iter()
        .filter_map(|s| s.turn().cloned())
        .collect();
    let instructions = std::fs::read_to_string(root.join("AGENTS.md"))
        .map(|text| {
            vec![Instructions {
                path: "AGENTS.md".into(),
                text,
                truncated: false,
            }]
        })
        .unwrap_or_default();
    let setup = TurnSetup {
        attachments: Default::default(),
        session: journal.session.id,
        project: project(&root),
        step: journal.session.next_step_id(),
        text: text.into(),
        provider,
        model: model.into(),
        effort: effort.map(str::to_string),
        root,
        shell: crate::terminal::posix_sh().into(),
        earlier,
        instructions,
        limits,
    };
    let mut user = user;
    let ended = run_turn(setup, &mut journal, &mut user, cancel);
    (ended, journal, user)
}
