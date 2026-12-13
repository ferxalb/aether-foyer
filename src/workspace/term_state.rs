use super::*;

impl Workspace {
    pub(in crate::workspace::root) fn data_dir(&self) -> Option<PathBuf> {
        self.config_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
    }

    /// Whether `kind` can be launched for a project with (or without) a folder. A shell falls
    /// back to the home folder; agents need a project folder to work in.

    pub(in crate::workspace::root) fn launch_ok(&self, kind: AgentKind, has_path: bool) -> bool {
        self.agents.available(kind)
            && (has_path || matches!(kind, AgentKind::Shell | AgentKind::Custom))
    }

    pub(in crate::workspace::root) fn observed_for(&self, launch_id: &str) -> Option<&Session> {
        self.observed.iter().find(|s| s.launch.id == launch_id)
    }

    /// Provider-reported data for a session, only once a hook has actually reported.

    pub(in crate::workspace::root) fn reported(&self, t: &TermSession) -> Option<&agent::Observed> {
        t.launch_id
            .as_deref()
            .and_then(|l| self.observed_for(l))
            .map(|s| &s.observed)
            .filter(|o| o.last_ms.is_some())
    }

    #[cfg(test)]

    pub(in crate::workspace::root) fn project_needs_input(&self, id: usize) -> bool {
        self.terminals.iter().filter(|t| t.project == id).any(|t| {
            t.launch_id
                .as_deref()
                .and_then(|l| self.observed_for(l))
                .is_some_and(|s| s.observed.activity == Activity::NeedsInput)
        })
    }

    pub(in crate::workspace::root) fn project_sessions(
        &self,
        project: usize,
    ) -> impl Iterator<Item = &TermSession> {
        self.terminals.iter().filter(move |t| t.project == project)
    }

    /// Sessions of `project` whose process is still running.

    pub(in crate::workspace::root) fn live_sessions(
        &self,
        project: usize,
        cx: &gpui_kit::App,
    ) -> usize {
        self.project_sessions(project)
            .filter(|t| t.view.read(cx).exited().is_none())
            .count()
    }

    pub(in crate::workspace::root) fn live_total(&self, cx: &gpui_kit::App) -> usize {
        self.terminals
            .iter()
            .filter(|t| t.view.read(cx).exited().is_none())
            .count()
            + self.work.read(cx).running_count()
    }

    /// Quits at once, or asks first while any process is still running.

    pub(in crate::workspace::root) fn request_quit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.live_total(cx) == 0 {
            self.quit_now = true;
            cx.quit();
        } else {
            self.open_modal(Modal::Quit, window, cx);
        }
    }

    /// The session shown for `project`: the remembered one, else the first.

    pub(in crate::workspace::root) fn active_session(
        &self,
        project: usize,
    ) -> Option<&TermSession> {
        self.active
            .get(&project)
            .and_then(|id| {
                self.terminals
                    .iter()
                    .find(|t| t.id == *id && t.project == project)
            })
            .or_else(|| self.project_sessions(project).next())
    }

    /// The terminal currently on screen, if any.

    pub(in crate::workspace::root) fn visible_terminal(
        &self,
        cx: &gpui_kit::App,
    ) -> Option<Entity<TerminalView>> {
        if self.settings.is_some() || self.usage.open || self.work_visible(cx) {
            return None;
        }
        self.active_session(self.selected?).map(|t| t.view.clone())
    }

    pub(in crate::workspace::root) fn shell_name(&self) -> String {
        self.shell
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "shell".into())
    }

    /// Tab title: the user's name, else the terminal's own title, else what was started.

    pub(in crate::workspace::root) fn session_label(
        &self,
        t: &TermSession,
        cx: &gpui_kit::App,
    ) -> SharedString {
        if let Some(name) = &t.name {
            return name.clone();
        }
        if let Some(title) = t.view.read(cx).title() {
            return title.to_string().into();
        }
        match t.kind {
            AgentKind::Custom => t.command.clone(),
            k => k.label().into(),
        }
    }

    // ---- launching -----------------------------------------------------
}
