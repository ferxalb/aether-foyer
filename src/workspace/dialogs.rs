use super::*;

impl Workspace {
    pub(super) fn open_modal(&mut self, modal: Modal, window: &mut Window, cx: &mut Context<Self>) {
        let initial = match &modal {
            Modal::Rename(id) => self
                .project(*id)
                .map(|p| p.name.clone())
                .unwrap_or_default(),
            Modal::RenameSession(id) => self
                .terminals
                .iter()
                .find(|t| t.id == *id)
                .map(|t| self.session_label(t, cx))
                .unwrap_or_default(),
            _ => SharedString::default(),
        };
        let placeholder = match &modal {
            Modal::RenameSession(_) => "Session name",
            Modal::Command(_) => "Command, e.g. npm run dev",
            _ => "Project name",
        };
        self.name_input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx)
        });
        self.pending_folder = None;
        self.name_input
            .update(cx, |input, cx| input.set_value(initial, window, cx));
        self.modal = modal.clone();
        self.modal_handle.open(window, cx);
        self.focus_modal_field = !matches!(
            modal,
            Modal::Remove(_) | Modal::CloseSession(_) | Modal::Quit | Modal::RestoreWorkspace(_)
        );
        cx.notify();
    }

    pub(super) fn submit_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.modal_handle.is_open() {
            return;
        }
        let typed = self.name_input.read(cx).value().trim().to_string();
        match self.modal.clone() {
            Modal::Create => {
                let folder = self.pending_folder.take();
                let name = if typed.is_empty() {
                    folder
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                } else {
                    typed
                };
                if name.is_empty() {
                    return;
                }
                self.add_project(name.into(), folder, cx);
            }
            Modal::Rename(id) => {
                if typed.is_empty() {
                    return;
                }
                if let Some(p) = self.projects.iter_mut().find(|p| p.id == id) {
                    p.name = typed.into();
                }
            }
            Modal::Remove(id) => self.remove_project(id, cx),
            Modal::RestoreWorkspace(id) => self.restore_workspace(id, window, cx),
            Modal::RenameSession(id) => self.rename_session(id, &typed, cx),
            Modal::CloseSession(id) => self.close_session(id, window, cx),
            Modal::Quit => {
                self.quit_now = true;
                cx.quit();
                return;
            }
            Modal::Command(project) => {
                if typed.is_empty() {
                    return;
                }
                self.launch_command(&typed, project, window, cx);
            }
        }
        self.modal_handle.close(window, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn choose_folder(&mut self, open_as_project: bool, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    this.update(cx, |t, cx| {
                        if open_as_project {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| "Project".into());
                            t.add_project(name.into(), Some(path), cx);
                        } else {
                            t.pending_folder = Some(path);
                            cx.notify();
                        }
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    pub(super) fn modal_texts(&self, cx: &App) -> (&'static str, SharedString, &'static str, bool) {
        match &self.modal {
            Modal::Create => ("New project", "Name your project, or pick a folder to open.".into(), "Create", false),
            Modal::Rename(_) => ("Rename project", "Choose a new name for this project.".into(), "Rename", false),
            Modal::Remove(id) => {
                let name = self.project(*id).map(|p| p.name.clone()).unwrap_or_default();
                let live = self.live_sessions(*id, cx);
                let mut text = format!("“{name}” will be removed from the sidebar. Files on disk are not touched, and its saved work history stays on this computer: it returns if you add the same folder again.");
                if live > 0 {
                    let what = if live == 1 { "session is" } else { "sessions are" };
                    text.push_str(&format!(" {live} running {what} still running and will be terminated."));
                }
                ("Remove project", text.into(), "Remove", true)
            }
            Modal::RenameSession(_) => {
                ("Rename session", "Leave it empty to use the automatic name.".into(), "Rename", false)
            }
            Modal::CloseSession(id) => {
                let name = self.terminals.iter().find(|t| t.id == *id).map(|t| self.session_label(t, cx)).unwrap_or_default();
                (
                    "Terminate session",
                    format!("“{name}” is still running. Closing it ends its process, and anything unsaved in it is lost.").into(),
                    "Terminate",
                    true,
                )
            }
            Modal::Quit => {
                let live = self.live_total(cx);
                let what = if live == 1 { "session is" } else { "sessions are" };
                (
                    "Quit AETHER Foyer",
                    format!("{live} {what} still running. Quitting ends their processes, and anything unsaved in them is lost.").into(),
                    "Quit",
                    true,
                )
            }
            Modal::RestoreWorkspace(id) => {
                let commands = self.saved_workspaces.get(id)
                    .and_then(|s| s["tabs"].as_array())
                    .map(|tabs| tabs.iter().filter_map(|t| t["command"].as_str()).collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default();
                ("Restore workspace", format!("Starts fresh processes in the project folder and restores tab names and split layout. Previous terminal output and agent conversations are not restored.\n\nCommands to start:\n{commands}").into(), "Restore", false)
            }
            Modal::Command(_) => (
                "Run a command",
                "Runs through your login shell in the project's folder, and is remembered in the New session menu.".into(),
                "Run",
                false,
            ),
        }
    }
}
