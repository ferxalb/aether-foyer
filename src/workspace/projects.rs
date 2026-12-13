use super::*;

impl Workspace {
    pub(super) fn push_project(
        &mut self,
        name: SharedString,
        path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let menu = self.build_menu(id, path.is_some(), cx);
        self.projects.push(Project {
            id,
            uid: crate::work::ids::ProjectUid::fresh(),
            name,
            path,
            menu,
        });
        id
    }

    pub(super) fn add_project(
        &mut self,
        name: SharedString,
        path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let id = self.push_project(name, path, cx);
        self.entering_project = Some(id);
        self.selected = Some(id);
        self.complete_onboarding();
        cx.notify();
    }

    pub(super) fn snapshot(&self) -> Config {
        Config {
            workspaces: self
                .projects
                .iter()
                .map(|p| self.workspace_snapshot(p.id))
                .collect(),
            projects: self
                .projects
                .iter()
                .map(|p| (p.name.to_string(), p.path.clone()))
                .collect(),
            project_uids: self
                .projects
                .iter()
                .map(|p| Some(p.uid.to_string()))
                .collect(),
            selected: self
                .selected
                .and_then(|id| self.projects.iter().position(|p| p.id == id)),
            appearance: match self.appearance {
                Appearance::Dark => "dark",
                Appearance::Light => "light",
                Appearance::System => "system",
            }
            .into(),
            confirm_remove: self.confirm_remove,
            show_paths: self.show_paths,
            track_claude: self.track_claude,
            usage_claude: self.usage.claude,
            usage_codex: self.usage.codex,
            usage_bridge: self.usage.bridge,
            confirm_close: self.confirm_close,
            inspector_open: self.inspector_open,
            commands: self.commands.clone(),
            remember_commands: self.remember_commands,
            save_work_history: self.save_work_history,
            work_sandbox: crate::work::sandbox::enabled(),
            work_network: crate::work::sandbox::network(),
            work_auto: crate::harness::auto::enabled(),
            update_check: self.updates.auto,
            update_rc: self.updates.rc,
            onboarding: self.welcome.status,
            dither: crate::dither::enabled(),
            dither_pattern: crate::dither::pattern().key().into(),
            sidebar_open: self.sidebar_open,
            sidebar_width: f32::from(self.sidebar_width),
            window: self.bounds,
        }
    }

    fn apply_save_result(&mut self, config: Config, result: std::io::Result<()>) -> bool {
        if let Err(err) = result {
            eprintln!("could not save configuration: {err}");
            self.agent_notice = Some(format!("Could not save workspace: {err}. Check available disk space and folder permissions.").into());
            return false;
        }
        self.last_config = config;
        if self
            .agent_notice
            .as_ref()
            .is_some_and(|n| n.starts_with("Could not save workspace:"))
        {
            self.agent_notice = None;
        }
        true
    }

    pub(super) fn save_now(&mut self) -> bool {
        let config = self.snapshot();
        let result = match &self.config_path {
            Some(path) => config.save(path),
            None => Ok(()),
        };
        self.apply_save_result(config, result)
    }

    /// Coalesce changes without allowing continuous rendering to postpone a save,
    /// performing the disk write off the UI thread.
    pub(super) fn persist_if_changed(&mut self, cx: &mut Context<Self>) {
        if self.save_task.is_some()
            || self.config_path.is_none()
            || self.snapshot() == self.last_config
        {
            return;
        }
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            loop {
                let job = this
                    .update(cx, |t, _| {
                        let path = t.config_path.clone()?;
                        Some((t.snapshot(), path))
                    })
                    .ok()
                    .flatten();
                let Some((config, path)) = job else {
                    break;
                };
                let to_write = config.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { to_write.save(&path) })
                    .await;
                let done = this
                    .update(cx, |t, cx| {
                        let saved = t.apply_save_result(config, result);
                        if saved {
                            t.save_task = None;
                        }
                        cx.notify();
                        saved
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(5)).await;
            }
        }));
    }

    pub(super) fn build_menu(
        &self,
        id: usize,
        has_path: bool,
        cx: &mut Context<Self>,
    ) -> Entity<MenuState> {
        let items = self.menu_items(id, has_path, cx);
        cx.new(|cx| MenuState::new(items, cx).width(px(208.)))
    }

    /// Re-evaluates which menu entries are enabled (e.g. after agents are re-detected).

    pub(super) fn rebuild_menus(&mut self, cx: &mut Context<Self>) {
        let jobs: Vec<_> = self
            .projects
            .iter()
            .map(|p| (p.menu.clone(), self.menu_items(p.id, p.path.is_some(), cx)))
            .collect();
        for (menu, items) in jobs {
            menu.update(cx, |m, cx| m.set_items(items, cx));
        }
    }

    pub(super) fn menu_items(
        &self,
        id: usize,
        has_path: bool,
        cx: &mut Context<Self>,
    ) -> Vec<MenuItem> {
        let mut items = self.project_identity_items(id, cx);
        items.push(MenuItem::separator());
        items.extend(self.project_launch_items(id, has_path, cx));
        items.push(MenuItem::separator());
        items.extend(self.project_path_items(id, has_path, cx));
        items.push(MenuItem::separator());
        items.push(self.project_remove_item(id, cx));
        items
    }

    fn project_identity_items(&self, id: usize, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let this = cx.entity().downgrade();
        let act = move |f: fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>)| {
            let this: WeakEntity<Workspace> = this.clone();
            move |_: &_, window: &mut Window, cx: &mut App| {
                this.update(cx, |t, cx| f(t, id, window, cx)).ok();
            }
        };
        vec![
            MenuItem::new("open", "Open")
                .icon(HugeIcon::FolderOpen)
                .on_click(act(|t, id, _, cx| {
                    t.selected = Some(id);
                    t.settings = None;
                    t.usage.open = false;
                    cx.notify();
                })),
            MenuItem::new("rename", "Rename…")
                .icon(HugeIcon::Pencil)
                .shortcut("f2")
                .on_click(act(|t, id, w, cx| t.open_modal(Modal::Rename(id), w, cx))),
        ]
    }

    fn project_launch_items(
        &self,
        id: usize,
        has_path: bool,
        cx: &mut Context<Self>,
    ) -> Vec<MenuItem> {
        let this = cx.entity().downgrade();
        let act = move |kind: AgentKind| {
            let this = this.clone();
            move |_: &_, window: &mut Window, cx: &mut App| {
                this.update(cx, |t, cx| t.launch_agent(kind, id, window, cx))
                    .ok();
            }
        };
        let launch = |kind| !self.launch_ok(kind, has_path);
        vec![
            MenuItem::new("launch-claude", "Launch Claude Code")
                .icon(HugeIcon::ClaudeCode)
                .disabled(launch(AgentKind::Claude))
                .on_click(act(AgentKind::Claude)),
            MenuItem::new("launch-codex", "Launch Codex")
                .icon(HugeIcon::Codex)
                .disabled(launch(AgentKind::Codex))
                .on_click(act(AgentKind::Codex)),
            MenuItem::new("launch-antigravity", "Launch Antigravity")
                .icon(HugeIcon::Antigravity)
                .disabled(launch(AgentKind::Antigravity))
                .on_click(act(AgentKind::Antigravity)),
            MenuItem::new("launch-shell", "New shell session")
                .icon(HugeIcon::SquareTerminal)
                .disabled(launch(AgentKind::Shell))
                .on_click(act(AgentKind::Shell)),
        ]
    }

    fn project_path_items(
        &self,
        id: usize,
        has_path: bool,
        cx: &mut Context<Self>,
    ) -> Vec<MenuItem> {
        let this = cx.entity().downgrade();
        let reveal = this.clone();
        let copy = this;
        vec![
            MenuItem::new("reveal", "Reveal in Finder")
                .icon(HugeIcon::ExternalLink)
                .disabled(!has_path)
                .on_click(move |_, _, cx| {
                    reveal
                        .update(cx, |t, cx| {
                            if let Some(path) = t.project(id).and_then(|p| p.path.clone()) {
                                cx.reveal_path(&path);
                            }
                        })
                        .ok();
                }),
            MenuItem::new("copy", "Copy path")
                .icon(HugeIcon::Copy)
                .disabled(!has_path)
                .on_click(move |_, _, cx| {
                    copy.update(cx, |t, cx| {
                        if let Some(path) = t.project(id).and_then(|p| p.path.clone()) {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                path.display().to_string(),
                            ));
                        }
                    })
                    .ok();
                }),
        ]
    }

    fn project_remove_item(&self, id: usize, cx: &mut Context<Self>) -> MenuItem {
        let this = cx.entity().downgrade();
        MenuItem::new("remove", "Remove project")
            .icon(HugeIcon::Trash2)
            .on_click(move |_, window, cx| {
                this.update(cx, |t, cx| t.request_remove_project(id, window, cx))
                    .ok();
            })
    }

    pub(super) fn project(&self, id: usize) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    pub(super) fn remove_project(&mut self, id: usize, cx: &mut Context<Self>) {
        self.drop_sessions_of(Some(id), cx);
        self.release_work_of(id, cx);
        self.projects.retain(|p| p.id != id);
        self.saved_workspaces.remove(&id);
        if self.selected == Some(id) {
            self.selected = None;
        }
        cx.notify();
    }
}
