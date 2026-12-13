//! The welcome's layout: a focused, structured onboarding column with clear entry actions,
//! live environment readiness (built-in agent runtime + local CLIs), an appearance picker,
//! and keyboard-accessible navigation. All spacing, surfaces and typography come from `UiTheme`.

use super::*;
use crate::onboarding::Presence;

type Row<'a> = &'a dyn Fn(SharedString, SharedString, gpui_kit::AnyElement) -> gpui_kit::Div;

/// Readable measure of the onboarding column; wider windows add margin, not wider lines.
const COLUMN: f32 = 520.;

impl Workspace {
    pub(super) fn render_welcome(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let provider = self.work.read(cx).provider_summary();
        let header = self.header("welcome-header", true, window, cx);
        let column = div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(theme.space(5.))
            .child(self.welcome_hero(&theme))
            .child(self.welcome_entries(provider.as_deref(), &theme, cx))
            .children(self.welcome_notice(&theme))
            .child(self.welcome_environment(provider.as_deref(), &theme, cx))
            .child(self.welcome_appearance(&theme, cx))
            .child(self.welcome_footer(&theme, cx));
        // Scrolls instead of clipping in a short window; centered when there is room.
        let body = div()
            .id("welcome-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .min_h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(theme.space(6.))
                    .py(theme.space(5.))
                    .child(enter_motion::enter_up(column, ("welcome", 0), 0)),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.colors.background)
            .text_color(theme.colors.foreground)
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn welcome_hero(&self, theme: &UiTheme) -> gpui_kit::Div {
        let version = format!("AETHER Foyer · v{}", env!("CARGO_PKG_VERSION"));
        div()
            .flex()
            .flex_col()
            .gap(theme.space(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space(3.))
                    .mb(theme.space(1.))
                    .child(gpui_kit::img("brand/foyer.png").size(theme.space(9.)))
                    .child(
                        div()
                            .px(theme.space(2.))
                            .py(px(3.))
                            .rounded_full()
                            .border_1()
                            .border_color(theme.colors.border)
                            .bg(theme.colors.muted.opacity(0.6))
                            .text_size(theme.text(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.colors.muted_foreground)
                            .child(version),
                    ),
            )
            .child(
                div()
                    .text_size(theme.text(22.))
                    .line_height(theme.text(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Make yourself at home."),
            )
            .child(
                div()
                    .text_size(theme.text(13.))
                    .line_height(theme.text(20.))
                    .text_color(theme.colors.muted_foreground)
                    .child(
                        "Project-first workspace with native terminals, built-in coding agents, \
                         and crash-safe work sessions.",
                    ),
            )
    }

    /// Three structured entry actions inside a single bordered card.
    fn welcome_entries(
        &self,
        provider: Option<&str>,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let busy = self.welcome.busy;
        let entry = |id: &'static str,
                     icon: HugeIcon,
                     title: &'static str,
                     desc: &'static str,
                     trailing: Option<gpui_kit::AnyElement>| {
            let icon_box = div()
                .size(px(32.))
                .flex_none()
                .rounded(theme.radius.md)
                .border_1()
                .border_color(theme.colors.border)
                .bg(theme.colors.muted.opacity(0.65))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    hugeicon(icon)
                        .size(px(15.))
                        .text_color(theme.colors.foreground),
                );
            let copy = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .text_left()
                .child(
                    div()
                        .text_size(theme.text(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.colors.foreground)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(theme.text(12.))
                        .text_color(theme.colors.muted_foreground)
                        .child(desc),
                );
            let row = div()
                .w_full()
                .py(theme.space(2.))
                .flex()
                .items_center()
                .gap(theme.space(3.))
                .child(icon_box)
                .child(copy)
                .children(trailing)
                .child(
                    hugeicon(HugeIcon::ChevronRight)
                        .size(px(14.))
                        .text_color(theme.colors.muted_foreground),
                );
            Button::new(id)
                .variant(ButtonVariant::Ghost)
                .aria_label(title)
                .disabled(busy)
                .w_full()
                .h_auto()
                .px(theme.space(3.))
                .rounded(px(0.))
                .child(row)
        };

        let open_kbd = Some(
            div()
                .flex_none()
                .text_color(theme.colors.muted_foreground)
                .child(Kbd::new(super::hints::OPEN_FOLDER))
                .into_any_element(),
        );
        let connect_badge = Some(
            match provider {
                Some(_) => status_pill("Ready", theme.colors.success, theme),
                None => status_pill("Set up", theme.colors.muted_foreground, theme),
            }
            .into_any_element(),
        );
        let rule = |el: gpui_kit::Div| el.border_t_1().border_color(theme.colors.border);

        div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(theme.radius.lg)
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.card)
            .overflow_hidden()
            .child(tagged(
                "welcome-open",
                entry(
                    "welcome-open",
                    HugeIcon::FolderOpen,
                    "Open a project",
                    "Open an existing repository or folder on this machine.",
                    open_kbd,
                )
                .on_click(cx.listener(|this, _, _, cx| this.welcome_open_project(cx))),
            ))
            .child(rule(tagged(
                "welcome-connect",
                entry(
                    "welcome-connect",
                    HugeIcon::Bot,
                    "Connect an agent",
                    "Configure Anthropic, OpenAI, or compatible endpoints.",
                    connect_badge,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings = Some(Section::Agents);
                    cx.notify();
                })),
            )))
            .child(rule(tagged(
                "welcome-explore",
                entry(
                    "welcome-explore",
                    HugeIcon::Sparkles,
                    "Explore Foyer",
                    "Create a local sample folder to try sessions without touching your code.",
                    None,
                )
                .on_click(cx.listener(|this, _, _, cx| this.welcome_explore(cx))),
            )))
    }

    fn welcome_notice(&self, theme: &UiTheme) -> Option<gpui_kit::Div> {
        self.welcome.notice.clone().map(|text| {
            div()
                .w_full()
                .px(theme.space(3.))
                .py(theme.space(2.))
                .rounded(theme.radius.md)
                .border_1()
                .border_color(theme.colors.destructive.opacity(0.35))
                .bg(theme.colors.destructive.opacity(0.08))
                .text_size(theme.text(12.))
                .text_color(theme.colors.destructive)
                .child(text)
        })
    }

    /// Live environment readiness: built-in provider status and locally installed agent CLIs.
    fn welcome_environment(
        &self,
        provider: Option<&str>,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let scanning = self.welcome.scan.running();
        let rows = [
            (AgentKind::Claude, HugeIcon::ClaudeCode),
            (AgentKind::Codex, HugeIcon::Codex),
            (AgentKind::Antigravity, HugeIcon::Antigravity),
        ]
        .map(|(kind, icon)| self.welcome_agent_row(kind, icon, theme));

        let (runtime_label, runtime_color, runtime_dot) = match provider {
            Some(endpoint) => (
                format!("Ready · {endpoint}"),
                theme.colors.foreground,
                theme.colors.success,
            ),
            None => (
                "Not configured".to_string(),
                theme.colors.muted_foreground,
                theme.colors.muted_foreground.opacity(0.5),
            ),
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme.space(2.5))
            .p(theme.space(3.5))
            .rounded(theme.radius.lg)
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.muted.opacity(0.35))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(theme.text(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.colors.foreground)
                            .child("Environment readiness"),
                    )
                    .child(tagged(
                        "welcome-rescan",
                        Button::new("welcome-rescan")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Xs)
                            .disabled(scanning)
                            .aria_label("Re-scan coding agents")
                            .label(if scanning { "Scanning…" } else { "Re-scan" })
                            .on_click(cx.listener(|this, _, _, cx| this.search_agents(true, cx))),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space(2.))
                    .text_size(theme.text(12.5))
                    .child(
                        hugeicon(HugeIcon::Bot)
                            .size(px(14.))
                            .text_color(theme.colors.muted_foreground),
                    )
                    .child(div().flex_1().child("Built-in agent runtime"))
                    .child(status_dot(runtime_dot))
                    .child(div().text_color(runtime_color).child(runtime_label)),
            )
            .child(div().h(px(1.)).bg(theme.colors.border.opacity(0.6)))
            .child(div().flex().flex_col().gap(theme.space(1.5)).children(rows))
            .child(
                div()
                    .pt(theme.space(0.5))
                    .text_size(theme.text(11.5))
                    .text_color(theme.colors.muted_foreground)
                    .child(
                        "None are required. Foyer runs shell commands and native terminals out of \
                         the box.",
                    ),
            )
    }

    fn welcome_agent_row(&self, kind: AgentKind, icon: HugeIcon, theme: &UiTheme) -> gpui_kit::Div {
        let presence = Presence::of(
            self.agents.path(kind).is_some(),
            self.welcome.scan.running(),
        );
        let (text, color, dot) = match presence {
            Presence::Detecting => (
                "Detecting…",
                theme.colors.muted_foreground,
                theme.colors.warning,
            ),
            Presence::Installed => (
                "Installed",
                theme.colors.foreground,
                theme.colors.success,
            ),
            Presence::Unavailable => (
                "Not found",
                theme.colors.muted_foreground,
                theme.colors.muted_foreground.opacity(0.45),
            ),
        };
        div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .text_size(theme.text(12.5))
            .child(crate::icons::icon_element(
                icon,
                px(14.),
                theme.mode,
                theme.colors.foreground,
            ))
            .child(div().flex_1().child(kind.label()))
            .child(status_dot(dot))
            .child(div().text_color(color).child(text))
    }

    /// Quick appearance switcher so new users can choose System, Light or Dark immediately.
    fn welcome_appearance(&self, theme: &UiTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let option = |id: &'static str, label: &'static str, mode: Appearance| {
            let active = self.appearance == mode;
            tagged(
                id,
                Button::new(id)
                    .variant(if active {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .size(ButtonSize::Xs)
                    .aria_label(label)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_appearance(mode, cx))),
            )
        };
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(theme.text(12.))
                    .text_color(theme.colors.muted_foreground)
                    .child("Appearance"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(theme.radius.md)
                    .border_1()
                    .border_color(theme.colors.border)
                    .bg(theme.colors.muted.opacity(0.4))
                    .child(option(
                        "welcome-appearance-system",
                        "System",
                        Appearance::System,
                    ))
                    .child(option(
                        "welcome-appearance-light",
                        "Light",
                        Appearance::Light,
                    ))
                    .child(option("welcome-appearance-dark", "Dark", Appearance::Dark)),
            )
    }

    fn welcome_footer(&self, theme: &UiTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let label = if self.projects.is_empty() {
            "Skip for now"
        } else {
            "Back to projects"
        };
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                // Pull the ghost button's inset back so its text aligns with the column edge.
                div().ml(px(-11.)).child(tagged(
                    "welcome-skip",
                    Button::new("welcome-skip")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .aria_label(label)
                        .label(label)
                        .on_click(cx.listener(|this, _, _, cx| this.skip_welcome(cx))),
                )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space(3.))
                    .text_size(theme.text(11.5))
                    .text_color(theme.colors.muted_foreground)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.space(1.5))
                            .child(Kbd::new(super::hints::PALETTE))
                            .child("Palette"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.space(1.5))
                            .child(Kbd::new(super::hints::SETTINGS))
                            .child("Settings"),
                    ),
            )
    }

    /// Settings › General: bring the welcome back.
    pub(super) fn welcome_setting(&self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        row(
            "Welcome".into(),
            "Show the first-run welcome again. Your projects and settings are not changed.".into(),
            tagged(
                "show-welcome",
                Button::new("show-welcome")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .label("Show welcome")
                    .on_click(cx.listener(|this, _, _, cx| this.show_welcome(cx))),
            )
            .into_any_element(),
        )
    }
}

fn status_dot(color: gpui_kit::Rgba) -> gpui_kit::Div {
    div().size(px(6.)).flex_none().rounded_full().bg(color)
}

fn status_pill(label: &'static str, color: gpui_kit::Rgba, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .flex_none()
        .px(theme.space(2.))
        .py(px(2.))
        .rounded_full()
        .border_1()
        .border_color(color.opacity(0.3))
        .bg(color.opacity(0.1))
        .text_size(theme.text(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(label)
}

/// Wraps a button so tests can find it by its real on-screen bounds.
fn tagged(id: &'static str, button: Button) -> gpui_kit::Div {
    div().debug_selector(move || id.into()).child(button)
}
