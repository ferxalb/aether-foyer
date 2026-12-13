use super::*;

struct WorkspaceControls {
    focus: FocusHandle,
    search: Entity<InputState>,
    name_input: Entity<InputState>,
    palette: Entity<CommandState>,
    switcher: Entity<CommandState>,
    attention_menu: Entity<MenuState>,
    new_menu: Entity<MenuState>,
    work: Entity<work::WorkSurface>,
    work_header: Entity<work::WorkHeader>,
}

impl WorkspaceControls {
    fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let focus = cx.focus_handle();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search projects"));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Project name"));
        let palette = cx.new(|cx| CommandState::new([], window, cx));
        let switcher = cx.new(|cx| {
            let mut state = CommandState::new([], window, cx);
            state.set_placeholder("Switch to a session…", window, cx);
            state
        });
        let attention_menu = cx.new(|cx| MenuState::new([], cx).width(px(300.)));
        let new_menu = cx.new(|cx| MenuState::new([], cx).width(px(232.)));
        let work = Workspace::create_work(window, cx);
        let work_header = cx.new(|cx| work::WorkHeader::new(work.clone(), cx));
        Self {
            focus,
            search,
            name_input,
            palette,
            switcher,
            attention_menu,
            new_menu,
            work,
            work_header,
        }
    }
}

impl Workspace {
    pub fn new(
        config: Config,
        config_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::startup::mark("Workspace::new begin");
        bind_workspace_keys(cx);
        crate::startup::mark("keys bound");
        let controls = WorkspaceControls::new(window, cx);
        crate::startup::mark("inputs + dialogs built");
        let mut this = Self::from_config(&config, config_path, controls);
        crate::startup::mark("state from config");
        this.subscribe_controls(window, cx);
        this.observe_window(window, cx);
        this.install_window_hooks(window, cx);
        // After the window hooks: callbacks run in registration order, and the menu bar must
        // not delay the first-frame marker (nor, in practice, the first frame).
        app_menu::install_menus_after_first_frame(window);
        window.focus(&this.focus, cx);
        this.restore_projects(&config, cx);
        this.attach_work_store(&config, cx);
        this.start_update_check(false, cx);
        this.detect_agents_in_background(cx);
        this.start_demo(window, cx);
        crate::startup::mark("Workspace::new done");
        this
    }

    fn from_config(
        config: &Config,
        config_path: Option<PathBuf>,
        controls: WorkspaceControls,
    ) -> Self {
        Self {
            focus: controls.focus,
            projects: Vec::new(),
            next_id: 1,
            entering_project: None,
            selected: None,
            collapsed_project: None,
            search: controls.search,
            name_input: controls.name_input,
            palette: controls.palette,
            palette_handle: DialogHandle::new(false),
            modal_handle: DialogHandle::new(false),
            modal: Modal::Create,
            pending_folder: None,
            sidebar_width: px(config.sidebar_width),
            sidebar_open: config.sidebar_open,
            settings: None,
            appearance: appearance_from_config(config),
            confirm_remove: config.confirm_remove,
            show_paths: config.show_paths,
            track_claude: config.track_claude,
            confirm_close: config.confirm_close,
            inspector_open: config.inspector_open,
            commands: config.commands.clone(),
            remember_commands: config.remember_commands,
            save_work_history: config.save_work_history,
            // Found off the UI thread right after construction (`detect_agents_in_background`).
            agents: Detected::default(),
            shell: crate::terminal::default_shell(),
            terminals: Vec::new(),
            saved_workspaces: HashMap::new(),
            next_session: 1,
            layouts: HashMap::new(),
            pending_split: None,
            active: HashMap::new(),
            observed: Vec::new(),
            usage: usage_state::UsageUi::new(config, config_path.as_deref()),
            updates: update_state::UpdateUi::new(
                config,
                config_path.as_deref().and_then(|p| p.parent()).map(PathBuf::from),
            ),
            stamps: HashMap::new(),
            attention: Vec::new(),
            attention_menu: controls.attention_menu,
            new_menu: controls.new_menu,
            new_menu_key: Default::default(),
            tabs_scroll: ScrollHandle::new(),
            scroll_tabs: false,
            switcher: controls.switcher,
            switcher_handle: DialogHandle::new(false),
            focus_switcher_field: false,
            quit_now: false,
            agent_notice: None,
            poll_task: None,
            focus_terminal: false,
            last_selected: None,
            config_path,
            bounds: config.window,
            last_config: config.clone(),
            save_task: None,
            focus_modal_field: false,
            focus_palette_field: false,
            work: controls.work,
            work_header: controls.work_header,
            git_branches: HashMap::new(),
            git_branch_in_flight: std::collections::HashSet::new(),
            welcome: welcome::Welcome::new(config.onboarding),
            _subs: Vec::new(),
        }
    }

    fn subscribe_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subscriptions = vec![
            cx.observe(&self.search, |_, _, cx| cx.notify()),
            cx.subscribe_in(&self.name_input, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit_modal(window, cx);
                }
            }),
            cx.subscribe_in(
                &self.switcher,
                window,
                |this, _, event, window, cx| match event {
                    CommandEvent::Confirm(value) => {
                        this.switcher_handle.close(window, cx);
                        if let Some(id) =
                            value.strip_prefix("session:").and_then(|s| s.parse().ok())
                        {
                            this.focus_session(id, cx);
                        }
                    }
                    CommandEvent::Cancel => this.switcher_handle.close(window, cx),
                    CommandEvent::Query(_) => {}
                },
            ),
            cx.subscribe_in(
                &self.palette,
                window,
                |this, _, event, window, cx| match event {
                    CommandEvent::Confirm(value) => {
                        this.palette_handle.close(window, cx);
                        let value = value.clone();
                        this.run_command(&value, window, cx);
                    }
                    CommandEvent::Cancel => this.palette_handle.close(window, cx),
                    CommandEvent::Query(_) => {}
                },
            ),
        ];
        self._subs.extend(subscriptions);
        let work = self.subscribe_work(window, cx);
        self._subs.push(work);
        self._subs.push(cx.observe(&self.work, |this, _, cx| {
            if this.settings == Some(Section::Agents) {
                cx.notify();
            }
        }));
    }

    fn observe_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = cx.observe_window_bounds(window, |this, window, cx| {
            if !window.is_fullscreen() && !window.is_maximized() {
                let b = window.bounds();
                this.bounds = Some([
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                ]);
                cx.notify();
            }
        });
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh_sessions(cx);
            }
        });
        self._subs.extend([bounds, activation]);
    }

    fn install_window_hooks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._subs.push(cx.on_app_quit(|this, cx| {
            this.work.update(cx, |work, _| work.shutdown());
            let _ = this.save_now();
            this.drop_sessions_of(None, cx);
            async {}
        }));
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                if this.quit_now || this.live_total(cx) == 0 {
                    return true;
                }
                this.open_modal(Modal::Quit, window, cx);
                false
            })
            .unwrap_or(true)
        });
        if std::env::var_os("AETHER_TIMING").is_some() {
            window.on_next_frame(|window, _| {
                if let Some(start) = crate::startup::START.get() {
                    eprintln!("first frame: {:?}", start.elapsed());
                }
                // Callbacks run before their frame is drawn, so this one runs once the first
                // frame has been presented: the moment the window shows content.
                window.on_next_frame(|_, _| crate::startup::mark("first frame presented"));
            });
        }
    }

    fn restore_projects(&mut self, config: &Config, cx: &mut Context<Self>) {
        for (index, (name, path)) in config.projects.iter().enumerate() {
            let id = self.push_project(name.clone().into(), path.clone(), cx);
            self.restore_project_uid(id, config.project_uids.get(index));
            if let Some(saved) = config.workspaces.get(index) {
                self.saved_workspaces.insert(id, saved.clone());
            }
        }
        self.selected = config
            .selected
            .and_then(|index| self.projects.get(index))
            .map(|project| project.id);
        if let Some(base) = self.data_dir() {
            cx.background_executor()
                .spawn(async move {
                    agent::prune(&base, Duration::from_secs(24 * 3600));
                })
                .detach();
        }
        self.refresh_sessions(cx);
    }
}

fn appearance_from_config(config: &Config) -> Appearance {
    match config.appearance.as_str() {
        "light" => Appearance::Light,
        "system" => Appearance::System,
        _ => Appearance::Dark,
    }
}

fn bind_workspace_keys(cx: &mut Context<Workspace>) {
    cx.bind_keys([
        KeyBinding::new(concat!(m!(), "k"), TogglePalette, None),
        KeyBinding::new(concat!(m!(), "shift-p"), TogglePalette, None),
        KeyBinding::new(concat!(m!(), "n"), NewProject, None),
        KeyBinding::new(concat!(m!(), "o"), OpenFolder, None),
        KeyBinding::new(concat!(m!(), "b"), ToggleSidebar, None),
        KeyBinding::new(concat!(m!(), ","), OpenSettings, None),
        KeyBinding::new(concat!(m!(), "f"), FocusSearch, None),
        KeyBinding::new("escape", CloseSettings, Some("Settings")),
        KeyBinding::new(concat!(m!(), "q"), Quit, None),
        KeyBinding::new(concat!(m!(), "m"), Minimize, None),
        KeyBinding::new(tab_keys!().0, NewTerminal, None),
        KeyBinding::new(tab_keys!().1, CloseTerminal, None),
        KeyBinding::new(tab_keys!().2, NextTab, None),
        KeyBinding::new(tab_keys!().3, PrevTab, None),
        KeyBinding::new(concat!(m!(), "p"), SwitchSession, None),
        KeyBinding::new(concat!(m!(), "shift-i"), ToggleInspector, None),
        KeyBinding::new(concat!(m!(), "shift-u"), OpenUsage, None),
        KeyBinding::new(move_keys!().0, MoveTabLeft, None),
        KeyBinding::new(move_keys!().1, MoveTabRight, None),
        KeyBinding::new(pane_keys!().0, SplitRight, None),
        KeyBinding::new(pane_keys!().1, SplitDown, None),
        KeyBinding::new(pane_keys!().2, NextPane, None),
        KeyBinding::new(pane_keys!().3, PrevPane, None),
        KeyBinding::new(pane_keys!().4, ToggleZoomPane, None),
        KeyBinding::new(pane_keys!().5, ClosePane, None),
        KeyBinding::new(concat!(m!(), "shift-f"), FocusSearch, None),
        KeyBinding::new(concat!(m!(), "f"), Find, Some("Terminal")),
        KeyBinding::new(concat!(m!(), "g"), FindNext, Some("Terminal")),
        KeyBinding::new(concat!(m!(), "shift-g"), FindPrev, Some("Terminal")),
        KeyBinding::new(concat!(m!(), "k"), ClearTerminal, Some("Terminal")),
        KeyBinding::new("tab", SendTab, Some("Terminal")),
        KeyBinding::new("shift-tab", SendBackTab, Some("Terminal")),
    ]);
    cx.bind_keys(arrows!(
        focus_prefix,
        [FocusPaneLeft, FocusPaneRight, FocusPaneUp, FocusPaneDown]
    ));
    cx.bind_keys(arrows!(
        move_prefix,
        [MovePaneLeft, MovePaneRight, MovePaneUp, MovePaneDown]
    ));
    cx.bind_keys(arrows!(
        resize_prefix,
        [
            ResizePaneLeft,
            ResizePaneRight,
            ResizePaneUp,
            ResizePaneDown
        ]
    ));
}
