use super::*;
use std::path::Path;

struct PreparedLaunch {
    plan: Plan,
    display: SharedString,
    launch_id: String,
    tracked: Option<(PathBuf, PathBuf)>,
}

impl Workspace {
    pub(in crate::workspace::root) fn launch_agent(
        &mut self,
        kind: AgentKind,
        project_id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_session(kind, None, project_id, window, cx);
    }

    /// Starts a custom command line in `project_id`'s folder and remembers it for the menu.
    pub(in crate::workspace::root) fn launch_command(
        &mut self,
        line: &str,
        project_id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        self.launch_session(
            AgentKind::Custom,
            Some(line.to_string()),
            project_id,
            window,
            cx,
        );
    }

    pub(in crate::workspace::root) fn launch_session(
        &mut self,
        kind: AgentKind,
        command: Option<String>,
        project_id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_notice = None;
        let Some(prepared) = self.prepare_launch(kind, command.as_deref(), project_id, cx) else {
            return;
        };
        self.start_prepared_session(kind, command, project_id, prepared, window, cx);
    }

    fn prepare_launch(
        &mut self,
        kind: AgentKind,
        command: Option<&str>,
        project_id: usize,
        cx: &mut Context<Self>,
    ) -> Option<PreparedLaunch> {
        let (cwd, exe) = self.launch_context(kind, project_id, cx)?;
        let launch_id = agent::new_launch_id();
        let tracked = self.prepare_tracking(kind, &cwd, &launch_id);
        let (plan, display) =
            self.build_launch_plan(kind, command, &launch_id, cwd, exe, &tracked);
        Some(PreparedLaunch {
            plan,
            display,
            launch_id,
            tracked,
        })
    }

    fn launch_context(
        &mut self,
        kind: AgentKind,
        project_id: usize,
        cx: &mut Context<Self>,
    ) -> Option<(PathBuf, Option<PathBuf>)> {
        let Some(project) = self.project(project_id) else {
            return None;
        };
        let path = project.path.clone();
        if !matches!(kind, AgentKind::Shell | AgentKind::Custom) && path.is_none() {
            self.agent_notice = Some("Add a folder to this project before launching an agent.".into());
            cx.notify();
            return None;
        }
        let cwd = path
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| "/".into());
        let exe = self.agents.path(kind).map(Path::to_path_buf);
        if matches!(kind, AgentKind::Claude | AgentKind::Codex) && exe.is_none() {
            self.agent_notice = Some(format!("{} was not found on this Mac.", kind.label()).into());
            cx.notify();
            return None;
        }
        Some((cwd, exe))
    }

    fn prepare_tracking(
        &mut self,
        kind: AgentKind,
        cwd: &Path,
        launch_id: &str,
    ) -> Option<(PathBuf, PathBuf)> {
        if kind != AgentKind::Claude || !self.track_claude {
            return None;
        }
        let base = self.data_dir()?;
        let settings = match std::env::current_exe()
            .and_then(|exe| agent::write_hooks_settings(&base, &exe))
        {
            Ok(settings) => settings,
            Err(error) => {
                self.agent_notice = Some(
                    format!("Tracking is unavailable ({error}). Claude Code started without it.")
                        .into(),
                );
                return None;
            }
        };
        let launch = Launch {
            id: launch_id.to_string(),
            kind,
            project: cwd.to_path_buf(),
            tracked: true,
            started_ms: agent::now_ms(),
        };
        if let Err(error) = agent::write_launch(&base, &launch) {
            self.agent_notice = Some(
                format!("Tracking is unavailable ({error}). Claude Code started without it.")
                    .into(),
            );
            return None;
        }
        Some((base, settings))
    }

    fn build_launch_plan(
        &self,
        kind: AgentKind,
        command: Option<&str>,
        launch_id: &str,
        cwd: PathBuf,
        exe: Option<PathBuf>,
        tracked: &Option<(PathBuf, PathBuf)>,
    ) -> (Plan, SharedString) {
        let tracking = tracked.as_ref().map(|(base, settings_file)| Tracking {
            launch_id,
            base_dir: base,
            settings_file,
        });
        let args = agent::launch_args(kind, tracking.as_ref());
        let env = agent::launch_env(tracking.as_ref());
        let (program, args) = match (kind, &exe, command) {
            (AgentKind::Custom, _, Some(line)) => terminal::custom_command(&self.shell, line),
            (_, Some(exe), _) => terminal::agent_command(&self.shell, exe, &args),
            _ => terminal::shell_command(&self.shell),
        };
        let display = self.launch_display(kind, command, exe.as_deref());
        (Plan { program, args, env, cwd }, display)
    }

    fn launch_display(
        &self,
        kind: AgentKind,
        command: Option<&str>,
        exe: Option<&Path>,
    ) -> SharedString {
        match (kind, exe, command) {
            (AgentKind::Custom, _, Some(line)) => line.to_string().into(),
            (_, Some(exe), _) => exe
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
                .into(),
            _ => self.shell_name().into(),
        }
    }

    fn start_prepared_session(
        &mut self,
        kind: AgentKind,
        command: Option<String>,
        project_id: usize,
        prepared: PreparedLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = match spawn_view(&prepared.plan, prepared.display.clone(), window, cx) {
            Ok(view) => view,
            Err(error) => {
                if let Some((base, _)) = &prepared.tracked {
                    agent::remove_session(base, &prepared.launch_id);
                }
                self.agent_notice = Some(error.into());
                return cx.notify();
            }
        };
        self.store_session(kind, command, project_id, prepared, view, window, cx);
    }

    fn store_session(
        &mut self,
        kind: AgentKind,
        command: Option<String>,
        project_id: usize,
        prepared: PreparedLaunch,
        view: Entity<TerminalView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_session;
        self.next_session += 1;
        let sub = self.subscribe_session(&view, id, window, cx);
        self.terminals.push(TermSession {
            id,
            project: project_id,
            kind,
            view,
            launch_id: prepared.tracked.is_some().then_some(prepared.launch_id),
            name: None,
            command: prepared.display,
            started_ms: agent::now_ms(),
            tab_menu: cx.new(|cx| MenuState::new([], cx).width(px(200.))),
            pane_menu: cx.new(|cx| MenuState::new([], cx).width(px(232.))),
            exit_seen: false,
            plan: prepared.plan,
            _sub: sub,
        });
        if let (AgentKind::Custom, Some(line)) = (kind, command) {
            self.remember_command(&line);
        }
        self.select_new_session(project_id, id, cx);
    }

    fn select_new_session(
        &mut self,
        project_id: usize,
        id: usize,
        cx: &mut Context<Self>,
    ) {
        match self.pending_split.take() {
            Some(axis) => self.split_with(project_id, axis, id, cx),
            None => self.select_session(project_id, id, cx),
        }
        self.settings = None;
        self.refresh_sessions(cx);
    }

    fn remember_command(&mut self, line: &str) {
        if !self.remember_commands {
            return;
        }
        self.commands.retain(|command| command != line);
        self.commands.insert(0, line.to_string());
        self.commands.truncate(crate::config::MAX_COMMANDS);
    }

    pub(super) fn subscribe_session(
        &mut self,
        view: &Entity<TerminalView>,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(view, window, move |this, _, event, window, cx| match event {
            TerminalEvent::Changed => {
                this.refresh_sessions(cx);
                cx.notify();
            }
            TerminalEvent::Restart => this.restart_session(id, window, cx),
            TerminalEvent::Close => this.close_session(id, window, cx),
            TerminalEvent::Focused => this.terminal_focused(id, cx),
        })
    }
}

pub(super) fn spawn_view(
    plan: &Plan,
    label: SharedString,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<Entity<TerminalView>, String> {
    let (core, rx) = Core::spawn(&SpawnSpec {
        program: plan.program.clone(),
        args: plan.args.clone(),
        cwd: plan.cwd.clone(),
        env: plan.env.clone(),
        cols: 100,
        rows: 30,
    })?;
    Ok(cx.new(|cx| TerminalView::new(core, rx, label, window, cx)))
}
