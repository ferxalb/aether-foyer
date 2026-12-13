use super::*;

impl Workspace {
    pub(in crate::workspace::root) fn select_session(
        &mut self,
        project: usize,
        session: usize,
        cx: &mut Context<Self>,
    ) {
        self.usage.open = false;
        // In a split, the tab's session takes the focused pane (or its pane takes focus).
        self.show_in_layout(project, session);
        self.work
            .update(cx, |work, _| work.show_terminals(project, true));
        self.active.insert(project, session);
        self.selected = Some(project);
        self.focus_terminal = true;
        self.scroll_tabs = true;
        // Only an exit the user can now see counts as seen.
        if let Some(t) = self.terminals.iter_mut().find(|t| t.id == session) {
            t.exit_seen |= t.view.read(cx).exited().is_some();
        }
        cx.notify();
    }

    /// Jumps to any session of any project (switcher, attention list), leaving Settings.

    pub(in crate::workspace::root) fn focus_session(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(project) = self
            .terminals
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.project)
        else {
            return;
        };
        self.settings = None;
        self.select_session(project, id, cx);
    }

    /// Moves to the next (`+1`) or previous (`-1`) tab of the open project.

    pub(in crate::workspace::root) fn cycle_session(
        &mut self,
        step: isize,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.selected else { return };
        let ids: Vec<usize> = self.project_sessions(project).map(|t| t.id).collect();
        let Some(cur) = self
            .active_session(project)
            .and_then(|a| ids.iter().position(|i| *i == a.id))
        else {
            return;
        };
        let next = (cur as isize + step).rem_euclid(ids.len() as isize) as usize;
        self.select_session(project, ids[next], cx);
    }

    /// Swaps a session with its neighbor inside its project's tab order.

    pub(in crate::workspace::root) fn move_session(
        &mut self,
        id: usize,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self
            .terminals
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.project)
        else {
            return;
        };
        let slots: Vec<usize> = (0..self.terminals.len())
            .filter(|i| self.terminals[*i].project == project)
            .collect();
        let Some(pos) = slots.iter().position(|i| self.terminals[*i].id == id) else {
            return;
        };
        let Some(target) = pos.checked_add_signed(delta).filter(|t| *t < slots.len()) else {
            return;
        };
        self.terminals.swap(slots[pos], slots[target]);
        self.scroll_tabs = true;
        cx.notify();
    }

    pub(in crate::workspace::root) fn move_active_session(
        &mut self,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        if self.settings.is_some() {
            return;
        }
        if let Some(id) = self
            .selected
            .and_then(|p| self.active_session(p))
            .map(|t| t.id)
        {
            self.move_session(id, delta, cx);
        }
    }

    pub(in crate::workspace::root) fn rename_session(
        &mut self,
        id: usize,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        let name = name.trim();
        if let Some(t) = self.terminals.iter_mut().find(|t| t.id == id) {
            t.name = (!name.is_empty()).then(|| name.to_string().into());
            cx.notify();
        }
    }

    // ---- restarting and closing ----------------------------------------

    pub(in crate::workspace::root) fn restart_session(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.terminals.iter().position(|t| t.id == id) else {
            return;
        };
        let plan = self.terminals[i].plan.clone();
        let label = self.terminals[i].view.read(cx).command_label.clone();
        match super::term_launch::spawn_view(&plan, label, window, cx) {
            Ok(view) => {
                let sub = self.subscribe_session(&view, id, window, cx);
                let t = &mut self.terminals[i];
                t.view = view;
                t._sub = sub;
                t.exit_seen = false;
                t.started_ms = agent::now_ms();
                let project = t.project;
                self.select_session(project, id, cx);
            }
            Err(err) => {
                self.agent_notice = Some(err.into());
                cx.notify();
            }
        }
    }

    /// Closes a session, asking first when its process is still running.

    pub(in crate::workspace::root) fn request_close_session(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let live = self
            .terminals
            .iter()
            .find(|t| t.id == id)
            .is_some_and(|t| t.view.read(cx).exited().is_none());
        if live && self.confirm_close {
            self.open_modal(Modal::CloseSession(id), window, cx);
        } else {
            self.close_session(id, window, cx);
        }
    }

    /// Hangs up the process and removes the session, without asking.

    pub(in crate::workspace::root) fn close_session(
        &mut self,
        id: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.terminals.iter().position(|t| t.id == id) else {
            return;
        };
        // Take the session's last status line report before its files go.
        self.poll_usage(cx);
        let closed = self.terminals.remove(i);
        // Dropping the session hangs up its process.
        closed.view.read(cx).core().kill();
        if let (Some(base), Some(launch)) = (self.data_dir(), closed.launch_id.as_deref()) {
            agent::remove_session(&base, launch);
        }
        let was_shown = self.forget_in_layout(closed.project, id);
        if !was_shown && self.active.get(&closed.project) == Some(&id) {
            self.active.remove(&closed.project);
            // Land on the neighbor that took this tab's place.
            let siblings: Vec<usize> = self
                .project_sessions(closed.project)
                .map(|t| t.id)
                .collect();
            if let Some(next) =
                siblings.get(i.saturating_sub(1).min(siblings.len().saturating_sub(1)))
            {
                self.active.insert(closed.project, *next);
            }
        }
        self.focus_terminal = true;
        self.refresh_sessions(cx);
        cx.notify();
    }

    pub(in crate::workspace::root) fn close_active_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.is_some() {
            return;
        }
        if let Some(id) = self
            .selected
            .and_then(|p| self.active_session(p))
            .map(|t| t.id)
        {
            self.request_close_session(id, window, cx);
        }
    }

    /// Asks before removing a project that still has running processes (even when the general
    /// "confirm before removing" setting is off); otherwise follows that setting.

    pub(in crate::workspace::root) fn request_remove_project(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.confirm_remove || self.live_sessions(id, cx) > 0 {
            self.open_modal(Modal::Remove(id), window, cx);
        } else {
            self.remove_project(id, cx);
        }
    }

    /// Hangs up every process and removes their hook logs (project removal, app quit).

    pub(in crate::workspace::root) fn drop_sessions_of(
        &mut self,
        project: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.poll_usage(cx);
        let base = self.data_dir();
        self.terminals.retain(|t| {
            if project.is_some_and(|p| p != t.project) {
                return true;
            }
            t.view.read(cx).core().kill();
            if let (Some(base), Some(launch)) = (&base, t.launch_id.as_deref()) {
                agent::remove_session(base, launch);
            }
            false
        });
        match project {
            Some(p) => {
                self.active.remove(&p);
                self.layouts.remove(&p);
            }
            None => self.layouts.clear(),
        }
        self.refresh_sessions(cx);
        cx.notify();
    }

    pub(in crate::workspace::root) fn redetect_agents(&mut self, cx: &mut Context<Self>) {
        // The scan walks every PATH entry; keep it off the UI thread.
        self.search_agents(true, cx);
    }

    // ---- tracking ------------------------------------------------------
}
