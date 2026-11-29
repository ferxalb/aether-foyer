//! Terminal sessions of a project: launching shells, agent CLIs and custom commands in real
//! PTYs, the scrollable session tabs, the switcher, attention tracking and the inspector.
//!
//! Two kinds of facts are kept apart everywhere they are shown:
//! * **process state** (running, exit code, pid, command, folder) comes from the PTY itself;
//! * **provider-reported activity** (working, needs input, model) exists only when Claude Code
//!   was launched with the optional hooks and actually reported it.
//!
//! Running a process never depends on tracking. A tracked session merely has a launch id
//! that links it to the hook log; every other session is a plain terminal with no status.

use std::{path::PathBuf, time::Duration};

use crate::icons::{HugeIcon, hugeicon};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px,
};

use super::{Modal, Workspace};
use crate::agent::{self, Activity, AgentKind, Launch, Session, Tracking};
use crate::terminal::{self, Core, SpawnSpec};
use crate::terminal_view::{TerminalEvent, TerminalView};
use crate::ui::menu::MenuState;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant, style_button},
    command::CommandItem,
    menu::{Menu, MenuItem},
    switch::Switch,
    theme::UiTheme,
};

/// Everything needed to start (or restart) a session's process.
#[derive(Clone)]
struct Plan {
    program: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
    cwd: PathBuf,
}

/// One running terminal in a project.
pub(super) struct TermSession {
    pub(super) id: usize,
    pub(super) project: usize,
    pub(super) kind: AgentKind,
    pub(super) view: Entity<TerminalView>,
    /// Set only for sessions launched with Claude Code tracking on.
    pub(super) launch_id: Option<String>,
    /// A name chosen by the user; wins over the terminal title.
    pub(super) name: Option<SharedString>,
    /// What was started, for display: the shell, the agent executable, or the command line.
    pub(super) command: SharedString,
    pub(super) started_ms: u64,
    /// Whether the user has seen this session's failed exit (clears its attention).
    /// Each session owns its menus: a menu entity drawn by several tabs or panes is rendered
    /// (and clicked) once per copy, which broke every click as soon as a project had two sessions.
    pub(super) tab_menu: Entity<MenuState>,
    pub(super) pane_menu: Entity<MenuState>,
    exit_seen: bool,
    plan: Plan,
    _sub: Subscription,
}

/// Why a session wants the user. The first is provider-reported, the second a process fact.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Reason {
    NeedsInput(Option<String>),
    Failed(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Attention {
    pub(super) session: usize,
    pub(super) project: usize,
    pub(super) reason: Reason,
}

/// Inputs of the "New session" menu; it is rebuilt only when one of them changes.
#[derive(Clone, PartialEq, Default)]
pub(super) struct NewMenuKey {
    project: Option<usize>,
    has_path: bool,
    claude: bool,
    codex: bool,
    commands: Vec<String>,
}

fn ago(ms: u64) -> String {
    let secs = agent::now_ms().saturating_sub(ms) / 1000;
    match secs {
        0..=4 => "just now".into(),
        5..=59 => format!("{secs}s ago"),
        60..=3599 => format!("{}m ago", secs / 60),
        _ => format!("{}h ago", secs / 3600),
    }
}

impl Workspace {
    pub(super) fn data_dir(&self) -> Option<PathBuf> {
        self.config_path.as_ref().and_then(|p| p.parent()).map(PathBuf::from)
    }

    /// Whether `kind` can be launched for a project with (or without) a folder. A shell falls
    /// back to the home folder; agents need a project folder to work in.
    pub(super) fn launch_ok(&self, kind: AgentKind, has_path: bool) -> bool {
        self.agents.available(kind) && (has_path || matches!(kind, AgentKind::Shell | AgentKind::Custom))
    }

    pub(super) fn observed_for(&self, launch_id: &str) -> Option<&Session> {
        self.observed.iter().find(|s| s.launch.id == launch_id)
    }

    /// Provider-reported data for a session, only once a hook has actually reported.
    fn reported(&self, t: &TermSession) -> Option<&agent::Observed> {
        t.launch_id
            .as_deref()
            .and_then(|l| self.observed_for(l))
            .map(|s| &s.observed)
            .filter(|o| o.last_ms.is_some())
    }

    #[cfg(test)]
    pub(super) fn project_needs_input(&self, id: usize) -> bool {
        self.terminals.iter().filter(|t| t.project == id).any(|t| {
            t.launch_id
                .as_deref()
                .and_then(|l| self.observed_for(l))
                .is_some_and(|s| s.observed.activity == Activity::NeedsInput)
        })
    }

    pub(super) fn project_sessions(&self, project: usize) -> impl Iterator<Item = &TermSession> {
        self.terminals.iter().filter(move |t| t.project == project)
    }

    /// Sessions of `project` whose process is still running.
    pub(super) fn live_sessions(&self, project: usize, cx: &gpui_kit::App) -> usize {
        self.project_sessions(project).filter(|t| t.view.read(cx).exited().is_none()).count()
    }

    pub(super) fn live_total(&self, cx: &gpui_kit::App) -> usize {
        self.terminals.iter().filter(|t| t.view.read(cx).exited().is_none()).count()
    }

    /// Quits at once, or asks first while any process is still running.
    pub(super) fn request_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_total(cx) == 0 {
            self.quit_now = true;
            cx.quit();
        } else {
            self.open_modal(Modal::Quit, window, cx);
        }
    }

    /// The session shown for `project`: the remembered one, else the first.
    pub(super) fn active_session(&self, project: usize) -> Option<&TermSession> {
        self.active
            .get(&project)
            .and_then(|id| self.terminals.iter().find(|t| t.id == *id && t.project == project))
            .or_else(|| self.project_sessions(project).next())
    }

    /// The terminal currently on screen, if any.
    pub(super) fn visible_terminal(&self) -> Option<Entity<TerminalView>> {
        if self.settings.is_some() {
            return None;
        }
        self.active_session(self.selected?).map(|t| t.view.clone())
    }

    fn shell_name(&self) -> String {
        self.shell.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "shell".into())
    }

    /// Tab title: the user's name, else the terminal's own title, else what was started.
    pub(super) fn session_label(&self, t: &TermSession, cx: &gpui_kit::App) -> SharedString {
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

    pub(super) fn launch_agent(&mut self, kind: AgentKind, project_id: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.launch_session(kind, None, project_id, window, cx);
    }

    /// Starts a custom command line in `project_id`'s folder and remembers it for the menu.
    pub(super) fn launch_command(&mut self, line: &str, project_id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        self.launch_session(AgentKind::Custom, Some(line.to_string()), project_id, window, cx);
    }

    fn remember_command(&mut self, line: &str) {
        if !self.remember_commands {
            return;
        }
        self.commands.retain(|c| c != line);
        self.commands.insert(0, line.to_string());
        self.commands.truncate(crate::config::MAX_COMMANDS);
    }

    fn launch_session(
        &mut self,
        kind: AgentKind,
        command: Option<String>,
        project_id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_notice = None;
        let Some(project) = self.project(project_id) else { return };
        let path = project.path.clone();
        if kind != AgentKind::Shell && kind != AgentKind::Custom && path.is_none() {
            self.agent_notice = Some("Add a folder to this project before launching an agent.".into());
            return cx.notify();
        }
        let cwd = path.or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| "/".into());
        let exe = self.agents.path(kind).map(|p| p.to_path_buf());
        if matches!(kind, AgentKind::Claude | AgentKind::Codex) && exe.is_none() {
            self.agent_notice = Some(format!("{} was not found on this Mac.", kind.label()).into());
            return cx.notify();
        }

        // Tracking is opt-in, Claude-only and needs a config directory for its hook log. It is
        // strictly best effort: if it cannot be set up the agent still starts, untracked.
        let launch_id = agent::new_launch_id();
        let mut tracked: Option<(PathBuf, PathBuf)> = None;
        if kind == AgentKind::Claude && self.track_claude {
            if let Some(base) = self.data_dir() {
                match std::env::current_exe().and_then(|exe| agent::write_hooks_settings(&base, &exe)) {
                    Ok(file) => tracked = Some((base, file)),
                    Err(err) => {
                        self.agent_notice =
                            Some(format!("Tracking is unavailable ({err}). Claude Code started without it.").into());
                    }
                }
            }
        }
        if let Some((base, _)) = &tracked {
            let launch = Launch {
                id: launch_id.clone(),
                kind,
                project: cwd.clone(),
                tracked: true,
                started_ms: agent::now_ms(),
            };
            if let Err(err) = agent::write_launch(base, &launch) {
                self.agent_notice =
                    Some(format!("Tracking is unavailable ({err}). Claude Code started without it.").into());
                tracked = None;
            }
        }
        let tracking = tracked.as_ref().map(|(base, file)| Tracking {
            launch_id: &launch_id,
            base_dir: base,
            settings_file: file,
        });
        let args = agent::launch_args(kind, tracking.as_ref());
        let env = agent::launch_env(tracking.as_ref());
        let (program, args) = match (kind, &exe, &command) {
            (AgentKind::Custom, _, Some(line)) => terminal::custom_command(&self.shell, line),
            (_, Some(exe), _) => terminal::agent_command(&self.shell, exe, &args),
            _ => terminal::shell_command(&self.shell),
        };
        let plan = Plan { program, args, env, cwd };
        let display: SharedString = match (kind, &exe, &command) {
            (AgentKind::Custom, _, Some(line)) => line.clone().into(),
            (_, Some(exe), _) => exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into(),
            _ => self.shell_name().into(),
        };

        let view = match self.spawn_view(&plan, display.clone(), window, cx) {
            Ok(view) => view,
            Err(err) => {
                if let Some((base, _)) = &tracked {
                    agent::remove_session(base, &launch_id);
                }
                self.agent_notice = Some(err.into());
                return cx.notify();
            }
        };
        let id = self.next_session;
        self.next_session += 1;
        let sub = self.subscribe_session(&view, id, window, cx);
        self.terminals.push(TermSession {
            id,
            project: project_id,
            kind,
            view,
            launch_id: tracked.is_some().then_some(launch_id),
            name: None,
            command: display,
            started_ms: agent::now_ms(),
            tab_menu: cx.new(|cx| MenuState::new([], cx).width(px(200.))),
            pane_menu: cx.new(|cx| MenuState::new([], cx).width(px(232.))),
            exit_seen: false,
            plan,
            _sub: sub,
        });
        if let (AgentKind::Custom, Some(line)) = (kind, &command) {
            self.remember_command(line);
        }
        match self.pending_split.take() {
            Some(axis) => self.split_with(project_id, axis, id, cx),
            None => self.select_session(project_id, id, cx),
        }
        self.settings = None;
        self.refresh_sessions(cx);
    }

    fn subscribe_session(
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

    fn spawn_view(
        &mut self,
        plan: &Plan,
        label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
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

    // ---- selecting, ordering, renaming ---------------------------------

    pub(super) fn select_session(&mut self, project: usize, session: usize, cx: &mut Context<Self>) {
        // In a split, the tab's session takes the focused pane (or its pane takes focus).
        self.show_in_layout(project, session);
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
    pub(super) fn focus_session(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(project) = self.terminals.iter().find(|t| t.id == id).map(|t| t.project) else { return };
        self.settings = None;
        self.select_session(project, id, cx);
    }

    /// Moves to the next (`+1`) or previous (`-1`) tab of the open project.
    pub(super) fn cycle_session(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(project) = self.selected else { return };
        let ids: Vec<usize> = self.project_sessions(project).map(|t| t.id).collect();
        let Some(cur) = self.active_session(project).and_then(|a| ids.iter().position(|i| *i == a.id)) else { return };
        let next = (cur as isize + step).rem_euclid(ids.len() as isize) as usize;
        self.select_session(project, ids[next], cx);
    }

    /// Swaps a session with its neighbor inside its project's tab order.
    pub(super) fn move_session(&mut self, id: usize, delta: isize, cx: &mut Context<Self>) {
        let Some(project) = self.terminals.iter().find(|t| t.id == id).map(|t| t.project) else { return };
        let slots: Vec<usize> = (0..self.terminals.len()).filter(|i| self.terminals[*i].project == project).collect();
        let Some(pos) = slots.iter().position(|i| self.terminals[*i].id == id) else { return };
        let Some(target) = pos.checked_add_signed(delta).filter(|t| *t < slots.len()) else { return };
        self.terminals.swap(slots[pos], slots[target]);
        self.scroll_tabs = true;
        cx.notify();
    }

    pub(super) fn move_active_session(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        if let Some(id) = self.selected.and_then(|p| self.active_session(p)).map(|t| t.id) {
            self.move_session(id, delta, cx);
        }
    }

    pub(super) fn rename_session(&mut self, id: usize, name: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        if let Some(t) = self.terminals.iter_mut().find(|t| t.id == id) {
            t.name = (!name.is_empty()).then(|| name.to_string().into());
            cx.notify();
        }
    }

    // ---- restarting and closing ----------------------------------------

    pub(super) fn restart_session(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.terminals.iter().position(|t| t.id == id) else { return };
        let plan = self.terminals[i].plan.clone();
        let label = self.terminals[i].view.read(cx).command_label.clone();
        match self.spawn_view(&plan, label, window, cx) {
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
    pub(super) fn request_close_session(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let live = self.terminals.iter().find(|t| t.id == id).is_some_and(|t| t.view.read(cx).exited().is_none());
        if live && self.confirm_close {
            self.open_modal(Modal::CloseSession(id), window, cx);
        } else {
            self.close_session(id, window, cx);
        }
    }

    /// Hangs up the process and removes the session, without asking.
    pub(super) fn close_session(&mut self, id: usize, _: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.terminals.iter().position(|t| t.id == id) else { return };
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
            let siblings: Vec<usize> = self.project_sessions(closed.project).map(|t| t.id).collect();
            if let Some(next) = siblings.get(i.saturating_sub(1).min(siblings.len().saturating_sub(1))) {
                self.active.insert(closed.project, *next);
            }
        }
        self.focus_terminal = true;
        self.refresh_sessions(cx);
        cx.notify();
    }

    pub(super) fn close_active_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        if let Some(id) = self.selected.and_then(|p| self.active_session(p)).map(|t| t.id) {
            self.request_close_session(id, window, cx);
        }
    }

    /// Asks before removing a project that still has running processes (even when the general
    /// "confirm before removing" setting is off); otherwise follows that setting.
    pub(super) fn request_remove_project(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_remove || self.live_sessions(id, cx) > 0 {
            self.open_modal(Modal::Remove(id), window, cx);
        } else {
            self.remove_project(id, cx);
        }
    }

    /// Hangs up every process and removes their hook logs (project removal, app quit).
    pub(super) fn drop_sessions_of(&mut self, project: Option<usize>, cx: &mut Context<Self>) {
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

    pub(super) fn redetect_agents(&mut self, cx: &mut Context<Self>) {
        self.agents = agent::Detected::detect();
        self.rebuild_menus(cx);
        cx.notify();
    }

    // ---- tracking ------------------------------------------------------

    /// Re-reads the hook logs of tracked sessions, every project at once, whatever is on screen.
    /// Only logs whose size or time changed are read (see `agent::refresh_tracked`).
    pub(super) fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(base) = self.data_dir() else { return };
        let ids: Vec<&str> = self.terminals.iter().filter_map(|t| t.launch_id.as_deref()).collect();
        if ids.is_empty() {
            if !self.observed.is_empty() {
                self.observed.clear();
                self.stamps.clear();
                cx.notify();
            }
            return;
        }
        let loaded = agent::refresh_tracked(&base, &ids, &self.observed, &mut self.stamps);
        if loaded != self.observed {
            self.observed = loaded;
            cx.notify();
        }
    }

    fn tracked_running(&self, cx: &gpui_kit::App) -> bool {
        self.terminals.iter().any(|t| t.launch_id.is_some() && t.view.read(cx).exited().is_none())
    }

    /// Quick while an agent is doing something or has said nothing yet, slow once all are idle.
    fn poll_interval(&self, cx: &gpui_kit::App) -> Duration {
        let busy = self.terminals.iter().any(|t| {
            t.launch_id.is_some()
                && t.view.read(cx).exited().is_none()
                && self.reported(t).is_none_or(|o| !matches!(o.activity, Activity::Idle | Activity::Ended))
        });
        Duration::from_millis(if busy { 1500 } else { 5000 })
    }

    /// Polls hook logs while any tracked session is running, in any project and even with
    /// Settings open, so attention is never missed. With none running there is no timer at all.
    pub(super) fn ensure_polling(&mut self, cx: &mut Context<Self>) {
        if self.poll_task.is_some() || !self.tracked_running(cx) {
            return;
        }
        self.poll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let wait = this.update(cx, |t, cx| t.poll_interval(cx)).unwrap_or(Duration::from_secs(5));
                cx.background_executor().timer(wait).await;
                let keep = this
                    .update(cx, |t, cx| {
                        t.refresh_sessions(cx);
                        let keep = t.tracked_running(cx);
                        if !keep {
                            t.poll_task = None;
                        }
                        keep
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    // ---- attention -----------------------------------------------------

    fn compute_attention(&self, cx: &gpui_kit::App) -> Vec<Attention> {
        let mut out = Vec::new();
        for t in &self.terminals {
            let reason = match t.view.read(cx).exited() {
                Some(exit) if exit.code != 0 && !t.exit_seen => Some(Reason::Failed(exit.code)),
                Some(_) => None,
                None => self
                    .reported(t)
                    .filter(|o| o.activity == Activity::NeedsInput)
                    .map(|o| Reason::NeedsInput(o.detail.clone())),
            };
            if let Some(reason) = reason {
                out.push(Attention { session: t.id, project: t.project, reason });
            }
        }
        out
    }

    pub(super) fn project_attention(&self, project: usize) -> usize {
        self.attention.iter().filter(|a| a.project == project).count()
    }

    /// Keeps the attention list and its menu current. Called from render; it only touches the
    /// menu when the list actually changed.
    pub(super) fn sync_attention(&mut self, cx: &mut Context<Self>) {
        // A failed exit the user is looking at counts as seen.
        if self.settings.is_none() {
            for id in self.selected.map(|p| self.visible_sessions(p)).unwrap_or_default() {
                if let Some(t) = self.terminals.iter_mut().find(|t| t.id == id) {
                    t.exit_seen |= t.view.read(cx).exited().is_some();
                }
            }
        }
        let now = self.compute_attention(cx);
        if now == self.attention {
            return;
        }
        let weak = cx.entity().downgrade();
        let items: Vec<MenuItem> = now
            .iter()
            .filter_map(|a| {
                let t = self.terminals.iter().find(|t| t.id == a.session)?;
                let project = self.project(a.project).map(|p| p.name.clone()).unwrap_or_default();
                let (what, icon) = match &a.reason {
                    Reason::NeedsInput(detail) => (
                        match detail {
                            Some(d) => format!("Needs input: {d}"),
                            None => "Needs input".into(),
                        },
                        HugeIcon::BellRing,
                    ),
                    Reason::Failed(code) => (format!("Exited with code {code}"), HugeIcon::SquareTerminal),
                };
                let (weak, id) = (weak.clone(), a.session);
                Some(
                    MenuItem::new(("attention", id), self.session_label(t, cx))
                        .icon(icon)
                        .description(format!("{project} · {what}"))
                        .on_click(move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                            weak.update(cx, |t, cx| t.focus_session(id, cx)).ok();
                        }),
                )
            })
            .collect();
        self.attention = now;
        self.attention_menu.update(cx, |m, cx| m.set_items(items, cx));
    }

    // ---- menus ---------------------------------------------------------

    fn new_menu_key(&self) -> NewMenuKey {
        let project = self.selected.and_then(|id| self.project(id));
        NewMenuKey {
            project: project.map(|p| p.id),
            has_path: project.is_some_and(|p| p.path.is_some()),
            claude: self.agents.claude.is_some(),
            codex: self.agents.codex.is_some(),
            commands: self.commands.clone(),
        }
    }

    /// Rebuilds the "New session" menu when what it depends on changed.
    pub(super) fn sync_new_menu(&mut self, cx: &mut Context<Self>) {
        let key = self.new_menu_key();
        if key == self.new_menu_key {
            return;
        }
        let weak = cx.entity().downgrade();
        let launch = |kind: AgentKind| {
            let weak = weak.clone();
            move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                weak.update(cx, |t, cx| {
                    if let Some(id) = t.selected {
                        t.launch_agent(kind, id, window, cx);
                    }
                })
                .ok();
            }
        };
        let mut items = vec![
            MenuItem::new("ns-shell", "Shell")
                .icon(HugeIcon::SquareTerminal)
                .shortcut(if cfg!(target_os = "macos") { "secondary-t" } else { "ctrl-shift-t" })
                .on_click(launch(AgentKind::Shell)),
        ];
        for (kind, icon, missing) in [
            (AgentKind::Claude, HugeIcon::ClaudeCode, !key.claude),
            (AgentKind::Codex, HugeIcon::Codex, !key.codex),
        ] {
            let mut item = MenuItem::new(("ns", kind as usize), kind.label()).icon(icon);
            if missing {
                item = item.disabled(true).description("Not found on this Mac");
            } else if !key.has_path {
                item = item.disabled(true).description("Add a folder to this project first");
            }
            items.push(item.on_click(launch(kind)));
        }
        items.push(MenuItem::separator());
        for (i, line) in key.commands.iter().enumerate() {
            let (weak, line) = (weak.clone(), line.clone());
            items.push(MenuItem::new(("ns-cmd", i), line.clone()).icon(HugeIcon::ChevronRight).on_click(
                move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                    let line = line.clone();
                    weak.update(cx, |t, cx| {
                        if let Some(id) = t.selected {
                            t.launch_command(&line, id, window, cx);
                        }
                    })
                    .ok();
                },
            ));
        }
        {
            let weak = weak.clone();
            items.push(MenuItem::new("ns-custom", "Command…").icon(HugeIcon::Plus).on_click(
                move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                    weak.update(cx, |t, cx| {
                        if let Some(id) = t.selected {
                            t.open_modal(Modal::Command(id), window, cx);
                        }
                    })
                    .ok();
                },
            ));
        }
        self.new_menu_key = key;
        self.new_menu.update(cx, |m, cx| m.set_items(items, cx));
    }

    /// Loads the context menu of one tab; called right before it opens.
    pub(super) fn load_tab_menu(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(t) = self.terminals.iter().find(|t| t.id == id) else { return };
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
            MenuItem::new("t-rename", "Rename…").icon(HugeIcon::Pencil).on_click(act(|t, id, w, cx| {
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
            MenuItem::new("t-close", if exited { "Close session" } else { "Terminate session…" })
                .icon(HugeIcon::X)
                .on_click(act(|t, id, w, cx| t.request_close_session(id, w, cx))),
        ];
        items.extend(items_tail);
        let menu = t_menu;
        menu.update(cx, |m, cx| m.set_items(items, cx));
    }

    /// Entries of the cross-project session switcher.
    pub(super) fn switcher_items(&self, cx: &gpui_kit::App) -> Vec<CommandItem> {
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
                        .keywords([t.kind.label().to_string(), t.command.to_string(), p.name.to_string()]),
                );
            }
        }
        out
    }

    /// Actual process state, from the PTY. Never provider data.
    fn process_state(&self, t: &TermSession, cx: &gpui_kit::App) -> (String, bool) {
        match t.view.read(cx).exited() {
            Some(e) => (format!("Exited ({})", e.code), false),
            None => ("Running".into(), true),
        }
    }

    // ---- badges --------------------------------------------------------

    /// Compact trailing content of a project row: attention bell and live session count.
    pub(super) fn project_badge(&self, id: usize, cx: &gpui_kit::App) -> Option<gpui_kit::AnyElement> {
        let live = self.live_sessions(id, cx);
        let attention = self.project_attention(id);
        if live == 0 && attention == 0 {
            return None;
        }
        let theme = UiTheme::read(cx);
        let c = &theme.colors;
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .when(attention > 0, |el| {
                    el.child(
                        div()
                            .id(("project-attention", id))
                            .aria_label(format!("{attention} need attention"))
                            .child(hugeicon(HugeIcon::BellRing).size(px(13.)).text_color(c.warning)),
                    )
                })
                .when(live > 0, |el| {
                    el.child(
                        div()
                            .id(("project-live", id))
                            .aria_label(format!("{live} running sessions"))
                            .text_size(theme.text(12.))
                            .text_color(c.muted_foreground)
                            .child(live.to_string()),
                    )
                })
                .into_any_element(),
        )
    }

    // ---- rendering -----------------------------------------------------

    pub(super) fn render_project(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let Some(project) = self.project(id) else { return self.render_empty(None, cx) };
        let has_path = project.path.is_some();
        if self.project_sessions(id).next().is_none() {
            return self.render_launcher(id, has_path, cx);
        }
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let active = self.active_session(id).map(|t| t.id);

        if std::mem::take(&mut self.scroll_tabs) {
            if let Some(ix) = self.project_sessions(id).position(|t| Some(t.id) == active) {
                self.tabs_scroll.scroll_to_item(ix);
            }
        }
        let mut tabs = div()
            .id("session-tabs")
            .flex()
            .items_center()
            .gap(px(2.))
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&self.tabs_scroll);
        let shown = self.visible_sessions(id);
        let split = self.layouts.contains_key(&id);
        for t in self.project_sessions(id) {
            let also_shown = split && shown.contains(&t.id);
            tabs = tabs.child(
                Menu::new(&t.tab_menu, "Session actions")
                    .flex_none()
                    .context_area(self.session_tab(t, Some(t.id) == active, also_shown, cx)),
            );
        }

        let style_theme = theme.clone();
        let new_session = Menu::new(&self.new_menu, "New session")
            .trigger(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(hugeicon(HugeIcon::Plus).size(px(15.)).text_color(c.muted_foreground))
                    .child(hugeicon(HugeIcon::ChevronDown).size(px(11.)).text_color(c.muted_foreground)),
            )
            .trigger_style_with(move |b| style_button(b, false, ButtonVariant::Ghost, ButtonSize::Sm, &style_theme));
        let inspector_open = self.inspector_open;
        let inspector_toggle = self.icon_button(
            "inspector-toggle",
            HugeIcon::PanelRight,
            if inspector_open { "Hide session inspector" } else { "Show session inspector" },
            |t, _, cx| t.toggle_inspector(cx),
            window,
            cx,
        );
        let inspector = if inspector_open { self.active_session(id).map(|t| self.render_inspector(t, cx)) } else { None };

        let panes = self.render_panes(id, cx);
        let zoomed = self.layouts.get(&id).is_some_and(|l| l.zoomed);
        let restore = zoomed.then(|| {
            let style_theme = theme.clone();
            Button::new("restore-panes")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .aria_label("Show all panes")
                .label("Show all panes")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_zoom(cx)))
                .text_color(style_theme.colors.muted_foreground)
        });
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(40.))
                    .px(px(8.))
                    .flex_none()
                    .border_b_1()
                    .border_color(c.border)
                    .child(tabs)
                    .child(div().flex().items_center().gap(px(2.)).flex_none().children(restore).child(new_session).child(inspector_toggle)),
            )
            .when_some(self.agent_notice.clone(), |el, text| el.child(self.notice(text, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(div().id("terminal-area").flex_1().min_w_0().min_h_0().child(panes))
                    .children(inspector),
            )
            .into_any_element()
    }

    /// The optional right-hand panel. Process facts and provider reports are separate sections.
    fn render_inspector(&self, t: &TermSession, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let (state, _) = self.process_state(t, cx);
        let (cols, rows, ..) = t.view.read(cx).core().size();
        let pid = t.view.read(cx).core().pid.map_or("—".to_string(), |p| p.to_string());
        let title = t.view.read(cx).title().map(str::to_string);
        let exited = t.view.read(cx).exited().is_some();

        let section = |name: &'static str| {
            div()
                .pt(px(14.))
                .pb(px(4.))
                .text_size(theme.text(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.muted_foreground)
                .child(name)
        };
        let row = |key: &'static str, value: String| {
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .gap(px(10.))
                .py(px(3.))
                .text_size(theme.text(12.))
                .child(div().flex_none().text_color(c.muted_foreground).child(key))
                .child(div().min_w_0().truncate().child(value))
        };
        let note = |text: &str| {
            div().py(px(3.)).text_size(theme.text(12.)).text_color(c.muted_foreground).child(text.to_string())
        };

        let mut body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .truncate()
                    .text_size(theme.text(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.session_label(t, cx)),
            )
            .child(section("Process"))
            .child(row("State", state))
            .child(row("PID", pid))
            .child(row("Command", t.command.to_string()))
            .child(row("Folder", t.plan.cwd.display().to_string()))
            .child(row("Size", format!("{cols} × {rows}")))
            .child(row("Started", ago(t.started_ms)))
            .when_some(title, |el, title| el.child(row("Title", title)));

        match (t.kind, self.reported(t)) {
            (AgentKind::Shell | AgentKind::Custom, _) => {}
            (AgentKind::Claude, Some(o)) => {
                body = body
                    .child(section("Reported by Claude Code"))
                    .child(row(if exited { "Last activity" } else { "Activity" }, o.activity.label().to_string()))
                    .when_some(o.detail.clone(), |el, d| el.child(row("Detail", d)))
                    .when_some(o.model.clone(), |el, m| el.child(row("Model", m)))
                    .when_some(o.session_id.clone(), |el, s| {
                        el.child(row("Agent session", s.chars().take(8).collect()))
                    })
                    .when_some(o.last_ms, |el, ms| el.child(row("Last report", ago(ms))))
                    .child(note("From Claude Code hooks. Foyer reads no usage, cost or quota data."));
            }
            (AgentKind::Claude, None) if t.launch_id.is_some() => {
                body = body
                    .child(section("Reported by Claude Code"))
                    .child(note("Tracking is on. Nothing has been reported yet."));
            }
            (AgentKind::Claude, None) => {
                body = body.child(section("Reported by Claude Code")).child(note(
                    "Not tracked. Turn on “Track Claude Code sessions” in Settings › Agents; it applies to new sessions.",
                ));
            }
            (AgentKind::Codex, _) => {
                body = body
                    .child(section("Reported by Codex"))
                    .child(note("Codex does not report activity to Foyer. Only process facts are shown."));
            }
        }

        div()
            .id("session-inspector")
            .w(px(252.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .px(px(14.))
            .py(px(10.))
            .border_l_1()
            .border_color(c.border)
            .child(body)
            .into_any_element()
    }

    fn notice(&self, text: SharedString, cx: &mut Context<Self>) -> gpui_kit::Div {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        div()
            .mx(px(12.))
            .mt(px(8.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(c.warning)
            .bg(c.warning.opacity(0.1))
            .text_size(theme.text(13.))
            .child(text)
    }

    fn session_tab(&self, t: &TermSession, active: bool, shown: bool, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let exited = t.view.read(cx).exited();
        let label = self.session_label(t, cx);
        // A dot appears only for something real: a provider report, or a failed exit not yet
        // seen. Untracked sessions and tracked ones that have not reported show none.
        let dot: Option<(Hsla, &str)> = if let Some(o) = self.reported(t).filter(|_| exited.is_none()) {
            Some(match o.activity {
                Activity::NeedsInput => (c.warning.into(), o.activity.label()),
                Activity::Starting | Activity::Working | Activity::Tool => (c.info.into(), o.activity.label()),
                Activity::Idle => (c.success.into(), o.activity.label()),
                Activity::Unknown | Activity::Ended => (c.muted_foreground.into(), o.activity.label()),
            })
        } else {
            exited.filter(|e| e.code != 0 && !t.exit_seen).map(|_| (c.destructive.into(), "Exited with an error"))
        };
        let (project, id) = (t.project, t.id);
        div()
            .id(("session-tab", id))
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .pl(px(10.))
            .pr(px(4.))
            .rounded(px(7.))
            .flex_none()
            .max_w(px(200.))
            .cursor_pointer()
            .text_size(theme.text(13.))
            .when(active, |el| el.bg(c.accent).font_weight(FontWeight::MEDIUM))
            // A session that is on screen in another pane reads as present, not parked.
            .when(!active, |el| el.when(!shown, |el| el.text_color(c.muted_foreground)).hover(|s| s.bg(c.accent.opacity(0.5))))
            .when(exited.is_some(), |el| el.opacity(0.7))
            .aria_label(format!("{} session", t.kind.label()))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, _, cx| this.load_tab_menu(id, cx)))
            .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                this.select_session(project, id, cx);
                if event.click_count() == 2 {
                    this.open_modal(Modal::RenameSession(id), window, cx);
                }
            }))
            .child(
                hugeicon(kind_icon(t.kind))
                    .size(px(14.))
                    .flex_none()
                    .text_color(crate::icons::icon_color(kind_icon(t.kind), theme.mode, if active || shown { c.foreground } else { c.muted_foreground })),
            )
            .when_some(dot, |el, (color, what)| {
                el.child(div().id(("tab-dot", id)).size(px(7.)).flex_none().rounded_full().bg(color).aria_label(what))
            })
            .child(div().min_w_0().truncate().child(label))
            .child(
                div()
                    .id(("close-tab", id))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .flex_none()
                    .rounded(px(5.))
                    .hover(|s| s.bg(c.muted))
                    .aria_label("Close session")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.request_close_session(id, window, cx);
                    }))
                    .child(hugeicon(HugeIcon::X).size(px(13.)).text_color(c.muted_foreground)),
            )
            .into_any_element()
    }

    /// The project page while it has no sessions.
    fn render_launcher(&mut self, id: usize, has_path: bool, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let Some(project) = self.project(id) else { return self.render_empty(None, cx) };
        let (name, path) = (project.name.clone(), project.path.clone());
        let muted = |text: SharedString| div().text_size(theme.text(13.)).text_color(c.muted_foreground).child(text);

        let mut launchers = div().flex().flex_wrap().gap(px(16.));
        for (kind, variant) in [
            (AgentKind::Shell, ButtonVariant::Default),
            (AgentKind::Claude, ButtonVariant::Outline),
            (AgentKind::Codex, ButtonVariant::Outline),
        ] {
            let enabled = self.launch_ok(kind, has_path);
            let caption: SharedString = match kind {
                AgentKind::Shell | AgentKind::Custom => self.shell.display().to_string().into(),
                k => match self.agents.path(k) {
                    Some(p) => p.display().to_string().into(),
                    None => "Not found on this Mac".into(),
                },
            };
            let label = if kind == AgentKind::Shell { "Open shell" } else { kind.label() };
            launchers = launchers.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w(px(188.))
                    .child(
                        Button::new(("launch", kind as usize))
                            .variant(variant)
                            .size(ButtonSize::Default)
                            .disabled(!enabled)
                            .aria_label(format!("Open {} in this project", kind.label()))
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| this.launch_agent(kind, id, window, cx))),
                    )
                    .child(div().truncate().text_size(theme.text(12.)).text_color(c.muted_foreground).child(caption)),
            );
        }

        launchers = launchers.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .w(px(188.))
                .child(
                    Button::new("launch-command")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Default)
                        .aria_label("Run a command in this project")
                        .label("Command…")
                        .on_click(cx.listener(move |this, _, window, cx| this.open_modal(Modal::Command(id), window, cx))),
                )
                .child(div().truncate().text_size(theme.text(12.)).text_color(c.muted_foreground).child("Any command line")),
        );

        div()
            .id("project-scroll")
            .flex_1()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .max_w(px(720.))
                    .mx_auto()
                    .px(px(24.))
                    .py(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(theme.text(20.)).font_weight(FontWeight::SEMIBOLD).child(name))
                            .when_some(path.as_ref(), |el, p| el.child(muted(p.display().to_string().into()))),
                    )
                    .when_some(self.agent_notice.clone(), |el, text| {
                        el.child(self.notice(text, cx).mx(px(0.)).mt(px(0.)))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .text_size(theme.text(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(c.muted_foreground)
                                    .child("Start a session"),
                            )
                            .child(launchers)
                            .child(muted(
                                if has_path {
                                    "Sessions run inside Foyer, in this project's folder. Each one is an independent terminal."
                                } else {
                                    "This project has no folder, so a shell opens in your home folder and agents are unavailable."
                                }
                                .into(),
                            )),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_agent_settings(
        &mut self,
        row: &dyn Fn(SharedString, SharedString, gpui_kit::AnyElement) -> gpui_kit::Div,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let found = |p: Option<&std::path::Path>| -> SharedString {
            match p {
                Some(p) => p.display().to_string().into(),
                None => "Not found. Install it, then re-detect.".into(),
            }
        };
        div()
            .child(row(
                "Terminal".into(),
                format!(
                    "Sessions run inside Foyer on a real PTY, in the project's folder, through your login shell ({}). \
                     Claude Code and Codex are started unmodified, so their sign-in, permissions and usage limits are exactly what they are in any terminal.",
                    self.shell.display()
                )
                .into(),
                div().into_any_element(),
            ))
            .child(row(
                "Track Claude Code sessions".into(),
                "Optional. Shows model and activity (running, idle, needs input) on the session tab of Claude Code sessions \
                 started from Foyer. Foyer passes its own hooks file with --settings; your Claude Code settings are never \
                 modified, and prompts and tool inputs are not recorded. Sessions work the same with this off."
                    .into(),
                Switch::new("track-claude")
                    .aria_label("Track Claude Code sessions")
                    .checked(self.track_claude)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.track_claude = *v;
                        cx.notify();
                    }))
                    .into_any_element(),
            ))
            .child(row(
                "Claude Code".into(),
                found(self.agents.claude.as_deref()),
                Button::new("redetect")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .label("Re-detect")
                    .on_click(cx.listener(|this, _, _, cx| this.redetect_agents(cx)))
                    .into_any_element(),
            ))
            .child(row("Codex".into(), found(self.agents.codex.as_deref()), div().into_any_element()))
    }
}

pub(super) fn kind_icon(kind: AgentKind) -> HugeIcon {
    match kind {
        AgentKind::Claude => HugeIcon::ClaudeCode,
        AgentKind::Codex => HugeIcon::Codex,
        AgentKind::Shell | AgentKind::Custom => HugeIcon::SquareTerminal,
    }
}
