use super::*;

impl Workspace {
    pub(in crate::workspace::root) fn pane_project(&self) -> Option<usize> {
        self.selected.filter(|_| self.settings.is_none())
    }

    /// Sessions of `project` that are on screen right now.

    pub(in crate::workspace::root) fn visible_sessions(&self, project: usize) -> Vec<usize> {
        match self.layouts.get(&project) {
            Some(l) if l.zoomed => vec![l.focused_session()],
            Some(l) => l.sessions(),
            None => self
                .active_session(project)
                .map(|t| t.id)
                .into_iter()
                .collect(),
        }
    }

    pub(in crate::workspace::root) fn has_session(&self, id: usize) -> bool {
        self.terminals.iter().any(|t| t.id == id)
    }

    /// The focused pane changed: the active session follows, and the keyboard goes there.

    pub(in crate::workspace::root) fn pane_changed(
        &mut self,
        project: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(l) = self.layouts.get(&project) {
            self.active.insert(project, l.focused_session());
        }
        self.focus_terminal = true;
        self.scroll_tabs = true;
        cx.notify();
    }

    // ---- structure -------------------------------------------------------

    /// Splits the focused pane and starts a new shell in the new one.

    pub(in crate::workspace::root) fn split_new(
        &mut self,
        axis: Axis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.split_launch(axis, AgentKind::Shell, window, cx);
    }

    /// Splits the focused pane and starts a new session of `kind` (shell or agent) in it.

    pub(in crate::workspace::root) fn split_launch(
        &mut self,
        axis: Axis,
        kind: AgentKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.pane_project() else {
            return;
        };
        if self.active_session(project).is_none() {
            return;
        }
        self.pending_split = Some(axis);
        self.launch_agent(kind, project, window, cx);
        // A launch that failed leaves nothing to place.
        self.pending_split = None;
    }

    /// Shows `session` in a new pane next to the focused one. A session that is already in
    /// another pane moves there; either way its process is untouched.

    pub(in crate::workspace::root) fn split_with(
        &mut self,
        project: usize,
        axis: Axis,
        session: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.active_session(project).map(|t| t.id) else {
            return;
        };
        if current == session || !self.has_session(session) {
            return;
        }
        let layout = self
            .layouts
            .entry(project)
            .or_insert_with(|| Panes::single(current));
        layout.remove_session(session);
        layout.split(axis, session);
        self.selected = Some(project);
        self.settings = None;
        self.pane_changed(project, cx);
    }

    /// Takes the focused session out of view without touching its process; it stays a tab.

    pub(in crate::workspace::root) fn close_pane(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else {
            return;
        };
        let Some(layout) = self.layouts.get_mut(&project) else {
            return;
        };
        let session = layout.focused_session();
        if layout.remove_session(session) {
            self.collapse_if_single(project);
            self.pane_changed(project, cx);
        }
    }

    pub(in crate::workspace::root) fn collapse_if_single(&mut self, project: usize) {
        if let Some(l) = self.layouts.get(&project) {
            if l.len() == 1 {
                let only = l.focused_session();
                self.layouts.remove(&project);
                self.active.insert(project, only);
            }
        }
    }

    /// Called by `close_session`: removes the session from its project's panes. Returns whether
    /// it was shown, in which case the active session has already been moved to a neighbor.

    pub(in crate::workspace::root) fn forget_in_layout(
        &mut self,
        project: usize,
        session: usize,
    ) -> bool {
        let Some(layout) = self.layouts.get_mut(&project) else {
            return false;
        };
        if layout.pane_of(session).is_none() {
            return false;
        }
        if !layout.remove_session(session) {
            self.layouts.remove(&project);
            return false;
        }
        self.collapse_if_single(project);
        if let Some(l) = self.layouts.get(&project) {
            self.active.insert(project, l.focused_session());
        }
        true
    }

    /// Makes `session` the one shown in the focused pane, or focuses the pane that has it.

    pub(in crate::workspace::root) fn show_in_layout(&mut self, project: usize, session: usize) {
        let Some(l) = self.layouts.get_mut(&project) else {
            return;
        };
        match l.pane_of(session) {
            Some(pane) => {
                l.focus_pane(pane);
            }
            None => {
                let pane = l.focus;
                l.set_session(pane, session);
            }
        }
    }

    /// A terminal took the keyboard (a click): its pane becomes the focused one.

    pub(in crate::workspace::root) fn terminal_focused(
        &mut self,
        session: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self
            .terminals
            .iter()
            .find(|t| t.id == session)
            .map(|t| t.project)
        else {
            return;
        };
        let Some(layout) = self.layouts.get_mut(&project) else {
            return;
        };
        if let Some(pane) = layout.pane_of(session).filter(|p| *p != layout.focus) {
            layout.focus_pane(pane);
            self.active.insert(project, session);
            self.scroll_tabs = true;
            cx.notify();
        }
    }

    // ---- navigation ------------------------------------------------------

    pub(in crate::workspace::root) fn focus_dir(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else {
            return;
        };
        let Some(layout) = self.layouts.get_mut(&project) else {
            return;
        };
        if let Some(pane) = layout.neighbor(dir) {
            layout.focus_pane(pane);
            layout.zoomed = false;
            self.pane_changed(project, cx);
        }
    }

    pub(in crate::workspace::root) fn cycle_pane(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else {
            return;
        };
        let Some(layout) = self.layouts.get_mut(&project) else {
            return;
        };
        let next = layout.cycle(step);
        layout.focus_pane(next);
        self.pane_changed(project, cx);
    }

    /// Moves the focused session into the neighboring pane, swapping places with what is there.
    /// Focus goes with the session; no process restarts.

    pub(in crate::workspace::root) fn move_pane(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else {
            return;
        };
        let Some(layout) = self.layouts.get_mut(&project) else {
            return;
        };
        if let Some(other) = layout.neighbor(dir) {
            let mine = layout.focus;
            layout.swap(mine, other);
            layout.focus_pane(other);
            self.pane_changed(project, cx);
        }
    }

    pub(in crate::workspace::root) fn resize_pane(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else {
            return;
        };
        if self
            .layouts
            .get_mut(&project)
            .is_some_and(|l| !l.zoomed && l.resize(dir))
        {
            cx.notify();
        }
    }

    pub(in crate::workspace::root) fn toggle_zoom(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else {
            return;
        };
        if let Some(l) = self.layouts.get_mut(&project) {
            l.toggle_zoom();
            self.pane_changed(project, cx);
        }
    }

    pub(in crate::workspace::root) fn set_split_ratio(
        &mut self,
        project: usize,
        split: usize,
        first: Pixels,
        total: f32,
        cx: &mut Context<Self>,
    ) {
        if let Some(l) = self.layouts.get_mut(&project) {
            l.set_ratio(split, f32::from(first) / total.max(1.));
            cx.notify();
        }
    }

    /// Opens find in the focused terminal.

    pub(in crate::workspace::root) fn find_in_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.visible_terminal(cx) {
            view.update(cx, |v, cx| v.open_find(window, cx));
        }
    }

    // ---- menu ------------------------------------------------------------
}
