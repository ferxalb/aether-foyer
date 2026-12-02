//! Starting, streaming and cancelling commands for the work surface. Every state change goes
//! through `WorkSession::apply` with an event built from what the runtime reported.

use std::time::Duration;

use gpui_kit::Context;

use super::{ProjectContext, WorkEvent, WorkSurface};
use crate::work::environment::Environment;
use crate::work::event::StepId;
use crate::work::runtime::{self, RunMsg};
use crate::work::session::SessionId;
use crate::work::{Event, Origin, now_ms};

/// Messages applied per UI update; the rest wait for the next one, so a flood of output
/// never holds the UI thread for long.
const BATCH: usize = 64;

impl WorkSurface {
    pub(super) fn run_command(
        &mut self,
        session: SessionId,
        context: &ProjectContext,
        line: String,
        cx: &mut Context<Self>,
    ) {
        let env = Environment::local(context.shell.clone(), context.cwd());
        let cwd = env.cwd().display().to_string();
        let environment = env.name().to_string();
        let Some(s) = self.session_mut(session) else {
            return;
        };
        let step = s.next_step_id();
        match runtime::start(&env, &line) {
            Ok((run, rx)) => {
                let pid = run.pid();
                let event = Event::CommandStarted {
                    step,
                    line,
                    cwd,
                    environment,
                    origin: Origin::User,
                    pid,
                };
                // A fresh step id always fits the log.
                let _ = s.apply(now_ms(), event);
                self.runs.insert((session, step), run);
                self.persist(session, false);
                self.pump(session, step, rx, cx);
                self.ensure_ticker(cx);
            }
            Err(error) => {
                let event = Event::CommandSpawnFailed {
                    step,
                    line,
                    cwd,
                    environment,
                    origin: Origin::User,
                    error,
                };
                let _ = s.apply(now_ms(), event);
                self.persist(session, true);
            }
        }
    }

    fn pump(
        &mut self,
        session: SessionId,
        step: StepId,
        rx: async_channel::Receiver<RunMsg>,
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
                let alive = this.update(cx, |this, cx| this.deliver(session, step, batch, cx));
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn deliver(
        &mut self,
        session: SessionId,
        step: StepId,
        batch: Vec<RunMsg>,
        cx: &mut Context<Self>,
    ) {
        let at_bottom = self.log_at_bottom();
        let mut ended = false;
        if let Some(s) = self.session_mut(session) {
            for msg in batch {
                let event = match msg {
                    RunMsg::Output(stream, text) => Event::Output { step, stream, text },
                    RunMsg::Exited(exit) => {
                        ended = true;
                        Event::CommandExited { step, exit }
                    }
                };
                // Rejected only if the step already ended (interrupted at quit): ignore.
                let _ = s.apply(now_ms(), event);
            }
        }
        self.persist(session, ended);
        if ended {
            self.runs.remove(&(session, step));
            cx.emit(WorkEvent::StatusChanged);
        }
        if at_bottom {
            self.log_scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    /// Requests cancellation. The step keeps running until the process really exits.
    pub(super) fn cancel(&mut self, session: SessionId, step: StepId, cx: &mut Context<Self>) {
        let Some(run) = self.runs.get(&(session, step)) else {
            return;
        };
        run.cancel();
        self.focus_composer = true;
        if let Some(s) = self.session_mut(session) {
            let _ = s.apply(now_ms(), Event::CancelRequested { step });
        }
        self.persist(session, false);
        cx.notify();
    }

    /// Cancels the newest running command of the session on screen (keyboard shortcut).
    pub(super) fn cancel_latest(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.context.as_ref().map(|c| c.id) else {
            return;
        };
        let Some(session) = self.current(project) else {
            return;
        };
        let id = session.id;
        if self.turn_active(id) {
            return self.stop_turn(id, cx);
        }
        if let Some(step) = session.running_steps().last() {
            self.cancel(id, step, cx);
        }
    }

    pub(super) fn log_at_bottom(&self) -> bool {
        let offset = self.log_scroll.offset().y;
        let max = self.log_scroll.max_offset().y;
        -offset >= max - gpui_kit::px(8.)
    }

    pub(super) fn ensure_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep = this.update(cx, |this, cx| {
                    cx.notify();
                    let keep = !this.runs.is_empty() || !this.agents.active.is_empty();
                    if !keep {
                        this.ticker = None;
                    }
                    keep
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        }));
    }
}
