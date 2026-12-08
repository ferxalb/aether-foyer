use super::*;

impl Workspace {
    pub(super) fn start_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::env::var_os("AETHER_DEMO").is_none() {
            return;
        }
        self.config_path = None;
        for name in ["foyer", "gpuicn", "karya-site", "notes", "dotfiles"] {
            self.add_project(name.into(), None, cx);
        }
        self.selected = Some(1);
        let mode = std::env::var("AETHER_DEMO").unwrap_or_default();
        window.defer(cx, move |window, cx| {
            let Some(entity) = window.root::<Workspace>().flatten() else {
                return;
            };
            entity.update(cx, |this, cx| this.open_demo(&mode, window, cx));
            cx.notify(entity.entity_id());
        });
    }

    fn open_demo(&mut self, mode: &str, window: &mut Window, cx: &mut Context<Self>) {
        match mode {
            "palette" => self.open_palette(window, cx),
            "welcome" => self.show_welcome(cx),
            "settings" => self.settings = Some(Section::General),
            "appearance" => self.settings = Some(Section::Appearance),
            "new" => self.open_modal(Modal::Create, window, cx),
            "folder" => self.choose_folder(true, cx),
            "terminal" => self.demo_terminal(window, cx),
            "split" | "splitmenu" | "splitfind" | "splitzoom" => self.demo_splits(mode, window, cx),
            "inspector" => self.demo_inspector(window, cx),
            "usage" | "usagestale" => self.demo_usage(mode == "usagestale", window, cx),
            "tabs" | "newmenu" | "switcher" | "attention" => self.demo_sessions(mode, window, cx),
            "universal" => self.demo_universal(window, cx),
            "agent" | "agentapproval" => self.demo_agent(mode == "agentapproval", window, cx),
            "gallery" | "history" | "stream" | "workempty" => self.demo_work(mode, window, cx),
            "workdither" => {
                // An empty session with the ambient dither on (demo mode never saves it).
                crate::dither::set_enabled(true);
                self.demo_work("workempty", window, cx)
            }
            "remove" => self.open_modal(Modal::Remove(2), window, cx),
            "menu" => self.demo_project_menu(window, cx),
            _ => {}
        }
    }

    fn demo_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.projects[1].id;
        self.launch_agent(AgentKind::Shell, id, window, cx);
        self.launch_agent(AgentKind::Shell, id, window, cx);
    }

    fn demo_splits(&mut self, mode: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.projects[1].id;
        self.launch_command(
            "seq 1 60 | sed 's/^/build log line /'; echo; echo 'pane one: server'; exec cat",
            id,
            window,
            cx,
        );
        self.pending_split = Some(Axis::Row);
        self.launch_command(
            "echo 'pane two: tests'; for i in 1 2 3; do echo ok test_$i; done; exec cat",
            id,
            window,
            cx,
        );
        self.pending_split = Some(Axis::Column);
        self.launch_command("echo 'pane three: agent shell'; exec cat", id, window, cx);
        self.launch_command("echo 'a parked session'; exec cat", id, window, cx);
        self.focus_dir(Dir::Left, cx);
        match mode {
            "splitmenu" => self.demo_pane_menu(id, window, cx),
            "splitfind" => self.find_in_terminal(window, cx),
            "splitzoom" => self.toggle_zoom(cx),
            _ => {}
        }
    }

    fn demo_pane_menu(&mut self, project: usize, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.active_session(project).map(|s| s.id).unwrap_or(0);
        self.load_pane_menu_for_demo(project, session, cx);
        let menu = self
            .terminals
            .iter()
            .find(|s| s.id == session)
            .unwrap()
            .pane_menu
            .clone();
        window.defer(cx, move |window, cx| {
            menu.update(cx, |m, cx| {
                m.open_at(Some(gpui_kit::point(px(560.), px(300.))), window, cx)
            })
        });
    }

    fn demo_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.projects[1].id;
        self.inspector_open = true;
        self.launch_agent(AgentKind::Shell, id, window, cx);
    }

    fn demo_sessions(&mut self, mode: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (a, b, c) = (
            self.projects[1].id,
            self.projects[2].id,
            self.projects[3].id,
        );
        self.launch_agent(AgentKind::Shell, a, window, cx);
        self.launch_command("htop-like-long-named-process --watch", a, window, cx);
        self.launch_agent(AgentKind::Shell, b, window, cx);
        self.launch_command("exit 3", c, window, cx);
        if mode == "tabs" {
            self.demo_many_tabs(a, window, cx);
        }
        self.selected = Some(a);
        self.active.remove(&a);
        match mode {
            "newmenu" => self.demo_new_menu(window, cx),
            "switcher" => self.open_switcher(window, cx),
            "attention" => self.demo_attention_menu(window, cx),
            _ => {}
        }
    }

    fn demo_many_tabs(&mut self, project: usize, window: &mut Window, cx: &mut Context<Self>) {
        for i in 0..8 {
            self.launch_command(&format!("echo tab number {i}"), project, window, cx);
        }
    }

    fn demo_new_menu(&self, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.new_menu.clone();
        window.defer(cx, move |window, cx| {
            menu.update(cx, |m, cx| m.open(window, cx))
        });
    }

    fn demo_attention_menu(&self, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.attention_menu.clone();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            this.update_in(cx, |_, window, cx| {
                menu.update(cx, |m, cx| m.open(window, cx))
            })
            .ok();
        })
        .detach();
    }

    fn demo_project_menu(&self, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.projects[1].menu.clone();
        menu.update(cx, |m, cx| {
            m.open_at(Some(gpui_kit::point(px(300.), px(200.))), window, cx)
        });
    }
}
