use super::*;
use gpui_kit::WeakEntity;

impl Workspace {
    pub(in crate::workspace::root) fn new_menu_key(&self) -> NewMenuKey {
        let project = self.selected.and_then(|id| self.project(id));
        NewMenuKey {
            project: project.map(|p| p.id),
            has_path: project.is_some_and(|p| p.path.is_some()),
            claude: self.agents.claude.is_some(),
            codex: self.agents.codex.is_some(),
            antigravity: self.agents.antigravity.is_some(),
            scanning: self.welcome.scan.running(),
            commands: self.commands.clone(),
        }
    }

    /// Rebuilds the "New session" menu when what it depends on changed.

    pub(in crate::workspace::root) fn sync_new_menu(&mut self, cx: &mut Context<Self>) {
        let key = self.new_menu_key();
        if key == self.new_menu_key {
            return;
        }
        let items = self.new_menu_items(&key, cx);
        self.new_menu_key = key;
        self.new_menu
            .update(cx, |menu, cx| menu.set_items(items, cx));
    }

    fn new_menu_items(&self, key: &NewMenuKey, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let weak = cx.entity().downgrade();
        let mut items = self.new_session_items(key, weak.clone());
        items.push(MenuItem::separator());
        items.extend(self.recent_command_items(key, weak.clone()));
        items.push(self.custom_command_item(weak));
        items
    }

    fn new_session_items(&self, key: &NewMenuKey, weak: WeakEntity<Workspace>) -> Vec<MenuItem> {
        let launch = |kind: AgentKind| {
            let weak = weak.clone();
            move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                weak.update(cx, |this, cx| {
                    if let Some(id) = this.selected {
                        this.launch_agent(kind, id, window, cx);
                    }
                })
                .ok();
            }
        };
        let mut items = vec![
            MenuItem::new("ns-shell", "Shell")
                .icon(HugeIcon::SquareTerminal)
                .shortcut(if cfg!(target_os = "macos") {
                    "secondary-t"
                } else {
                    "ctrl-shift-t"
                })
                .on_click(launch(AgentKind::Shell)),
        ];
        for (kind, icon, missing) in [
            (AgentKind::Claude, HugeIcon::ClaudeCode, !key.claude),
            (AgentKind::Codex, HugeIcon::Codex, !key.codex),
            (
                AgentKind::Antigravity,
                HugeIcon::Antigravity,
                !key.antigravity,
            ),
        ] {
            let mut item = MenuItem::new(("ns", kind as usize), kind.label()).icon(icon);
            if missing {
                item = item
                    .disabled(true)
                    .description(crate::onboarding::not_found(key.scanning));
            } else if !key.has_path {
                item = item
                    .disabled(true)
                    .description("Add a folder to this project first");
            }
            items.push(item.on_click(launch(kind)));
        }
        items
    }

    fn recent_command_items(&self, key: &NewMenuKey, weak: WeakEntity<Workspace>) -> Vec<MenuItem> {
        let mut items = Vec::new();
        for (i, line) in key.commands.iter().enumerate() {
            let (weak, line) = (weak.clone(), line.clone());
            items.push(
                MenuItem::new(("ns-cmd", i), line.clone())
                    .icon(HugeIcon::ChevronRight)
                    .on_click(move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                        let line = line.clone();
                        weak.update(cx, |t, cx| {
                            if let Some(id) = t.selected {
                                t.launch_command(&line, id, window, cx);
                            }
                        })
                        .ok();
                    }),
            );
        }
        items
    }

    fn custom_command_item(&self, weak: WeakEntity<Workspace>) -> MenuItem {
        MenuItem::new("ns-custom", "Command…")
            .icon(HugeIcon::Plus)
            .on_click(move |_, window, cx: &mut gpui_kit::App| {
                weak.update(cx, |this, cx| {
                    if let Some(id) = this.selected {
                        this.open_modal(Modal::Command(id), window, cx);
                    }
                })
                .ok();
            })
    }

    /// Loads the context menu of one tab; called right before it opens.

    pub(in crate::workspace::root) fn load_tab_menu(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(t) = self.terminals.iter().find(|t| t.id == id) else {
            return;
        };
        let t_menu = t.tab_menu.clone();
        let project = t.project;
        let ids: Vec<usize> = self.project_sessions(project).map(|t| t.id).collect();
        let pos = ids.iter().position(|i| *i == id).unwrap_or(0);
        let exited = t.view.read(cx).exited().is_some();
        let weak = cx.entity().downgrade();
        let act = move |f: fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>)| {
            let weak = weak.clone();
            move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                weak.update(cx, |t, cx| f(t, id, window, cx)).ok();
            }
        };
        let items = vec![
            MenuItem::new("t-rename", "Rename…")
                .icon(HugeIcon::Pencil)
                .on_click(act(|t, id, w, cx| {
                    t.open_modal(Modal::RenameSession(id), w, cx)
                })),
            MenuItem::new("t-left", "Move left")
                .icon(HugeIcon::ArrowLeft)
                .disabled(pos == 0)
                .on_click(act(|t, id, _, cx| t.move_session(id, -1, cx))),
            MenuItem::new("t-right", "Move right")
                .icon(HugeIcon::ArrowRight)
                .disabled(pos + 1 >= ids.len())
                .on_click(act(|t, id, _, cx| t.move_session(id, 1, cx))),
            MenuItem::separator(),
        ];
        let mut items = items;
        items.extend(self.tab_split_items(id, cx));
        let items_tail = vec![
            MenuItem::separator(),
            MenuItem::new("t-restart", "Restart")
                .icon(HugeIcon::CornerDownLeft)
                .disabled(!exited)
                .on_click(act(|t, id, w, cx| t.restart_session(id, w, cx))),
            MenuItem::separator(),
            MenuItem::new(
                "t-close",
                if exited {
                    "Close session"
                } else {
                    "Terminate session…"
                },
            )
            .icon(HugeIcon::X)
            .on_click(act(|t, id, w, cx| t.request_close_session(id, w, cx))),
        ];
        items.extend(items_tail);
        let menu = t_menu;
        menu.update(cx, |m, cx| m.set_items(items, cx));
    }

    /// Entries of the cross-project session switcher.

    pub(in crate::workspace::root) fn switcher_items(
        &self,
        cx: &gpui_kit::App,
    ) -> Vec<CommandItem> {
        let mut out = Vec::new();
        for p in &self.projects {
            for t in self.project_sessions(p.id) {
                let (state, _) = self.process_state(t, cx);
                let mut detail = format!("{} · {state}", t.kind.label());
                if let Some(o) = self.reported(t) {
                    detail.push_str(&format!(" · {}", o.activity.label()));
                }
                out.push(
                    CommandItem::new(format!("session:{}", t.id), self.session_label(t, cx))
                        .group(p.name.clone())
                        .icon(kind_icon(t.kind))
                        .description(detail)
                        .keywords([
                            t.kind.label().to_string(),
                            t.command.to_string(),
                            p.name.to_string(),
                        ]),
                );
            }
        }
        out
    }
}
