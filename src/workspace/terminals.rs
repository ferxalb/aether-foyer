//! Terminal sessions of a project: launching shells and agent CLIs in real PTYs, the compact
//! session tabs, and the optional Claude Code tracking layered on top.
//!
//! Running a process never depends on tracking. A tracked session merely has a launch id
//! that links it to the hook log; every other session is a plain terminal with no status.

use std::{path::PathBuf, time::Duration};

use crate::icons::{HugeIcon, hugeicon};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Window, div, prelude::FluentBuilder as _, px,
};

use super::Workspace;
use crate::agent::{self, Activity, AgentKind, Launch, Session, Tracking};
use crate::terminal::{self, Core, SpawnSpec};
use crate::terminal_view::{TerminalEvent, TerminalView};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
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

impl Plan {
    fn label(&self) -> SharedString {
        let mut parts = vec![self.program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()];
        parts.extend(self.args.iter().take(3).cloned());
        parts.join(" ").into()
    }
}

/// One running terminal in a project.
pub(super) struct TermSession {
    pub(super) id: usize,
    pub(super) project: usize,
    pub(super) kind: AgentKind,
    pub(super) view: Entity<TerminalView>,
    /// Set only for sessions launched with Claude Code tracking on.
    pub(super) launch_id: Option<String>,
    plan: Plan,
    _sub: Subscription,
}

impl Workspace {
    pub(super) fn data_dir(&self) -> Option<PathBuf> {
        self.config_path.as_ref().and_then(|p| p.parent()).map(PathBuf::from)
    }

    /// Whether `kind` can be launched for a project with (or without) a folder. A shell falls
    /// back to the home folder; agents need a project folder to work in.
    pub(super) fn launch_ok(&self, kind: AgentKind, has_path: bool) -> bool {
        self.agents.available(kind) && (has_path || kind == AgentKind::Shell)
    }

    pub(super) fn observed_for(&self, launch_id: &str) -> Option<&Session> {
        self.observed.iter().find(|s| s.launch.id == launch_id)
    }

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

    pub(super) fn launch_agent(
        &mut self,
        kind: AgentKind,
        project_id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_notice = None;
        let Some(project) = self.project(project_id) else { return };
        let path = project.path.clone();
        if kind != AgentKind::Shell && path.is_none() {
            self.agent_notice = Some("Add a folder to this project before launching an agent.".into());
            return cx.notify();
        }
        let cwd = path.or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| "/".into());
        let exe = self.agents.path(kind).map(|p| p.to_path_buf());
        if kind != AgentKind::Shell && exe.is_none() {
            self.agent_notice = Some(format!("{} was not found on this Mac.", kind.label()).into());
            return cx.notify();
        }

        // Tracking is opt-in, Claude-only and needs a config directory for its hook log.
        let launch_id = agent::new_launch_id();
        let mut tracked: Option<(PathBuf, PathBuf)> = None;
        if kind == AgentKind::Claude && self.track_claude {
            if let Some(base) = self.data_dir() {
                match std::env::current_exe().and_then(|exe| agent::write_hooks_settings(&base, &exe)) {
                    Ok(file) => tracked = Some((base, file)),
                    Err(err) => {
                        self.agent_notice = Some(format!("Could not prepare tracking: {err}").into());
                        return cx.notify();
                    }
                }
            }
        }
        let tracking = tracked.as_ref().map(|(base, file)| Tracking {
            launch_id: &launch_id,
            base_dir: base,
            settings_file: file,
        });
        let args = agent::launch_args(kind, tracking.as_ref());
        let env = agent::launch_env(tracking.as_ref());
        let (program, args) = match &exe {
            Some(exe) => terminal::agent_command(&self.shell, exe, &args),
            None => terminal::shell_command(&self.shell),
        };
        let plan = Plan { program, args, env, cwd: cwd.clone() };

        if let Some((base, _)) = &tracked {
            let launch = Launch {
                id: launch_id.clone(),
                kind,
                project: cwd,
                tracked: true,
                started_ms: agent::now_ms(),
            };
            if let Err(err) = agent::write_launch(base, &launch) {
                self.agent_notice = Some(format!("Could not record the session: {err}").into());
                return cx.notify();
            }
        }
        let label = if kind == AgentKind::Shell { SharedString::from(self.shell_name()) } else { plan.label() };
        let view = match self.spawn_view(&plan, label, window, cx) {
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
        let sub = cx.subscribe_in(&view, window, move |this, _, event, window, cx| match event {
            TerminalEvent::Changed => {
                this.refresh_sessions(cx);
                cx.notify();
            }
            TerminalEvent::Restart => this.restart_session(id, window, cx),
            TerminalEvent::Close => this.close_session(id, window, cx),
        });
        self.terminals.push(TermSession {
            id,
            project: project_id,
            kind,
            view,
            launch_id: tracked.is_some().then_some(launch_id),
            plan,
            _sub: sub,
        });
        self.select_session(project_id, id, cx);
        self.settings = None;
        self.refresh_sessions(cx);
    }

    fn shell_name(&self) -> String {
        self.shell.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "shell".into())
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

    pub(super) fn select_session(&mut self, project: usize, session: usize, cx: &mut Context<Self>) {
        self.active.insert(project, session);
        self.selected = Some(project);
        self.focus_terminal = true;
        cx.notify();
    }

    /// Moves to the next (`+1`) or previous (`-1`) tab of the open project.
    pub(super) fn cycle_session(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(project) = self.selected else { return };
        let ids: Vec<usize> = self.project_sessions(project).map(|t| t.id).collect();
        let Some(cur) = self.active_session(project).and_then(|a| ids.iter().position(|i| *i == a.id)) else { return };
        let next = (cur as isize + step).rem_euclid(ids.len() as isize) as usize;
        self.select_session(project, ids[next], cx);
    }

    pub(super) fn restart_session(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.terminals.iter().position(|t| t.id == id) else { return };
        let plan = self.terminals[i].plan.clone();
        let label = self.terminals[i].view.read(cx).command_label.clone();
        match self.spawn_view(&plan, label, window, cx) {
            Ok(view) => {
                let sub = cx.subscribe_in(&view, window, move |this, _, event, window, cx| match event {
                    TerminalEvent::Changed => cx.notify(),
                    TerminalEvent::Restart => this.restart_session(id, window, cx),
                    TerminalEvent::Close => this.close_session(id, window, cx),
                });
                let t = &mut self.terminals[i];
                t.view = view;
                t._sub = sub;
                let project = t.project;
                self.select_session(project, id, cx);
            }
            Err(err) => {
                self.agent_notice = Some(err.into());
                cx.notify();
            }
        }
    }

    pub(super) fn close_session(&mut self, id: usize, _: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.terminals.iter().position(|t| t.id == id) else { return };
        let closed = self.terminals.remove(i);
        // Dropping the session hangs up its process.
        closed.view.read(cx).core().kill();
        if let (Some(base), Some(launch)) = (self.data_dir(), closed.launch_id.as_deref()) {
            agent::remove_session(&base, launch);
        }
        if self.active.get(&closed.project) == Some(&id) {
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
            self.close_session(id, window, cx);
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
        if let Some(p) = project {
            self.active.remove(&p);
        }
        cx.notify();
    }

    pub(super) fn redetect_agents(&mut self, cx: &mut Context<Self>) {
        self.agents = agent::Detected::detect();
        self.rebuild_menus(cx);
        cx.notify();
    }

    /// Re-reads the hook logs of tracked sessions. Cheap; called on window activation, on
    /// launch, and by the poll while a tracked session of the open project is running.
    pub(super) fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(base) = self.data_dir() else { return };
        if self.terminals.iter().all(|t| t.launch_id.is_none()) && self.observed.is_empty() {
            return;
        }
        let loaded = agent::load_sessions(&base);
        if loaded != self.observed {
            self.observed = loaded;
            cx.notify();
        }
    }

    fn wants_polling(&self, cx: &gpui_kit::App) -> bool {
        if self.settings.is_some() {
            return false;
        }
        let Some(project) = self.selected else { return false };
        self.project_sessions(project)
            .any(|t| t.launch_id.is_some() && t.view.read(cx).exited().is_none())
    }

    /// Polls hook logs only while the open project has a running tracked session, so an idle
    /// app (no tracked agent running) keeps zero timers.
    pub(super) fn ensure_polling(&mut self, cx: &mut Context<Self>) {
        if self.poll_task.is_some() || !self.wants_polling(cx) {
            return;
        }
        self.poll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(1500)).await;
                let keep = this
                    .update(cx, |t, cx| {
                        t.refresh_sessions(cx);
                        let keep = t.wants_polling(cx);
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

        let mut tabs = div().flex().items_center().gap(px(2.)).min_w_0().overflow_hidden();
        for t in self.project_sessions(id) {
            tabs = tabs.child(self.session_tab(t, Some(t.id) == active, cx));
        }
        let mut add = div().flex().items_center().gap(px(2.)).flex_none();
        add = add.child(self.icon_button(
            "new-shell",
            HugeIcon::SquareTerminal,
            "New shell",
            move |t, w, cx| t.launch_agent(AgentKind::Shell, id, w, cx),
            window,
            cx,
        ));
        if self.launch_ok(AgentKind::Claude, has_path) {
            add = add.child(self.icon_button(
                "new-claude",
                HugeIcon::Sparkles,
                "New Claude Code session",
                move |t, w, cx| t.launch_agent(AgentKind::Claude, id, w, cx),
                window,
                cx,
            ));
        }
        if self.launch_ok(AgentKind::Codex, has_path) {
            add = add.child(self.icon_button(
                "new-codex",
                HugeIcon::Bot,
                "New Codex session",
                move |t, w, cx| t.launch_agent(AgentKind::Codex, id, w, cx),
                window,
                cx,
            ));
        }

        let view = self.active_session(id).map(|t| t.view.clone());
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .h(px(40.))
                    .px(px(8.))
                    .flex_none()
                    .border_b_1()
                    .border_color(c.border)
                    .child(tabs)
                    .child(add),
            )
            .when_some(self.agent_notice.clone(), |el, text| el.child(self.notice(text, cx)))
            .child(div().id("terminal-area").flex_1().min_h_0().children(view))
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

    fn session_tab(&self, t: &TermSession, active: bool, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let view = t.view.read(cx);
        let exited = view.exited().is_some();
        let label: SharedString = view
            .title()
            .map(|s| SharedString::from(s.to_string()))
            .unwrap_or_else(|| t.kind.label().into());
        // A dot appears only when a hook actually reported something. Untracked sessions and
        // tracked ones that have not reported yet show none; nothing is guessed.
        let dot = t
            .launch_id
            .as_deref()
            .and_then(|l| self.observed_for(l))
            .filter(|s| s.observed.last_ms.is_some())
            .map(|s| match s.observed.activity {
                Activity::NeedsInput => (c.warning, s.observed.activity.label()),
                Activity::Starting | Activity::Working | Activity::Tool => (c.info, s.observed.activity.label()),
                Activity::Idle => (c.success, s.observed.activity.label()),
                Activity::Unknown | Activity::Ended => (c.muted_foreground, s.observed.activity.label()),
            });
        let icon = match t.kind {
            AgentKind::Claude => HugeIcon::Sparkles,
            AgentKind::Codex => HugeIcon::Bot,
            AgentKind::Shell => HugeIcon::SquareTerminal,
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
            .when(!active, |el| el.text_color(c.muted_foreground).hover(|s| s.bg(c.accent.opacity(0.5))))
            .when(exited, |el| el.opacity(0.7))
            .aria_label(format!("{} session", t.kind.label()))
            .on_click(cx.listener(move |this, _, _, cx| this.select_session(project, id, cx)))
            .child(hugeicon(icon).size(px(14.)).flex_none())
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
                        this.close_session(id, window, cx);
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
                AgentKind::Shell => self.shell.display().to_string().into(),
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
