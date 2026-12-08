use super::*;

impl Workspace {
    pub(super) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_handle.is_open() {
            self.palette_handle.close(window, cx);
            return;
        }
        let items = self.palette_items_with(cx);
        self.palette.update(cx, |palette, cx| {
            palette.set_items(items, cx);
            palette.set_query("", window, cx);
        });
        self.palette_handle.open(window, cx);
        self.focus_palette_field = true;
    }

    fn palette_items(&self) -> Vec<CommandItem> {
        let mut items = self.palette_base_items();
        items.extend(self.palette_pane_items());
        let projects = self.palette_project_items();
        items.splice(0..0, projects);
        items.extend(self.palette_launch_items());
        items.extend(self.palette_work_items());
        items
    }

    /// Items that need to read entities (work history).
    fn palette_items_with(&self, cx: &App) -> Vec<CommandItem> {
        let mut items = self.palette_items();
        items.extend(self.palette_history_items(cx));
        items
    }

    fn palette_base_items(&self) -> Vec<CommandItem> {
        vec![
            CommandItem::new("new", "New project")
                .group("Actions")
                .icon(HugeIcon::FolderPlus)
                .shortcut("secondary-n"),
            CommandItem::new("open-folder", "Open folder…")
                .group("Actions")
                .icon(HugeIcon::FolderOpen)
                .shortcut("secondary-o"),
            CommandItem::new("sidebar", "Toggle sidebar")
                .group("Actions")
                .icon(HugeIcon::PanelLeft)
                .shortcut("secondary-b"),
            CommandItem::new("settings", "Open settings")
                .group("Actions")
                .icon(HugeIcon::Settings)
                .shortcut("secondary-,"),
            CommandItem::new("usage", "Open usage")
                .group("Actions")
                .icon(HugeIcon::ChartBar)
                .shortcut("secondary-shift-u")
                .keywords(["quota", "limits", "cost", "context", "codex", "claude"]),
            CommandItem::new("welcome", "Show welcome")
                .group("Actions")
                .icon(HugeIcon::Sparkles)
                .keywords(["onboarding", "start", "first run", "intro"]),
            CommandItem::new("check-updates", "Check for updates")
                .group("Actions")
                .icon(HugeIcon::RefreshCw)
                .keywords(["update", "upgrade", "version", "release"]),
            CommandItem::new("refresh-usage", "Refresh Codex usage")
                .group("Actions")
                .icon(HugeIcon::RefreshCw)
                .keywords(["quota", "limits", "codex"]),
            CommandItem::new("appearance:dark", "Theme: Dark")
                .group("Appearance")
                .icon(HugeIcon::Moon),
            CommandItem::new("appearance:light", "Theme: Light")
                .group("Appearance")
                .icon(HugeIcon::Sun),
            CommandItem::new("appearance:system", "Theme: System")
                .group("Appearance")
                .icon(HugeIcon::Monitor),
            CommandItem::new("switch-session", "Switch session…")
                .group("Sessions")
                .icon(HugeIcon::Search)
                .shortcut("secondary-p")
                .keywords(["terminal", "tab", "jump"]),
            CommandItem::new("inspector", "Toggle session inspector")
                .group("Sessions")
                .icon(HugeIcon::PanelRight)
                .shortcut("secondary-shift-i"),
        ]
    }

    fn palette_pane_items(&self) -> Vec<CommandItem> {
        if self
            .selected
            .is_some_and(|p| self.project_sessions(p).next().is_some())
            && self.settings.is_none()
        {
            let split = self.selected.is_some_and(|p| self.layouts.contains_key(&p));
            let mut panes = vec![
                CommandItem::new("split-right", "Split pane right")
                    .icon(HugeIcon::PanelRight)
                    .shortcut("secondary-d"),
                CommandItem::new("split-down", "Split pane down")
                    .icon(HugeIcon::Minus)
                    .shortcut("secondary-shift-d"),
                CommandItem::new("find", "Find in terminal")
                    .icon(HugeIcon::Search)
                    .shortcut("secondary-f"),
            ];
            if split {
                panes.extend(self.palette_split_items());
            }
            return panes
                .into_iter()
                .map(|item| {
                    item.group("Panes")
                        .keywords(["split", "pane", "window", "scrollback"])
                })
                .collect();
        }
        Vec::new()
    }

    fn palette_split_items(&self) -> Vec<CommandItem> {
        vec![
            CommandItem::new("zoom-pane", "Maximize or restore pane")
                .icon(HugeIcon::Square)
                .shortcut("secondary-shift-enter"),
            CommandItem::new("next-pane", "Next pane")
                .icon(HugeIcon::ChevronRight)
                .shortcut("secondary-]"),
            CommandItem::new("close-pane", "Close pane (session keeps running)").icon(HugeIcon::X),
        ]
    }

    fn palette_project_items(&self) -> Vec<CommandItem> {
        self.projects
            .iter()
            .map(|project| {
                CommandItem::new(format!("project:{}", project.id), project.name.clone())
                    .group("Projects")
                    .icon(HugeIcon::Folder)
                    .keywords(["project", "open"])
            })
            .collect()
    }

    fn palette_launch_items(&self) -> Vec<CommandItem> {
        let Some(has_path) = self
            .selected
            .and_then(|id| self.project(id))
            .map(|project| project.path.is_some())
        else {
            return Vec::new();
        };
        [
            (AgentKind::Claude, HugeIcon::ClaudeCode),
            (AgentKind::Codex, HugeIcon::Codex),
            (AgentKind::Antigravity, HugeIcon::Antigravity),
            (AgentKind::Shell, HugeIcon::SquareTerminal),
        ]
        .into_iter()
        .filter(|(kind, _)| self.launch_ok(*kind, has_path))
        .map(|(kind, icon)| {
            let label = match kind {
                AgentKind::Shell => "New shell session".to_string(),
                _ => format!("New {} session", kind.label()),
            };
            CommandItem::new(format!("launch:{}", kind.key()), label)
                .group("Sessions")
                .icon(icon)
                .keywords(["agent", "terminal", "project"])
        })
        .collect()
    }

    pub(super) fn open_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.switcher_handle.is_open() {
            self.switcher_handle.close(window, cx);
            return;
        }
        let items = self.switcher_items(cx);
        self.switcher.update(cx, |s, cx| {
            s.set_items(items, cx);
            s.set_query("", window, cx);
        });
        self.switcher_handle.open(window, cx);
        self.focus_switcher_field = true;
        cx.notify();
    }

    pub(super) fn toggle_inspector(&mut self, cx: &mut Context<Self>) {
        self.inspector_open = !self.inspector_open;
        cx.notify();
    }

    pub(super) fn overlay_open(&self) -> bool {
        self.palette_handle.is_open()
            || self.modal_handle.is_open()
            || self.switcher_handle.is_open()
    }

    pub(super) fn run_command(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        match value {
            "new" => self.open_modal(Modal::Create, window, cx),
            "open-folder" => self.choose_folder(true, cx),
            "sidebar" => self.toggle_sidebar(cx),
            "switch-session" => {
                self.palette_handle.close(window, cx);
                self.open_switcher(window, cx);
            }
            "inspector" => self.toggle_inspector(cx),
            "split-right" => self.split_new(Axis::Row, window, cx),
            "split-down" => self.split_new(Axis::Column, window, cx),
            "zoom-pane" => self.toggle_zoom(cx),
            "next-pane" => self.cycle_pane(1, cx),
            "close-pane" => self.close_pane(cx),
            "find" => {
                self.palette_handle.close(window, cx);
                self.find_in_terminal(window, cx);
            }
            "settings" => {
                self.settings = Some(Section::General);
                self.usage.open = false;
            }
            "usage" => self.open_usage(window, cx),
            "welcome" => self.show_welcome(cx),
            "check-updates" => {
                self.settings = Some(Section::About);
                self.usage.open = false;
                self.start_update_check(true, cx);
            }
            "refresh-usage" => {
                self.open_usage(window, cx);
                self.refresh_codex(cx);
            }
            "appearance:dark" => self.set_appearance(Appearance::Dark, cx),
            "appearance:light" => self.set_appearance(Appearance::Light, cx),
            "appearance:system" => self.set_appearance(Appearance::System, cx),
            v if self.run_work_command(v, cx) => {}
            v => {
                if let Some(kind) = v.strip_prefix("launch:").and_then(AgentKind::from_key) {
                    if let Some(id) = self.selected {
                        self.launch_agent(kind, id, window, cx);
                    }
                } else if let Some(id) = v.strip_prefix("project:").and_then(|s| s.parse().ok()) {
                    self.selected = Some(id);
                    self.settings = None;
                    self.usage.open = false;
                    self.focus_terminal = true;
                }
            }
        }
        cx.notify();
    }

    /// Dialogs hand focus back to nothing when they close; keep the shortcuts alive.

    pub(super) fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.overlay_open() {
            // A visible terminal gets the keyboard back; its shortcuts still reach the root.
            match self.visible_terminal(cx) {
                Some(view) => view.read(cx).focus_handle(cx).focus(window, cx),
                None if self.focus_work(cx) => {}
                None => window.focus(&self.focus, cx),
            }
        }
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    pub(super) fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        self.appearance = appearance;
        UiTheme::set_appearance(cx, appearance);
        cx.notify();
    }

    // ---- rendering -----------------------------------------------------
}
