//! The project page and its two views: the native work surface (default) and the existing
//! terminals (tabs, splits, launcher). Also the hooks the workspace needs around them: the
//! view switch in the header, work sessions in the sidebar, palette entries and focus.
//!
//! The terminals view is unchanged; it is shown whenever a terminal session is selected.

use super::*;
use crate::ui::sidebar::Sidebar;
use crate::work::{SessionStatus, ids::SessionId};
use work::{NewWorkSession, ProjectContext, ToggleWorkTerminal, WorkEvent, WorkSurface};

/// Work sessions listed per project in the sidebar; the rest are in the palette (Work history).
const SIDEBAR_SESSIONS: usize = 6;

impl Workspace {
    pub(super) fn create_work(window: &mut Window, cx: &mut Context<Self>) -> Entity<WorkSurface> {
        work::bind_keys(cx);
        cx.new(|cx| WorkSurface::new(window, cx))
    }

    pub(super) fn subscribe_work(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            &self.work,
            window,
            |this, _, event, window, cx| match event {
                WorkEvent::StatusChanged => cx.notify(),
                WorkEvent::OpenInTerminal { project, line } => {
                    let line = line.clone();
                    this.launch_command(&line, *project, window, cx);
                }
                WorkEvent::OpenAgentSettings => {
                    this.settings = Some(Section::Agents);
                    this.usage.open = false;
                    cx.notify();
                }
            },
        )
    }

    /// True while the selected project shows its work surface (no settings or usage on top).
    pub(super) fn work_visible(&self, cx: &App) -> bool {
        self.settings.is_none()
            && !self.usage.open
            && self.selected.is_some_and(|id| {
                self.project(id).is_some() && !self.work.read(cx).shows_terminals(id)
            })
    }

    /// Gives the composer the keyboard when the work surface is on screen.
    pub(super) fn focus_work(&self, cx: &mut App) -> bool {
        if !self.work_visible(cx) {
            return false;
        }
        self.work.update(cx, |work, cx| work.request_focus(cx));
        true
    }

    /// The composer must not keep the keyboard once it is off screen (settings, usage, the
    /// terminals view): focus on an unrendered element would swallow every shortcut.
    pub(super) fn release_hidden_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.work_visible(cx) && self.work.read(cx).composer_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
    }

    pub(super) fn set_project_view(
        &mut self,
        project: usize,
        terminals: bool,
        cx: &mut Context<Self>,
    ) {
        self.work.update(cx, |work, cx| {
            work.show_terminals(project, terminals);
            cx.notify();
        });
        self.focus_terminal = true;
        cx.notify();
    }

    pub(super) fn render_project_page(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let terminals = self.work.read(cx).shows_terminals(id);
        let body = if terminals {
            self.render_project(id, window, cx)
        } else {
            self.render_work_view(id, cx)
        };
        div()
            .id("project-page")
            .key_context("ProjectPage")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .on_action(cx.listener(move |this, _: &ToggleWorkTerminal, _, cx| {
                let terminals = this.work.read(cx).shows_terminals(id);
                this.set_project_view(id, !terminals, cx);
            }))
            .on_action(cx.listener(move |this, _: &NewWorkSession, _, cx| {
                this.work
                    .update(cx, |work, cx| work.new_session(id, false, cx));
                cx.notify();
            }))
            .child(body)
            .into_any_element()
    }

    fn render_work_view(&mut self, id: usize, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let Some(project) = self.project(id) else {
            return self.render_empty(None, cx);
        };
        let context = ProjectContext {
            id,
            name: project.name.clone(),
            folder: project.path.clone(),
            shell: self.shell.clone(),
        };
        self.work
            .update(cx, |work, cx| work.set_context(context, cx));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .when_some(self.agent_notice.clone(), |el, text| {
                el.child(self.notice(text, cx))
            })
            .child(self.work.clone())
            .into_any_element()
    }

    /// Work / Terminals switch in the main header, next to the project name.
    pub(super) fn project_view_switch(&self, id: usize, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .debug_selector(|| "project-view-switch".into())
            .child(self.project_view_tabs(id, cx))
    }

    fn project_view_tabs(&self, id: usize, cx: &mut Context<Self>) -> Tabs {
        let terminals = self.work.read(cx).shows_terminals(id);
        let count = self.project_sessions(id).count();
        let label = if count > 0 {
            format!("Terminals {count}")
        } else {
            "Terminals".into()
        };
        let weak = cx.entity().downgrade();
        Tabs::new("project-view")
            .size(crate::ui::tabs::TabsSize::Xs)
            .aria_label("Project view")
            .selected(if terminals { "terminals" } else { "work" })
            .item(Tab::new("project-view-work", "work", "Work"))
            .item(Tab::new("project-view-terminals", "terminals", label))
            .on_change(move |value, _, cx| {
                let terminals = value.as_ref() == "terminals";
                weak.update(cx, |this, cx| this.set_project_view(id, terminals, cx))
                    .ok();
            })
    }

    /// The selected project's work sessions, under its row.
    pub(super) fn work_session_rows(
        &self,
        mut sidebar: Sidebar,
        project: usize,
        muted: gpui_kit::Rgba,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Sidebar {
        if self.selected != Some(project) {
            return sidebar;
        }
        let work = self.work.read(cx);
        let archived = work.listed_archived(project).len();
        let current = work.selected_session(project);
        let on_work = !work.shows_terminals(project);
        let theme = UiTheme::read(cx).clone();
        let listed = work.listed(project);
        let total = listed.len();
        for (session, title, status) in listed.into_iter().take(SIDEBAR_SESSIONS) {
            let row = SidebarItem::new(("work-session", session.0 as usize), title)
                .size(SidebarItemSize::Small)
                .selected(on_work && current == Some(session) && self.settings.is_none())
                .icon(status_mark(status, muted, &theme))
                .on_activate(cx.listener(move |this, _, _, cx| {
                    this.usage.open = false;
                    this.work
                        .update(cx, |work, cx| work.select(project, session, cx));
                    this.focus_terminal = true;
                    cx.notify();
                }));
            let menu = self.sidebar_session_menu(project, session, window, cx);
            let selector = format!("work-session-row-{}", session.0);
            sidebar = sidebar.child(
                div()
                    .pl(theme.space(5.))
                    .debug_selector(move || selector.clone())
                    .child(
                        Menu::new(&menu, "Session actions")
                            .w_full()
                            .context_area(row),
                    ),
            );
        }
        if total > SIDEBAR_SESSIONS || archived > 0 {
            let label = if archived > 0 {
                format!("History · {archived} archived…")
            } else {
                format!("All {total} sessions…")
            };
            let more = SidebarItem::new("work-session-more", label)
                .size(SidebarItemSize::Small)
                .icon(div().size(px(16.)).into_any_element())
                .on_activate(cx.listener(|this, _, window, cx| this.open_palette(window, cx)));
            sidebar = sidebar.child(
                div()
                    .pl(theme.space(5.))
                    .text_color(muted)
                    .debug_selector(|| "work-session-more".into())
                    .child(more),
            );
        }
        sidebar
    }

    fn sidebar_session_menu(
        &self,
        project: usize,
        session: SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MenuState> {
        let running = self.work.read(cx).has_running(session);
        let work = self.work.downgrade();
        let workspace = cx.entity().downgrade();
        let key = gpui_kit::ElementId::from(("sidebar-session-menu", session.0 as usize));
        window.use_keyed_state(
            (key, if running { "running" } else { "idle" }),
            cx,
            |_, cx| {
                let archive = WorkSurface::archive_menu_item(work, session, false, running);
                let delete = MenuItem::new("work-menu-delete-history", "Delete from history…")
                    .icon(HugeIcon::Trash2)
                    .disabled(running)
                    .on_click(move |_, _, cx| {
                        workspace
                            .update(cx, |this, cx| {
                                this.usage.open = false;
                                this.work.update(cx, |work, cx| {
                                    if work.selected_session(project) != Some(session)
                                        || work.shows_terminals(project)
                                    {
                                        work.select(project, session, cx);
                                    }
                                    work.request_delete_session(session, cx);
                                });
                                cx.notify();
                            })
                            .ok();
                    });
                MenuState::new([archive, delete], cx).width(px(232.))
            },
        )
    }

    pub(super) fn palette_work_items(&self) -> Vec<CommandItem> {
        if self.selected.is_none() {
            return Vec::new();
        }
        let toggle = if cfg!(target_os = "macos") {
            "secondary-j"
        } else {
            "ctrl-shift-j"
        };
        vec![
            CommandItem::new("work:new", "New work session")
                .group("Sessions")
                .icon(HugeIcon::Plus)
                .shortcut("secondary-shift-n")
                .keywords(["work", "command", "run"]),
            CommandItem::new("work:toggle", "Switch between work and terminals")
                .group("Sessions")
                .icon(HugeIcon::SquareTerminal)
                .shortcut(toggle)
                .keywords(["work", "terminal", "view"]),
        ]
    }

    /// Handles a palette value from [`Self::palette_work_items`]; false if it is not one.
    pub(super) fn run_work_command(&mut self, value: &str, cx: &mut Context<Self>) -> bool {
        let Some(project) = self.selected else {
            return false;
        };
        match value {
            "work:new" => {
                self.settings = None;
                self.work
                    .update(cx, |work, cx| work.new_session(project, false, cx));
                self.focus_terminal = true;
            }
            "work:toggle" => {
                let terminals = self.work.read(cx).shows_terminals(project);
                self.set_project_view(project, !terminals, cx);
            }
            other => return self.run_history_command(other, cx),
        }
        cx.notify();
        true
    }
}

/// Running, failed, interrupted and finished are told apart only by real process results.
fn status_mark(
    status: SessionStatus,
    muted: gpui_kit::Rgba,
    theme: &UiTheme,
) -> gpui_kit::AnyElement {
    let color = match status {
        SessionStatus::Running => theme.colors.foreground,
        SessionStatus::Failed => theme.colors.destructive,
        SessionStatus::Interrupted => theme.colors.warning,
        SessionStatus::Done | SessionStatus::Empty | SessionStatus::Recorded => muted,
    };
    let dot = div().size(px(6.)).rounded_full();
    // Hollow: it ended. Filled: running or needs attention. None: nothing has run.
    let dot = match status {
        SessionStatus::Done | SessionStatus::Empty => dot.border_1().border_color(color),
        SessionStatus::Interrupted => dot.border_1().border_color(color),
        SessionStatus::Recorded => dot,
        SessionStatus::Running | SessionStatus::Failed => dot.bg(color),
    };
    div()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .child(dot)
        .into_any_element()
}
