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
        let mut cards = div().flex().flex_wrap().gap(px(16.));
        for (kind, variant) in [
            (AgentKind::Shell, ButtonVariant::Default),
            (AgentKind::Claude, ButtonVariant::Outline),
            (AgentKind::Codex, ButtonVariant::Outline),
        ] {
            cards = cards.child(self.agent_launcher_card(id, kind, variant, has_path, theme, cx));
        }
        cards.child(self.command_launcher_card(id, theme, cx))
    }

    fn agent_launcher_card(
        &self,
        id: usize,
        kind: AgentKind,
        variant: ButtonVariant,
        has_path: bool,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let enabled = self.launch_ok(kind, has_path);
        let caption = self.launcher_caption(kind);
        let label = if kind == AgentKind::Shell {
            "Open shell"
        } else {
            kind.label()
        };
        launcher_card(
            Button::new(("launch", kind as usize))
                .variant(variant)
                .size(ButtonSize::Default)
                .disabled(!enabled)
                .aria_label(format!("Open {} in this project", kind.label()))
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.launch_agent(kind, id, window, cx)
                })),
            caption,
            theme,
        )
    }

    fn launcher_caption(&self, kind: AgentKind) -> SharedString {
        match kind {
            AgentKind::Shell | AgentKind::Custom => self.shell.display().to_string().into(),
            _ => self
                .agents
                .path(kind)
                .map(|path| path.display().to_string().into())
                .unwrap_or_else(|| "Not found on this Mac".into()),
        }
    }

    fn command_launcher_card(
        &self,
        id: usize,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        launcher_card(
            Button::new("launch-command")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Default)
                .aria_label("Run a command in this project")
                .label("Command…")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_modal(Modal::Command(id), window, cx)
                })),
            "Any command line".into(),
            theme,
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
        let muted = |text: SharedString| muted_text(text, theme);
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
        let found = |path: Option<&std::path::Path>| -> SharedString {
            match path {
                Some(path) => path.display().to_string().into(),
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
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        this.track_claude = *value;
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
            .child(row(
                "Codex".into(),
                found(self.agents.codex.as_deref()),
                div().into_any_element(),
            ))
    }
}

fn launcher_card(button: Button, caption: SharedString, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .w(px(188.))
        .child(button)
        .child(
            div()
                .truncate()
                .text_size(theme.text(12.))
                .text_color(theme.colors.muted_foreground)
                .child(caption),
        )
}

fn muted_text(text: SharedString, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .text_size(theme.text(13.))
        .text_color(theme.colors.muted_foreground)
        .child(text)
}

fn launcher_heading(
    name: SharedString,
    path: Option<PathBuf>,
    theme: &UiTheme,
) -> gpui_kit::Div {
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
        .when_some(path, |element, path| {
            element.child(muted_text(path.display().to_string().into(), theme))
        })
}

fn launcher_section(
    cards: gpui_kit::Div,
    has_path: bool,
    theme: &UiTheme,
) -> gpui_kit::Div {
    let explanation = if has_path {
        "Sessions run inside Foyer, in this project's folder. Each one is an independent terminal."
    } else {
        "This project has no folder, so a shell opens in your home folder and agents are unavailable."
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .text_size(theme.text(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.colors.muted_foreground)
                .child("Start a session"),
        )
        .child(cards)
        .child(muted_text(explanation.into(), theme))
}
