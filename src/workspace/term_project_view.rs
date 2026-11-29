use super::*;

impl Workspace {
    pub(in crate::workspace::root) fn render_project(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let Some(project) = self.project(id) else {
            return self.render_empty(None, cx);
        };
        let has_path = project.path.is_some();
        if self.project_sessions(id).next().is_none() {
            return self.render_launcher(id, has_path, cx);
        }
        let theme = UiTheme::read(cx).clone();
        let active = self.active_session(id).map(|session| session.id);
        let tabs = self.render_session_tabs(id, active, cx);
        let toolbar = self.project_toolbar(id, tabs, &theme, window, cx);
        let terminal = self.project_terminal_area(id, cx);
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .when_some(self.agent_notice.clone(), |element, text| {
                element.child(self.notice(text, cx))
            })
            .child(terminal)
            .into_any_element()
    }

    fn render_session_tabs(
        &mut self,
        project: usize,
        active: Option<usize>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        if std::mem::take(&mut self.scroll_tabs) {
            if let Some(index) = self
                .project_sessions(project)
                .position(|session| Some(session.id) == active)
            {
                self.tabs_scroll.scroll_to_item(index);
            }
        }
        let shown = self.visible_sessions(project);
        let split = self.layouts.contains_key(&project);
        let mut tabs = div()
            .id("session-tabs")
            .flex()
            .items_center()
            .gap(px(2.))
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&self.tabs_scroll);
        for session in self.project_sessions(project) {
            let is_shown = split && shown.contains(&session.id);
            tabs = tabs.child(
                Menu::new(&session.tab_menu, "Session actions")
                    .flex_none()
                    .context_area(self.session_tab(
                        session,
                        Some(session.id) == active,
                        is_shown,
                        cx,
                    )),
            );
        }
        tabs
    }

    fn project_toolbar(
        &self,
        project: usize,
        tabs: gpui_kit::Stateful<gpui_kit::Div>,
        theme: &UiTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let inspector_toggle = self.icon_button(
            "inspector-toggle",
            HugeIcon::PanelRight,
            if self.inspector_open {
                "Hide session inspector"
            } else {
                "Show session inspector"
            },
            |this, _, cx| this.toggle_inspector(cx),
            window,
            cx,
        );
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(40.))
            .px(px(8.))
            .flex_none()
            .border_b_1()
            .border_color(theme.colors.border)
            .child(tabs)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .flex_none()
                    .children(self.restore_panes_button(project, theme, cx))
                    .child(self.new_session_menu(theme))
                    .child(inspector_toggle),
            )
    }

    fn restore_panes_button(
        &self,
        project: usize,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        self.layouts.get(&project).filter(|layout| layout.zoomed)?;
        let color = theme.colors.muted_foreground;
        Some(
            Button::new("restore-panes")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .aria_label("Show all panes")
                .label("Show all panes")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_zoom(cx)))
                .text_color(color),
        )
    }

    fn new_session_menu(&self, theme: &UiTheme) -> Menu {
        let style_theme = theme.clone();
        Menu::new(&self.new_menu, "New session")
            .trigger(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        hugeicon(HugeIcon::Plus)
                            .size(px(15.))
                            .text_color(theme.colors.muted_foreground),
                    )
                    .child(
                        hugeicon(HugeIcon::ChevronDown)
                            .size(px(11.))
                            .text_color(theme.colors.muted_foreground),
                    ),
            )
            .trigger_style_with(move |button| {
                style_button(button, false, ButtonVariant::Ghost, ButtonSize::Sm, &style_theme)
            })
    }

    fn project_terminal_area(&self, project: usize, cx: &mut Context<Self>) -> gpui_kit::Div {
        let panes = self.render_panes(project, cx);
        let inspector = if self.inspector_open {
            self.active_session(project)
                .map(|session| self.render_inspector(session, cx))
        } else {
            None
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(
                div()
                    .id("terminal-area")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(panes),
            )
            .children(inspector)
    }

    /// The optional right-hand panel. Process facts and provider reports are separate sections.
    pub(in crate::workspace::root) fn render_inspector(
        &self,
        session: &TermSession,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let (state, _) = self.process_state(session, cx);
        let (cols, rows, ..) = session.view.read(cx).core().size();
        let pid = session
            .view
            .read(cx)
            .core()
            .pid
            .map_or_else(|| "—".to_string(), |pid| pid.to_string());
        let title = session.view.read(cx).title().map(str::to_string);
        let exited = session.view.read(cx).exited().is_some();
        let facts = self.inspector_process_facts(session, state, pid, cols, rows, title, &theme, cx);
        let reports = self.inspector_provider_facts(session, exited, &theme);
        div()
            .id("session-inspector")
            .w(px(252.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .px(px(14.))
            .py(px(10.))
            .border_l_1()
            .border_color(theme.colors.border)
            .child(facts)
            .child(reports)
            .into_any_element()
    }

    fn inspector_process_facts(
        &self,
        session: &TermSession,
        state: String,
        pid: String,
        cols: u16,
        rows: u16,
        title: Option<String>,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let mut facts = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .truncate()
                    .text_size(theme.text(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.session_label(session, cx)),
            )
            .child(inspector_section("Process", theme))
            .child(inspector_row("State", state, theme))
            .child(inspector_row("PID", pid, theme))
            .child(inspector_row("Command", session.command.to_string(), theme))
            .child(inspector_row(
                "Folder",
                session.plan.cwd.display().to_string(),
                theme,
            ))
            .child(inspector_row("Size", format!("{cols} × {rows}"), theme))
            .child(inspector_row("Started", ago(session.started_ms), theme));
        if let Some(title) = title {
            facts = facts.child(inspector_row("Title", title, theme));
        }
        facts
    }

    fn inspector_provider_facts(
        &self,
        session: &TermSession,
        exited: bool,
        theme: &UiTheme,
    ) -> gpui_kit::Div {
        match (session.kind, self.reported(session)) {
            (AgentKind::Shell | AgentKind::Custom, _) => div(),
            (AgentKind::Claude, Some(report)) => {
                claude_report_facts(report, exited, theme)
            }
            (AgentKind::Claude, None) if session.launch_id.is_some() => div()
                .child(inspector_section("Reported by Claude Code", theme))
                .child(inspector_note(
                    "Tracking is on. Nothing has been reported yet.",
                    theme,
                )),
            (AgentKind::Claude, None) => div()
                .child(inspector_section("Reported by Claude Code", theme))
                .child(inspector_note(
                    "Not tracked. Turn on “Track Claude Code sessions” in Settings › Agents; it applies to new sessions.",
                    theme,
                )),
            (AgentKind::Codex, _) => div()
                .child(inspector_section("Reported by Codex", theme))
                .child(inspector_note(
                    "Codex does not report activity to Foyer. Only process facts are shown.",
                    theme,
                )),
        }
    }

    pub(in crate::workspace::root) fn notice(
        &self,
        text: SharedString,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let theme = UiTheme::read(cx).clone();
        div()
            .mx(px(12.))
            .mt(px(8.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(theme.colors.warning)
            .bg(theme.colors.warning.opacity(0.1))
            .text_size(theme.text(13.))
            .child(text)
    }
}

fn inspector_section(name: &'static str, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .pt(px(14.))
        .pb(px(4.))
        .text_size(theme.text(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.colors.muted_foreground)
        .child(name)
}

fn inspector_row(key: &'static str, value: String, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_baseline()
        .justify_between()
        .gap(px(10.))
        .py(px(3.))
        .text_size(theme.text(12.))
        .child(
            div()
                .flex_none()
                .text_color(theme.colors.muted_foreground)
                .child(key),
        )
        .child(div().min_w_0().truncate().child(value))
}

fn inspector_note(text: &'static str, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .py(px(3.))
        .text_size(theme.text(12.))
        .text_color(theme.colors.muted_foreground)
        .child(text)
}

fn claude_report_facts(
    report: &agent::Observed,
    exited: bool,
    theme: &UiTheme,
) -> gpui_kit::Div {
    let activity = if exited { "Last activity" } else { "Activity" };
    div()
        .child(inspector_section("Reported by Claude Code", theme))
        .child(inspector_row(activity, report.activity.label().to_string(), theme))
        .when_some(report.detail.clone(), |element, detail| {
            element.child(inspector_row("Detail", detail, theme))
        })
        .when_some(report.model.clone(), |element, model| {
            element.child(inspector_row("Model", model, theme))
        })
        .when_some(report.session_id.clone(), |element, id| {
            element.child(inspector_row("Agent session", id.chars().take(8).collect(), theme))
        })
        .when_some(report.last_ms, |element, ms| {
            element.child(inspector_row("Last report", ago(ms), theme))
        })
        .child(inspector_note(
            "From Claude Code hooks. Foyer reads no usage, cost or quota data.",
            theme,
        ))
}
