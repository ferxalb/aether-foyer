//! Agent turns on the work surface. A turn's loop runs on its own thread
//! (`crate::harness::turn_loop`); its records arrive here through a channel and are applied to
//! the session like every other event, then saved. Before an edit or a command runs, the loop
//! asks for a durability confirmation, answered by the store's writer after an fsync (or at
//! once for a temporary session, which has no record on disk). Approvals and Stop go back to
//! the loop through their own channel; nothing here runs a tool.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use gpui_kit::Context;

use super::{ProjectContext, WorkEvent, WorkSurface, delegation};
use crate::harness::agents::{Control, TreeLimits, run_root_controlled};
use crate::harness::provider::Cancel;
use crate::harness::remote::{ChannelDecider, ChannelJournal, ToOwner};
use crate::harness::images::Staged;
use crate::harness::turn_loop::{Attached, Decision, Instructions, Limits, TurnSetup};
use crate::work::blobs::Blobs;
use crate::work::event::{Event, StepId};
use crate::work::now_ms;
use crate::work::session::SessionId;
use crate::work::turn_event::{Outcome, TurnEvent};

/// Messages applied per UI update.
const BATCH: usize = 64;
/// Repository instruction files attached to each turn, and the size kept of each.
const INSTRUCTION_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];
const INSTRUCTION_BYTES: usize = 16 * 1024;

pub(super) struct ActiveTurn {
    pub step: StepId,
    cancel: Cancel,
    /// Stops one of the turn's sub-agents (see [`Control`]).
    control: Control,
    decide: mpsc::Sender<(u32, Decision)>,
    /// The session refused one of the loop's records: no durability will be confirmed.
    refused: Option<String>,
}

#[derive(Default)]
pub(super) struct Agents {
    pub active: HashMap<SessionId, ActiveTurn>,
    /// The folder of the work history, where `routes.conf` lives.
    pub dir: Option<PathBuf>,
}

/// Reads the repository's instruction files, bounded, on the turn's thread.
fn instructions(root: &Path, cancel: &Cancel) -> Vec<Instructions> {
    INSTRUCTION_FILES
        .iter()
        .take_while(|_| cancel.stop().is_none())
        .filter_map(|name| {
            let (text, truncated) = crate::harness::tools::files::instruction(
                &root.join(name),
                INSTRUCTION_BYTES,
            )?;
            Some(Instructions {
                path: (*name).into(),
                truncated,
                text,
            })
        })
        .collect()
}

impl WorkSurface {
    pub(super) fn turn_active(&self, session: SessionId) -> bool {
        self.agents.active.contains_key(&session)
    }

    /// Starts an agent turn for `text`. Returns false (nothing started) when no provider is
    /// set up, the project has no folder, or the session already has a turn running.
    pub(super) fn start_turn(
        &mut self,
        session: SessionId,
        context: &ProjectContext,
        text: String,
        images: Vec<Staged>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(provider) = self.provider.current() else {
            return false;
        };
        // Images go only to a provider that declared it reads them (the caller checked too).
        if !images.is_empty() && !provider.accepts_images() {
            return false;
        }
        let blobs = self
            .agents
            .dir
            .as_deref()
            .filter(|_| self.storage.save_history)
            .map(Blobs::in_root);
        let Some(root) = context.folder.clone() else {
            return false;
        };
        if self.turn_active(session) {
            return false;
        }
        let trusted = self.trust.allows(context);
        let Some(s) = self.session_mut(session) else {
            return false;
        };
        let earlier = s
            .steps()
            .iter()
            .filter_map(|st| st.turn_arc())
            .map(|mut turn| {
                if !trusted && !turn.attachments.is_empty() {
                    std::sync::Arc::make_mut(&mut turn).attachments.clear();
                }
                turn
            })
            .collect();
        let step = s.next_step_id();
        let mut setup = TurnSetup {
            session,
            project: s.project.clone(),
            step,
            text,
            provider,
            model: self.provider.model.clone(),
            effort: self.provider.effective_effort().map(str::to_owned),
            root,
            shell: context.shell.clone(),
            earlier,
            instructions: Vec::new(),
            attachments: Attached {
                images,
                blobs,
            },
            limits: Limits {
                auto: trusted && crate::harness::auto::enabled(),
                ..Limits::default()
            },
        };
        let (tx, rx) = async_channel::bounded(256);
        let (decide, decisions) = mpsc::channel();
        let cancel = Cancel::default().with_budget(setup.limits.wall_clock);
        let thread_cancel = cancel.clone();
        let control = Control::default();
        let thread_control = control.clone();
        let dir = self.agents.dir.clone();
        std::thread::spawn(move || {
            if trusted {
                setup.instructions = instructions(&setup.root, &thread_cancel);
            }
            let (routing, _unused_routes) = delegation::load(dir.as_deref()).routing();
            let mut journal = ChannelJournal { tx: tx.clone() };
            let mut decider = ChannelDecider { rx: decisions };
            // The turn's own loop is the first agent of a tree. If the model never starts
            // another agent this is the same single-agent turn as before.
            let ended = run_root_controlled(
                setup,
                TreeLimits {
                    restricted: !trusted,
                    ..TreeLimits::default()
                },
                routing,
                &thread_control,
                &mut journal,
                &mut decider,
                &thread_cancel,
            )
            .map(|(ended, _totals)| ended);
            let _ = tx.send_blocking(ToOwner::Finished(ended));
        });
        let turn = ActiveTurn {
            step,
            cancel,
            control,
            decide,
            refused: None,
        };
        self.agents.active.insert(session, turn);
        self.pump_agent(session, rx, cx);
        self.ensure_ticker(cx);
        true
    }

    fn pump_agent(
        &mut self,
        session: SessionId,
        rx: async_channel::Receiver<ToOwner>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                let mut batch = vec![first];
                while batch.len() < BATCH {
                    match rx.try_recv() {
                        Ok(msg) => batch.push(msg),
                        Err(_) => break,
                    }
                }
                if this
                    .update(cx, |this, cx| this.deliver_agent(session, batch, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn deliver_agent(&mut self, session: SessionId, batch: Vec<ToOwner>, cx: &mut Context<Self>) {
        let mut status = false;
        for msg in batch {
            match msg {
                ToOwner::Record(event) => status |= self.apply_agent(session, *event),
                ToOwner::Durable(ack) => {
                    self.persist(session, false);
                    match self
                        .agents
                        .active
                        .get(&session)
                        .and_then(|t| t.refused.clone())
                    {
                        Some(reason) => drop(ack.try_send(Err(reason))),
                        None => self.barrier(session, ack),
                    }
                }
                ToOwner::NextStep(ack) => {
                    let id = self.session_mut(session).map_or(0, |s| s.next_step_id());
                    let _ = ack.try_send(id);
                }
                ToOwner::Finished(ended) => {
                    let finished_ok = self.finish_turn(session, ended.err());
                    if finished_ok {
                        if let Some((context, text)) = self.queued.remove(&session) {
                            if self.start_turn(session, &context, text, Vec::new(), cx) {
                                self.timelines.follow(session);
                            }
                        }
                    } else {
                        self.queued.remove(&session);
                    }
                    status = true;
                }
            }
        }
        self.persist(session, status);
        if status {
            cx.emit(WorkEvent::StatusChanged);
        }
        cx.notify();
    }

    /// Applies one of the loop's records. Returns whether the session's status may change.
    fn apply_agent(&mut self, session: SessionId, event: Event) -> bool {
        let ends = matches!(
            event,
            Event::Turn(TurnEvent::Ended { .. }) | Event::CommandExited { .. }
        );
        let opens = matches!(event, Event::CommandStarted { .. });
        let kind = event.kind();
        let refused = self.session_mut(session).map(|s| s.apply(now_ms(), event));
        if let Some(Err(r)) = refused
            && let Some(turn) = self.agents.active.get_mut(&session)
        {
            turn.refused
                .get_or_insert_with(|| format!("the session refused `{kind}` ({r:?})"));
        }
        ends || opens
    }

    /// The loop is gone. If it could not record its own end, the turn is closed here.
    /// Returns `true` when the turn ended cleanly (`Outcome::Completed`).
    fn finish_turn(&mut self, session: SessionId, failure: Option<String>) -> bool {
        let Some(turn) = self.agents.active.remove(&session) else {
            return false;
        };
        let Some(s) = self.session_mut(session) else {
            return false;
        };
        let reason = failure.unwrap_or_else(|| "The agent stopped unexpectedly.".into());
        let unobserved = crate::work::Interruption::Unobserved;
        s.close_turn(now_ms(), turn.step, Outcome::Failed, &reason, unobserved);
        s.steps()
            .iter()
            .find(|st| st.id == turn.step)
            .and_then(|st| st.turn())
            .is_some_and(|t| {
                matches!(
                    t.state(),
                    crate::work::turn::TurnState::Ended(Outcome::Completed)
                )
            })
    }

    /// The user's answer to an approval request of the turn running in `session`.
    pub(super) fn decide(
        &mut self,
        session: SessionId,
        call: u32,
        decision: Decision,
        cx: &mut Context<Self>,
    ) {
        if let Some(turn) = self.agents.active.get(&session) {
            let _ = turn.decide.send((call, decision));
        }
        self.focus_composer = true;
        cx.notify();
    }

    /// Finds the active call currently awaiting approval in `session`, if any.
    /// Returns `(call_id, binding, short_detail)`.
    pub(super) fn pending_approval_in(&self, session: SessionId) -> Option<(u32, String, String)> {
        let turn = self.agents.active.get(&session)?;
        let s = self.session(session)?;
        let step = s.steps().iter().find(|st| st.id == turn.step)?;
        let crate::work::step::StepKind::Turn(data) = &step.kind else {
            return None;
        };
        let call = data.calls.iter().find(|c| {
            matches!(c.state, crate::work::turn::CallState::AwaitingApproval { .. })
        })?;
        let crate::work::turn::CallState::AwaitingApproval { binding } = &call.state else {
            return None;
        };
        let detail = match call.name.as_str() {
            "edit_file" => call
                .input
                .get("path")
                .and_then(|v| v.as_str())
                .map(|p| format!("Edit {p}"))
                .unwrap_or_else(|| "Edit file".into()),
            "run_command" => call
                .input
                .get("command")
                .and_then(|v| v.as_str())
                .map(|c| {
                    let first = c.lines().next().unwrap_or(c).trim();
                    let short: String = first.chars().take(48).collect();
                    if first.chars().count() > 48 {
                        format!("$ {short}…")
                    } else {
                        format!("$ {short}")
                    }
                })
                .unwrap_or_else(|| "Run command".into()),
            other => other.to_string(),
        };
        Some((call.call, binding.clone(), detail))
    }

    /// Work sessions whose active agent turn is currently waiting for user approval.
    /// Returns `(project_id, session_id, session_title, detail)` sorted by `SessionId`.
    pub fn pending_approvals(&self) -> Vec<(usize, SessionId, String, String)> {
        let mut ids: Vec<SessionId> = self.agents.active.keys().copied().collect();
        ids.sort_unstable();
        let mut out = Vec::new();
        for sid in ids {
            let Some((_, _, detail)) = self.pending_approval_in(sid) else {
                continue;
            };
            let Some(session) = self.session(sid) else {
                continue;
            };
            let Some(project) = self.owner(session) else {
                continue;
            };
            out.push((project, sid, session.title(), detail));
        }
        out
    }

    /// Answers the pending approval in the currently visible project's selected session.
    pub(super) fn decide_pending(&mut self, allow: bool, cx: &mut Context<Self>) {
        let Some(project) = self.context.as_ref().map(|c| c.id) else {
            return;
        };
        let Some(sid) = self.selected_session(project) else {
            return;
        };
        let Some((call_id, binding, _)) = self.pending_approval_in(sid) else {
            return;
        };
        let decision = if allow {
            Decision::Allow(binding)
        } else {
            Decision::Decline
        };
        self.decide(sid, call_id, decision, cx);
    }

    /// Stops the turn running in `session`; it ends once its loop has recorded what happened.
    pub(super) fn stop_turn(&mut self, session: SessionId, cx: &mut Context<Self>) {
        self.queued.remove(&session);
        if let Some(turn) = self.agents.active.get(&session) {
            turn.cancel.request();
            let _ = turn.decide.send((0, Decision::Stop));
        }
        cx.notify();
    }

    /// The user stops one sub-agent of the turn running in `session`, and everything it
    /// started. The turn goes on; the agent's end is recorded like any other.
    pub(super) fn stop_agent(&mut self, session: SessionId, agent: u32, cx: &mut Context<Self>) {
        if let Some(turn) = self.agents.active.get(&session) {
            turn.control.cancel_agent(agent);
        }
        cx.notify();
    }

    /// Stops every turn (quitting) and kills the process groups of their running commands.
    /// Their loops record nothing more once the session is interrupted. Returns the sessions.
    pub(super) fn stop_all_turns(&mut self) -> Vec<SessionId> {
        let sessions: Vec<SessionId> = self.agents.active.keys().copied().collect();
        for turn in self.agents.active.values() {
            turn.cancel.request();
        }
        for id in &sessions {
            let Some(s) = self.session(*id) else { continue };
            for step in s
                .steps()
                .iter()
                .filter(|st| st.state.is_running() && st.agent_origin().is_some())
            {
                if let Some(pid) = step.pid {
                    crate::work::process_group::signal(pid, "KILL");
                }
            }
        }
        self.agents.active.clear();
        sessions
    }
}
