//! Which sessions belong to which project, which one is shown, and creating, deleting and
//! closing them. A session is bound to a project by its stable uid; if no project has that uid
//! (an older build rewrote the configuration, or the project was removed and added again), an
//! unambiguous folder match binds it. Sessions that match nothing stay in memory and on disk,
//! unchanged, until a matching project exists again.

use gpui_kit::Context;

use super::{Inspect, KnownProject, WorkEvent, WorkSurface};
use crate::work::ids::{ProjectUid, SessionId};
use crate::work::session::ProjectRef;
use crate::work::{SessionStatus, WorkSession, now_ms};

impl WorkSurface {
    fn known(&self, project: usize) -> Option<&KnownProject> {
        self.projects.iter().find(|p| p.id == project)
    }

    pub(super) fn uid_of(&self, project: usize) -> Option<ProjectUid> {
        self.known(project).map(|p| p.uid.clone())
    }

    /// The project (workspace id) a session belongs to now, if any.
    pub(super) fn owner(&self, session: &WorkSession) -> Option<usize> {
        if let Some(p) = self.projects.iter().find(|p| p.uid == session.project.uid) {
            return Some(p.id);
        }
        let path = session.project.path.as_deref()?;
        let mut matches = self.projects.iter().filter(|p| {
            p.path
                .as_deref()
                .is_some_and(|q| q.to_string_lossy() == path)
        });
        match (matches.next(), matches.next()) {
            (Some(only), None) => Some(only.id),
            _ => None,
        }
    }

    pub(super) fn session(&self, id: SessionId) -> Option<&WorkSession> {
        self.sessions.iter().find(|s| s.id == id)
    }

    pub(super) fn session_mut(&mut self, id: SessionId) -> Option<&mut WorkSession> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    /// The project's sessions with at least one step, most recently active first.
    pub fn listed(&self, project: usize) -> Vec<(SessionId, String, SessionStatus)> {
        self.listed_sessions(project, false)
    }

    pub fn listed_archived(&self, project: usize) -> Vec<(SessionId, String, SessionStatus)> {
        self.listed_sessions(project, true)
    }

    fn listed_sessions(
        &self,
        project: usize,
        archived: bool,
    ) -> Vec<(SessionId, String, SessionStatus)> {
        let mut sessions: Vec<&WorkSession> = self
            .sessions
            .iter()
            .filter(|s| {
                !s.steps().is_empty()
                    && self.owner(s) == Some(project)
                    && self.is_archived(s.id) == archived
            })
            .collect();
        sessions.sort_by_key(|s| std::cmp::Reverse((s.updated_ms(), s.created_ms)));
        sessions
            .into_iter()
            .map(|s| (s.id, s.title(), s.status()))
            .collect()
    }

    pub fn is_archived(&self, id: SessionId) -> bool {
        self.archived.contains(&id)
    }

    pub(super) fn toggle_archive(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if self.has_running(id) || self.session(id).is_none() {
            return;
        }
        if !self.archived.remove(&id) {
            self.archived.insert(id);
            if self.selected.values().any(|selected| *selected == id) {
                self.selected.retain(|_, selected| *selected != id);
                self.confirm_delete = None;
                self.inspecting = None;
                self.recall = None;
            }
        }
        self.save_selection();
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }

    pub fn request_delete_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if self.session(id).is_some() && !self.has_running(id) {
            self.confirm_delete = Some(id);
            cx.notify();
        }
    }

    pub fn selected_session(&self, project: usize) -> Option<SessionId> {
        let uid = self.uid_of(project)?;
        self.selected.get(&uid).copied()
    }

    pub(super) fn current(&self, project: usize) -> Option<&WorkSession> {
        let id = self.selected_session(project)?;
        self.session(id).filter(|s| self.owner(s) == Some(project))
    }

    pub fn select(&mut self, project: usize, id: SessionId, cx: &mut Context<Self>) {
        let Some(uid) = self.uid_of(project) else {
            return;
        };
        self.selected.insert(uid, id);
        self.show_terminals(project, false);
        self.inspecting = None;
        self.recall = None;
        self.confirm_delete = None;
        // A session seen recently opens where the reader left it; others open at the end.
        self.save_selection();
        cx.notify();
    }

    /// Starts a fresh session for the project, unless the current one is still empty (then
    /// it only changes whether that one is saved). Temporary sessions are never written to disk.
    pub fn new_session(&mut self, project: usize, temporary: bool, cx: &mut Context<Self>) {
        let persistent = !temporary && self.storage.saves_new();
        match self
            .current(project)
            .filter(|s| s.steps().is_empty())
            .map(|s| s.id)
        {
            Some(empty) => {
                if let Some(s) = self.session_mut(empty) {
                    s.persistent = persistent;
                }
            }
            None => {
                self.create_session(project, persistent);
            }
        }
        self.show_terminals(project, false);
        self.inspecting = None;
        self.recall = None;
        self.confirm_delete = None;
        self.focus_composer = true;
        cx.notify();
    }

    fn create_session(&mut self, project: usize, persistent: bool) -> Option<SessionId> {
        let known = self.known(project)?.clone();
        let id = SessionId::fresh(|id| self.session(id).is_some() || self.storage.is_reserved(id));
        let reference = ProjectRef {
            uid: known.uid.clone(),
            name: known.name.to_string(),
            path: known
                .path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
        };
        let mut session = WorkSession::new(id, reference, now_ms());
        session.persistent = persistent;
        self.sessions.push(session);
        self.selected.insert(known.uid, id);
        Some(id)
    }

    /// The selected session of the project, created on first use.
    pub(super) fn ensure_session(&mut self, project: usize) -> Option<SessionId> {
        if let Some(session) = self.current(project) {
            return Some(session.id);
        }
        let persistent = self.storage.saves_new();
        self.create_session(project, persistent)
    }

    /// Removes a session that has no running command. A saved session's file is deleted
    /// from disk; there is no undo.
    pub fn delete_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if self.has_running(id) {
            return;
        }
        let Some(session) = self.session(id) else {
            return;
        };
        let on_disk = session.persistent;
        self.sessions.retain(|s| s.id != id);
        self.archived.remove(&id);
        self.selected.retain(|_, s| *s != id);
        self.expanded.retain(|(s, _)| *s != id);
        self.timelines.forget(id);
        self.confirm_delete = None;
        self.recall = None;
        if matches!(self.inspecting, Some(Inspect::Output(s, _)) if s == id) {
            self.inspecting = None;
        }
        if on_disk {
            self.forget_on_disk(id);
        }
        self.save_selection();
        self.focus_composer = true;
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }

    /// A removed project's commands are cancelled; its history is kept (see the module docs).
    pub fn release_project(&mut self, project: usize, cx: &mut Context<Self>) {
        let running: Vec<_> = self
            .runs
            .keys()
            .copied()
            .filter(|(s, _)| self.session(*s).and_then(|s| self.owner(s)) == Some(project))
            .collect();
        for (session, step) in running {
            self.cancel(session, step, cx);
        }
        self.terminal_view.remove(&project);
        self.forget_draft(project);
    }

    /// Demo fixtures: fills the current session of the project on screen (demo mode never saves).
    pub fn fill_fixture(&mut self, fill: impl FnOnce(&mut WorkSession), cx: &mut Context<Self>) {
        let Some(project) = self.context.as_ref().map(|c| c.id) else {
            return;
        };
        if let Some(id) = self.ensure_session(project)
            && let Some(s) = self.session_mut(id)
        {
            fill(s);
        }
        cx.emit(WorkEvent::StatusChanged);
        cx.notify();
    }
}
