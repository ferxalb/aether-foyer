//! Saving and restoring work sessions. Disk work happens off the UI thread: loading runs on
//! the background executor and writing on the store's own thread (`crate::work::store`).
//!
//! Every change goes through `WorkSession::apply`; afterwards [`WorkSurface::persist`] hands the
//! session's unsaved records to the writer. Temporary sessions are never handed over.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui_kit::Context;

use super::{WorkEvent, WorkSurface};
use crate::work::event::Interruption;
use crate::work::ids::SessionId;
use crate::work::store::{self, Op, State, StorePaths, WriteFailure, Writer};
use crate::work::{codec, now_ms};

/// How long quitting waits for queued writes.
const QUIT_FLUSH: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Storage {
    writer: Option<Writer>,
    /// Whether new sessions are saved (Settings). Off: new sessions are temporary.
    pub save_history: bool,
    /// Saved sessions that can no longer be written, with the reason.
    pub failed: HashMap<SessionId, String>,
    /// A store-wide problem worth stating (unreadable files, the state file).
    pub notice: Option<String>,
    /// Restoring has finished (or there is nothing to restore).
    pub loaded: bool,
    /// "Delete all work history" was clicked once and waits for the second click.
    pub delete_all_armed: bool,
    /// Ids of files found on disk, including unreadable ones: never given to a new session.
    reserved: HashSet<SessionId>,
    last_state: Option<String>,
    /// Masking context between the output chunks of each running step.
    carry: super::persist_carry::Carries,
}

impl Storage {
    pub fn saves_new(&self) -> bool {
        self.writer.is_some() && self.save_history
    }

    pub fn is_reserved(&self, id: SessionId) -> bool {
        self.reserved.contains(&id)
    }

    pub fn enabled(&self) -> bool {
        self.writer.is_some()
    }
}

impl WorkSurface {
    /// Starts saving to `paths` (none: nothing is saved, as in demo mode) and restores what is
    /// there in the background.
    pub fn attach_store(&mut self, paths: Option<StorePaths>, save: bool, cx: &mut Context<Self>) {
        self.storage.save_history = save;
        let Some(paths) = paths else {
            self.storage.loaded = true;
            return;
        };
        self.attach_provider_prefs(Some(paths.root.clone()), cx);
        let (writer, failures) = Writer::spawn(paths.clone());
        self.storage.writer = Some(writer);
        cx.spawn(async move |this, cx| {
            while let Ok(failure) = failures.recv().await {
                if this
                    .update(cx, |this, cx| this.write_failed(failure, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let task = cx
            .background_executor()
            .spawn(async move { store::load(&paths, now_ms()) });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            this.update(cx, |this, cx| this.install(loaded, cx)).ok();
        })
        .detach();
    }

    /// Waits for queued writes (tests read the files right after).
    #[cfg(test)]
    pub fn flush_history(&self) {
        if let Some(writer) = &self.storage.writer {
            assert!(writer.flush(Duration::from_secs(10)));
        }
    }

    #[cfg(test)]
    pub fn history_loaded(&self) -> bool {
        self.storage.loaded
    }

    fn install(&mut self, loaded: store::Loaded, cx: &mut Context<Self>) {
        self.storage
            .reserved
            .extend(loaded.sessions.iter().map(|s| s.id));
        let unreadable = loaded.unreadable.len();
        for path in &loaded.unreadable {
            let id = path
                .file_stem()
                .and_then(|n| n.to_str())
                .and_then(SessionId::parse);
            self.storage.reserved.extend(id);
        }
        if unreadable > 0 {
            self.storage.notice = Some(format!(
                "{unreadable} saved session file(s) could not be read. They were left unchanged."
            ));
        }
        if loaded.unmasked > 0 && self.storage.notice.is_none() {
            self.storage.notice = Some(format!(
                "{} saved session(s) were written before secrets were masked and may contain them. They were left unchanged; Settings › General › Delete all removes them.",
                loaded.unmasked
            ));
        }
        let recovered: Vec<SessionId> = loaded
            .sessions
            .iter()
            .filter(|s| !s.unsaved().is_empty())
            .map(|s| s.id)
            .collect();
        for session in loaded.sessions {
            if self.session(session.id).is_none() {
                self.sessions.push(session);
            }
        }
        self.storage.last_state = Some(loaded.state.encode());
        self.archived.extend(loaded.state.archived);
        for (project, session) in loaded.state.selected {
            let current_empty = self
                .selected
                .get(&project)
                .and_then(|id| self.session(*id))
                .is_none_or(|s| s.steps().is_empty());
            if current_empty && self.session(session).is_some() {
                self.selected.insert(project, session);
            }
        }
        for id in recovered {
            self.persist(id, true);
        }
        self.storage.loaded = true;
        self.save_selection();
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }

    fn write_failed(&mut self, failure: WriteFailure, cx: &mut Context<Self>) {
        match failure.session {
            Some(id) => {
                self.storage.failed.insert(id, failure.message);
            }
            None => self.storage.notice = Some(format!("Work history: {}", failure.message)),
        }
        cx.notify();
    }

    /// Hands the session's new records to the writer. `sync` asks for them to reach the disk
    /// (used when a step ends).
    pub(super) fn persist(&mut self, id: SessionId, sync: bool) {
        let failed = self.storage.failed.contains_key(&id);
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return;
        };
        let Some(writer) = self
            .storage
            .writer
            .as_ref()
            .filter(|_| session.persistent && !failed)
        else {
            session.mark_saved();
            return;
        };
        let lines: Vec<String> = session
            .unsaved()
            .iter()
            .map(|r| self.storage.carry.line(id, r))
            .collect();
        if lines.is_empty() {
            return;
        }
        writer.send(Op::Append {
            header: session.header(),
            lines,
            sync,
        });
        session.mark_saved();
    }

    /// Answers `done` once the session's records handed to the writer so far are on the
    /// storage device. A temporary session (nothing is stored) is answered at once; a session
    /// that can no longer be saved is answered with the reason.
    pub(super) fn barrier(
        &mut self,
        id: SessionId,
        done: async_channel::Sender<Result<(), String>>,
    ) {
        if let Some(error) = self.storage.failed.get(&id) {
            let _ = done.try_send(Err(error.clone()));
            return;
        }
        let persistent = self.sessions.iter().any(|s| s.id == id && s.persistent);
        match self.storage.writer.as_ref().filter(|_| persistent) {
            Some(writer) => writer.send(Op::Barrier { session: id, done }),
            None => drop(done.try_send(Ok(()))),
        }
    }

    /// Saves archived sessions and which saved session each project shows.
    pub(super) fn save_selection(&mut self) {
        let Some(writer) = self.storage.writer.as_ref().filter(|_| self.storage.loaded) else {
            return;
        };
        let mut state = State::default();
        state
            .archived
            .extend(self.archived.iter().copied().filter(|id| {
                self.session(*id)
                    .map_or_else(|| self.storage.is_reserved(*id), |s| s.persistent)
            }));
        for (project, id) in &self.selected {
            if self
                .sessions
                .iter()
                .any(|s| s.id == *id && s.persistent && !s.steps().is_empty())
            {
                state.selected.insert(project.clone(), *id);
            }
        }
        let json = state.encode();
        if self.storage.last_state.as_ref() != Some(&json) {
            writer.send(Op::State(json.clone()));
            self.storage.last_state = Some(json);
        }
    }

    pub(super) fn forget_on_disk(&mut self, id: SessionId) {
        self.storage.failed.remove(&id);
        if let Some(writer) = &self.storage.writer {
            writer.send(Op::Delete(id));
        }
    }

    /// Deletes every saved session (Settings). Running commands and temporary sessions stay.
    pub fn delete_all_history(&mut self, cx: &mut Context<Self>) {
        let Some(writer) = &self.storage.writer else {
            return;
        };
        writer.send(Op::DeleteAll);
        let keep: HashSet<SessionId> = self.runs.keys().map(|(s, _)| *s).collect();
        self.sessions
            .retain(|s| !s.persistent || keep.contains(&s.id));
        for session in self.sessions.iter_mut().filter(|s| s.persistent) {
            // Still running: it continues, now unsaved, since its file is gone.
            session.persistent = false;
        }
        let ids: HashSet<SessionId> = self.sessions.iter().map(|s| s.id).collect();
        self.selected.retain(|_, id| ids.contains(id));
        self.archived.retain(|id| ids.contains(id));
        self.storage.failed.clear();
        self.storage.last_state = None;
        self.inspecting = None;
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }

    /// Settings: the first click arms deletion, the second deletes. Returns whether it deleted.
    pub fn delete_all_clicked(&mut self, cx: &mut Context<Self>) -> bool {
        let armed = self.storage.delete_all_armed;
        self.storage.delete_all_armed = !armed;
        if armed {
            self.delete_all_history(cx);
            return true;
        }
        cx.notify();
        false
    }

    pub fn delete_all_armed(&self) -> bool {
        self.storage.delete_all_armed
    }

    pub fn saved_session_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|s| s.persistent && !s.steps().is_empty())
            .count()
    }

    pub fn set_save_history(&mut self, save: bool, cx: &mut Context<Self>) {
        self.storage.save_history = save;
        cx.notify();
    }

    /// Quitting: running commands are killed with their process group (dropping a run does
    /// that) and recorded as interrupted, then queued writes are flushed (bounded wait).
    /// Agent turns are stopped and their running commands killed with their process group
    /// (pids observed in this run, never read back from history).
    pub fn shutdown(&mut self) {
        let mut interrupted: HashSet<SessionId> =
            self.runs.drain().map(|((s, _), _run)| s).collect();
        interrupted.extend(self.stop_all_turns());
        let now = now_ms();
        for id in interrupted {
            if let Some(session) = self.session_mut(id) {
                session.interrupt_running(now, Interruption::Quit);
            }
            self.persist(id, true);
        }
        if let Some(writer) = &self.storage.writer {
            writer.flush(QUIT_FLUSH);
        }
    }
}
