//! Project detail view (agent launch actions + sessions) and the agent plumbing behind it.

use std::{path::PathBuf, time::Duration};

use gpui_icons::{LucideIcon, lucide};
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};

use super::Workspace;
use crate::agent::{self, Activity, AgentKind, Launch, Session, Tracking};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    menu::{Menu, MenuItem, MenuState},
    switch::Switch,
    theme::UiTheme,
};

/// A session read from disk plus its retained context menu.
pub(super) struct SessionView {
    pub(super) session: Session,
    pub(super) menu: Entity<MenuState>,
    /// Which menu entries are enabled: (has terminal, has session id).
    key: (bool, bool),
}

impl Workspace {
    pub(super) fn data_dir(&self) -> Option<PathBuf> {
        self.config_path.as_ref().and_then(|p| p.parent()).map(PathBuf::from)
    }

    /// Whether `kind` can be launched for a project with (or without) a folder.
    pub(super) fn launch_ok(&self, kind: AgentKind, has_path: bool) -> bool {
        has_path && self.agents.available(kind) && self.data_dir().is_some()
    }

    pub(super) fn project_needs_input(&self, id: usize) -> bool {
        let Some(path) = self.project(id).and_then(|p| p.path.as_ref()) else { return false };
        self.sessions.iter().any(|s| {
            &s.session.launch.project == path && s.session.observed.activity == Activity::NeedsInput
        })
    }

    pub(super) fn launch_agent(&mut self, kind: AgentKind, project_id: usize, cx: &mut Context<Self>) {
        self.agent_notice = None;
        let Some(project) = self.project(project_id).and_then(|p| p.path.clone()) else {
            self.agent_notice = Some("Add a folder to this project before launching an agent.".into());
            return cx.notify();
        };
        let Some(base) = self.data_dir() else {
            self.agent_notice = Some("Launching needs a saved configuration directory.".into());
            return cx.notify();
        };
        let exe = self.agents.path(kind).map(|p| p.to_path_buf());
        if kind != AgentKind::Shell && exe.is_none() {
            self.agent_notice = Some(format!("{} was not found on this Mac.", kind.label()).into());
            return cx.notify();
        }
        let id = agent::new_launch_id();
        let tracked = kind == AgentKind::Claude && self.track_claude;
        let settings = if tracked {
            match std::env::current_exe().and_then(|exe| agent::write_hooks_settings(&base, &exe)) {
                Ok(file) => Some(file),
                Err(err) => {
                    self.agent_notice = Some(format!("Could not prepare tracking: {err}").into());
                    return cx.notify();
                }
            }
        } else {
            None
        };
        let tracking = settings.as_ref().map(|file| Tracking {
            launch_id: &id,
            base_dir: &base,
            settings_file: file,
        });
        let command = agent::build_command(kind, &project, exe.as_deref(), tracking.as_ref());
        let launch = Launch { id: id.clone(), kind, project, tracked, started_ms: agent::now_ms() };
        if let Err(err) = agent::write_launch(&base, &launch) {
            self.agent_notice = Some(format!("Could not record the session: {err}").into());
            return cx.notify();
        }
        self.refresh_sessions(cx);
        let launcher = self.launcher;
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { launcher(&command) }).await;
            this.update(cx, |t, cx| t.finish_launch(&id, result, cx)).ok();
        })
        .detach();
    }

    fn finish_launch(&mut self, id: &str, result: Result<String, String>, cx: &mut Context<Self>) {
        if let Some(base) = self.data_dir() {
            match result {
                Ok(tty) => {
                    agent::record_tty(&base, id, &tty).ok();
                }
                Err(err) => {
                    agent::remove_session(&base, id);
                    self.agent_notice = Some(format!("Could not open Terminal: {err}").into());
                }
            }
        }
        self.refresh_sessions(cx);
        cx.notify();
    }

    pub(super) fn open_session_terminal(&mut self, launch_id: &str, cx: &mut Context<Self>) {
        let Some(tty) = self
            .sessions
            .iter()
            .find(|s| s.session.launch.id == launch_id)
            .and_then(|s| s.session.observed.tty.clone())
        else {
            return;
        };
        self.agent_notice = None;
        let focuser = self.focuser;
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { focuser(&tty) }).await;
            this.update(cx, |t, cx| {
                t.agent_notice = match result {
                    Ok(true) => None,
                    Ok(false) => Some("That Terminal tab has been closed.".into()),
                    Err(err) => Some(format!("Could not reach Terminal: {err}").into()),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn forget_session(&mut self, launch_id: &str, cx: &mut Context<Self>) {
        if let Some(base) = self.data_dir() {
            agent::remove_session(&base, launch_id);
        }
        self.refresh_sessions(cx);
    }

    pub(super) fn redetect_agents(&mut self, cx: &mut Context<Self>) {
        self.agents = agent::Detected::detect();
        self.rebuild_menus(cx);
        cx.notify();
    }

    /// Re-reads session logs. Cheap; called on window activation, after launches, and
    /// by the poll while a tracked session of the open project is live.
    pub(super) fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(base) = self.data_dir() else { return };
        let loaded = agent::load_sessions(&base);
        let unchanged = loaded.len() == self.sessions.len()
            && loaded.iter().zip(&self.sessions).all(|(a, b)| *a == b.session);
        if unchanged {
            return;
        }
        let mut old: Vec<SessionView> = std::mem::take(&mut self.sessions);
        let mut next = Vec::with_capacity(loaded.len());
        for session in loaded {
            let key = (session.observed.tty.is_some(), session.observed.session_id.is_some());
            let existing = old.iter().position(|v| v.session.launch.id == session.launch.id);
            let view = match existing.map(|i| old.swap_remove(i)) {
                Some(mut v) => {
                    if v.key != key {
                        let items = self.session_menu_items(&session, key, cx);
                        v.menu.update(cx, |m, cx| m.set_items(items, cx));
                        v.key = key;
                    }
                    v.session = session;
                    v
                }
                None => {
                    let items = self.session_menu_items(&session, key, cx);
                    let menu = cx.new(|cx| MenuState::new(items, cx).width(px(216.)));
                    SessionView { session, menu, key }
                }
            };
            next.push(view);
        }
        self.sessions = next;
        cx.notify();
    }

    fn session_menu_items(&self, session: &Session, key: (bool, bool), cx: &mut Context<Self>) -> Vec<MenuItem> {
        let weak = cx.entity().downgrade();
        let launch_id = session.launch.id.clone();
        let act = move |f: fn(&mut Workspace, &str, &mut Context<Workspace>)| {
            let weak: WeakEntity<Workspace> = weak.clone();
            let id = launch_id.clone();
            move |_: &_, _: &mut Window, cx: &mut App| {
                weak.update(cx, |t, cx| f(t, &id, cx)).ok();
            }
        };
        let session_id = session.observed.session_id.clone();
        let dir = session.launch.project.clone();
        let dir_for_reveal = dir.clone();
        vec![
            MenuItem::new("open-terminal", "Open terminal")
                .icon(LucideIcon::SquareTerminal)
                .disabled(!key.0)
                .on_click(act(|t, id, cx| t.open_session_terminal(id, cx))),
            MenuItem::separator(),
            MenuItem::new("copy-id", "Copy session ID")
                .icon(LucideIcon::Copy)
                .disabled(!key.1)
                .on_click(move |_: &_, _: &mut Window, cx: &mut App| {
                    if let Some(id) = &session_id {
                        cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
                    }
                }),
            MenuItem::new("copy-dir", "Copy working directory")
                .icon(LucideIcon::Copy)
                .on_click(move |_: &_, _: &mut Window, cx: &mut App| {
                    cx.write_to_clipboard(ClipboardItem::new_string(dir.display().to_string()));
                }),
            MenuItem::new("reveal", "Reveal in Finder")
                .icon(LucideIcon::ExternalLink)
                .on_click(move |_: &_, _: &mut Window, cx: &mut App| cx.reveal_path(&dir_for_reveal)),
            MenuItem::separator(),
            MenuItem::new("forget", "Forget session")
                .icon(LucideIcon::Trash2)
                .on_click(act(|t, id, cx| t.forget_session(id, cx))),
        ]
    }

    fn wants_polling(&self) -> bool {
        if self.settings.is_some() {
            return false;
        }
        let Some(path) = self.selected.and_then(|id| self.project(id)).and_then(|p| p.path.as_ref()) else {
            return false;
        };
        let now = agent::now_ms();
        self.sessions.iter().any(|s| &s.session.launch.project == path && s.session.is_live(now))
    }

    /// Polls session logs only while the open project has a live tracked session, so an
    /// idle app (no tracked agent running) keeps zero timers.
    pub(super) fn ensure_polling(&mut self, cx: &mut Context<Self>) {
        if self.poll_task.is_some() || !self.wants_polling() {
            return;
        }
        self.poll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(1500)).await;
                let keep = this
                    .update(cx, |t, cx| {
                        t.refresh_sessions(cx);
                        let keep = t.wants_polling();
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

    pub(super) fn render_project(&mut self, id: usize, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let Some(project) = self.project(id) else { return self.render_empty(None, cx) };
        let name = project.name.clone();
        let path = project.path.clone();
        let now = agent::now_ms();

        let muted = |text: SharedString| {
            div().text_size(theme.text(13.)).text_color(c.muted_foreground).child(text)
        };
        let section = |title: &'static str| {
            div()
                .text_size(theme.text(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.muted_foreground)
                .child(title)
        };

        let mut launchers = div().flex().flex_wrap().gap(px(16.));
        for (kind, variant) in [
            (AgentKind::Claude, ButtonVariant::Default),
            (AgentKind::Codex, ButtonVariant::Outline),
            (AgentKind::Shell, ButtonVariant::Outline),
        ] {
            let enabled = self.launch_ok(kind, path.is_some());
            let caption: SharedString = match kind {
                AgentKind::Shell => "Default shell in Terminal".into(),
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
                            .aria_label(format!("Launch {} in Terminal", kind.label()))
                            .label(label)
                            .on_click(cx.listener(move |this, _, _, cx| this.launch_agent(kind, id, cx))),
                    )
                    .child(div().truncate().text_size(theme.text(12.)).text_color(c.muted_foreground).child(caption)),
            );
        }

        let mut sessions = div().flex().flex_col().gap(px(10.));
        let views: Vec<_> = match &path {
            Some(p) => self.sessions.iter().filter(|v| &v.session.launch.project == p).collect(),
            None => Vec::new(),
        };
        if views.is_empty() {
            sessions = sessions.child(muted(
                if path.is_some() {
                    "No sessions yet. Launch an agent or a shell to start one in this folder."
                } else {
                    "This project has no folder. Open a folder as a project to launch agents."
                }
                .into(),
            ));
        }
        for v in views {
            sessions = sessions.child(self.session_card(v, now, cx));
        }

        let tracking_hint = (!self.track_claude).then(|| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(muted("Claude Code tracking is off, so Claude sessions show no model or activity.".into()))
                .child(
                    Button::new("enable-tracking")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .label("Agent settings")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings = Some(super::Section::Agents);
                            cx.notify();
                        })),
                )
        });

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
                            .child(
                                div()
                                    .text_size(theme.text(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            )
                            .when_some(path.as_ref(), |el, p| {
                                el.child(muted(p.display().to_string().into()))
                            }),
                    )
                    .when_some(self.agent_notice.clone(), |el, text| {
                        el.child(
                            div()
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(c.warning)
                                .bg(c.warning.opacity(0.1))
                                .text_size(theme.text(13.))
                                .child(text),
                        )
                    })
                    .child(div().flex().flex_col().gap(px(10.)).child(section("Launch")).child(launchers))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(section("Sessions"))
                                    .child(
                                        Button::new("refresh-sessions")
                                            .variant(ButtonVariant::Ghost)
                                            .size(ButtonSize::Sm)
                                            .label("Refresh")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.agents = agent::Detected::detect();
                                                this.refresh_sessions(cx);
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .when_some(tracking_hint, |el, hint| el.child(hint))
                            .child(sessions),
                    ),
            )
            .into_any_element()
    }

    fn session_card(&self, v: &SessionView, now: u64, cx: &mut Context<Self>) -> gpui_kit::Div {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let s = &v.session;
        let o = &s.observed;
        let launch_id = s.launch.id.clone();
        let tracked = s.launch.tracked;

        let (dot, state_label) = if !tracked {
            (c.muted_foreground, "Not tracked")
        } else {
            let color = match o.activity {
                Activity::NeedsInput => c.warning,
                Activity::Starting | Activity::Working | Activity::Tool => c.info,
                Activity::Idle => c.success,
                Activity::Unknown | Activity::Ended => c.muted_foreground,
            };
            (color, o.activity.label())
        };

        let short = o
            .session_id
            .as_deref()
            .map(|id| id.chars().take(8).collect::<String>())
            .unwrap_or_else(|| "starting".to_string());
        let icon = match s.launch.kind {
            AgentKind::Claude => LucideIcon::Sparkles,
            AgentKind::Codex => LucideIcon::Bot,
            AgentKind::Shell => LucideIcon::SquareTerminal,
        };

        let mut facts: Vec<String> = Vec::new();
        if tracked {
            facts.push(match &o.model {
                Some(m) => format!("Model {m}"),
                None => "Model not reported".into(),
            });
            if let (Activity::Tool, Some(tool)) = (o.activity, &o.detail) {
                facts.push(format!("Tool {tool}"));
            }
            if let (Activity::Ended, Some(reason)) = (o.activity, &o.detail) {
                facts.push(format!("Ended: {reason}"));
            }
            facts.push(match o.last_ms {
                Some(ms) => format!("Last observed {}", agent::ago(now, ms)),
                None => "Waiting for the first event from Claude Code".into(),
            });
        }
        facts.push(format!("Launched {}", agent::ago(now, s.launch.started_ms)));
        if o.tty.is_none() {
            facts.push("Terminal tab unknown".into());
        }

        let needs_input = tracked && o.activity == Activity::NeedsInput;
        let can_open = o.tty.is_some();
        let open_id = launch_id.clone();
        let respond_id = launch_id.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(if needs_input { c.warning } else { c.border })
            .bg(c.card)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(lucide(icon).size(px(16.)).text_color(c.muted_foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(theme.text(14.))
                            .child(div().font_weight(FontWeight::MEDIUM).child(s.launch.kind.label()))
                            .child(div().text_color(c.muted_foreground).child(short))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .text_size(theme.text(12.))
                                    .text_color(c.muted_foreground)
                                    .child(div().size(px(8.)).rounded_full().bg(dot))
                                    .child(state_label),
                            ),
                    )
                    .child(
                        Button::new(("open-terminal", s.launch.started_ms as usize))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .disabled(!can_open)
                            .label("Open terminal")
                            .on_click(cx.listener(move |this, _, _, cx| this.open_session_terminal(&open_id, cx))),
                    )
                    .child(
                        Menu::new(&v.menu, "Session actions")
                            .trigger(lucide(LucideIcon::Ellipsis).size(px(16.)).text_color(c.muted_foreground)),
                    ),
            )
            .child(
                div()
                    .text_size(theme.text(12.))
                    .text_color(c.muted_foreground)
                    .child(facts.join("  ·  ")),
            )
            .when(!tracked, |el| {
                el.child(
                    div()
                        .text_size(theme.text(12.))
                        .text_color(c.muted_foreground)
                        .child("Foyer only knows this session was launched; it has no activity data for it."),
                )
            })
            .when(needs_input, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .bg(c.warning.opacity(0.12))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(theme.text(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child("Needs your input"),
                                )
                                .child(
                                    div()
                                        .text_size(theme.text(12.))
                                        .text_color(c.muted_foreground)
                                        .child(o.detail.clone().unwrap_or_default()),
                                ),
                        )
                        .child(
                            Button::new(("respond", s.launch.started_ms as usize))
                                .size(ButtonSize::Sm)
                                .disabled(!can_open)
                                .label("Respond in Terminal")
                                .on_click(cx.listener(move |this, _, _, cx| this.open_session_terminal(&respond_id, cx))),
                        ),
                )
            })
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
                "Track Claude Code sessions".into(),
                "Opt in to show model, activity and permission requests for Claude Code sessions launched from Foyer. \
                 Foyer passes its own hooks file with --settings; your Claude Code settings are never modified. \
                 Prompts and tool inputs are not recorded."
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
            .child(row(
                "Terminal".into(),
                "Agents and shells open in Terminal.app, in the project's folder. macOS asks once to let Foyer control Terminal."
                    .into(),
                div().into_any_element(),
            ))
    }
}
