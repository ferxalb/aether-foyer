use super::*;

impl Workspace {
    /// The project page while it has no sessions.
    pub(in crate::workspace::root) fn render_launcher(
        &mut self,
        id: usize,
        has_path: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let Some(project) = self.project(id) else {
            return self.render_empty(None, cx);
        };
        let name = project.name.clone();
        let path = project.path.clone();
        let theme = UiTheme::read(cx).clone();
        let cards = self.launch_cards(id, has_path, &theme, cx);
        self.launcher_page(name, path, has_path, cards, &theme, cx)
    }

    fn launch_cards(
        &self,
        id: usize,
        has_path: bool,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let mut cards = div().flex().flex_col().gap(px(8.));
        if let Some(tabs) = self
            .saved_workspaces
            .get(&id)
            .and_then(|s| s["tabs"].as_array())
            .filter(|t| !t.is_empty())
        {
            cards = cards
                .child(
                    Button::new("restore-workspace")
                        .variant(ButtonVariant::Outline)
                        .w_full()
                        .label(format!("Restore {} sessions and layout…", tabs.len()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_modal(Modal::RestoreWorkspace(id), window, cx);
                        })),
                )
                .child(
                    Button::new("discard-workspace")
                        .variant(ButtonVariant::Ghost)
                        .w_full()
                        .label("Forget saved sessions")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.saved_workspaces.remove(&id);
                            cx.notify();
                        })),
                );
        }
        for kind in [
            AgentKind::Shell,
            AgentKind::Claude,
            AgentKind::Codex,
            AgentKind::Antigravity,
        ] {
            let enabled = self.launch_ok(kind, has_path);
            let (label, description, icon) = match kind {
                AgentKind::Shell => (
                    "Terminal",
                    "Your shell, ready to work.",
                    HugeIcon::SquareTerminal,
                ),
                AgentKind::Claude => (
                    "Claude Code",
                    "Build alongside Claude.",
                    HugeIcon::ClaudeCode,
                ),
                AgentKind::Antigravity => (
                    "Antigravity",
                    "Hand a task to Google's agent.",
                    HugeIcon::Antigravity,
                ),
                _ => ("Codex", "Turn ideas into working code.", HugeIcon::Codex),
            };
            let description = if enabled {
                description
            } else if !has_path {
                "Add a project folder to get started."
            } else {
                crate::onboarding::not_found(self.welcome.scan.running())
            };
            cards = cards.child(
                Button::new(("launch", kind as usize))
                    .variant(ButtonVariant::Outline)
                    .disabled(!enabled)
                    .aria_label(format!("Open {} in this project", label))
                    .w_full()
                    .h(px(76.))
                    .px(px(18.))
                    .rounded(px(12.))
                    .child(launcher_row(label, description, icon, theme))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.launch_agent(kind, id, window, cx)
                    })),
            );
        }
        cards.child(
            div().mt(px(8.)).child(
                Button::new("launch-command")
                    .variant(ButtonVariant::Ghost)
                    .w_full()
                    .text_color(theme.colors.muted_foreground)
                    .label("Run a command…")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_modal(Modal::Command(id), window, cx)
                    })),
            ),
        )
    }

    fn launcher_page(
        &self,
        name: SharedString,
        path: Option<PathBuf>,
        has_path: bool,
        cards: gpui_kit::Div,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        div()
            .id("project-scroll")
            .flex_1()
            .flex()
            .flex_col()
            .justify_center()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .max_w(px(488.))
                    .mx_auto()
                    .px(px(24.))
                    .py(px(48.))
                    .flex()
                    .flex_col()
                    .gap(px(28.))
                    .child(launcher_heading(name, path, theme))
                    .when_some(self.agent_notice.clone(), |element, text| {
                        element.child(self.notice(text, cx).mx(px(0.)).mt(px(0.)))
                    })
                    .child(launcher_section(cards, has_path, theme)),
            )
            .into_any_element()
    }

    pub(in crate::workspace::root) fn render_agent_settings(
        &mut self,
        row: &dyn Fn(SharedString, SharedString, gpui_kit::AnyElement) -> gpui_kit::Div,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let scanning = self.welcome.scan.running();
        let found = |path: Option<&std::path::Path>| -> SharedString {
            match path {
                Some(path) => display_project_path(&path).into(),
                None if scanning => "Detecting…".into(),
                None => "Not found. Install it, then re-detect.".into(),
            }
        };
        let provider = self.work.clone();
        div()
            .child(provider.update(cx, |w, cx| w.render_provider_settings(row, cx)))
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
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        this.track_claude = *value;
                        cx.notify();
                    }))
                    .into_any_element(),
            ))
            .child(self.render_usage_settings(row, cx))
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
            .child(row(
                "Codex".into(),
                found(self.agents.codex.as_deref()),
                div().into_any_element(),
            ))
            .child(row(
                "Antigravity".into(),
                found(self.agents.antigravity.as_deref()),
                div().into_any_element(),
            ))
    }
}

fn launcher_row(
    label: &'static str,
    description: &'static str,
    icon: HugeIcon,
    theme: &UiTheme,
) -> gpui_kit::Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .size(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .bg(theme.colors.muted.opacity(0.5))
                .child(
                    hugeicon(icon)
                        .size(px(20.))
                        .text_color(theme.colors.foreground),
                ),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(theme.text(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(theme.text(12.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(theme.colors.muted_foreground)
                        .child(description),
                ),
        )
        .child(
            hugeicon(HugeIcon::ArrowRight)
                .size(px(16.))
                .text_color(theme.colors.muted_foreground),
        )
}

fn muted_text(text: SharedString, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .text_size(theme.text(13.))
        .text_color(theme.colors.muted_foreground)
        .child(text)
}

fn launcher_heading(name: SharedString, path: Option<PathBuf>, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(theme.text(26.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .when_some(path, |element, path| {
            element.child(muted_text(display_project_path(&path).into(), theme))
        })
}

fn launcher_section(cards: gpui_kit::Div, has_path: bool, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .text_size(theme.text(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.colors.muted_foreground)
                .child("Start a session"),
        )
        .child(cards)
        .when(!has_path, |element| {
            element.child(muted_text(
                "No folder selected. Terminal opens in your home folder.".into(),
                theme,
            ))
        })
}

fn display_project_path(path: &std::path::Path) -> String {
    if let Some(home) = crate::home::home_dir() {
        if let Ok(relative) = path.strip_prefix(home) {
            return format!("~/{}", relative.display());
        }
    }
    path.display().to_string()
}
