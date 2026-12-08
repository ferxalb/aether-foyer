//! The welcome's layout: a quiet column with one ruled list of ways in, what was found on this
//! computer, and a way out. Spacing and type come from the theme; nothing is hard-coded but
//! the reading width.

use super::*;
use crate::onboarding::Presence;

type Row<'a> = &'a dyn Fn(SharedString, SharedString, gpui_kit::AnyElement) -> gpui_kit::Div;

/// Readable measure of the column; wider windows add margin, not wider lines.
const COLUMN: f32 = 360.;

impl Workspace {
    pub(super) fn render_welcome(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let header = self.header("welcome-header", true, window, cx);
        let column = div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(theme.space(7.))
            .child(self.welcome_title(&theme))
            .child(self.welcome_entries(&theme, cx))
            .children(self.welcome_notice(&theme))
            .child(self.welcome_agents(&theme))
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

    fn welcome_title(&self, theme: &UiTheme) -> gpui_kit::Div {
        div()
            .flex()
            .flex_col()
            .gap(theme.space(1.))
            .child(
                gpui_kit::img("brand/foyer.png")
                    .size(theme.space(8.))
                    .mb(theme.space(4.)),
            )
            .child(
                div()
                    .text_size(theme.text(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Make yourself at home."),
            )
            .child(
                div()
                    .text_size(theme.text(13.))
                    .text_color(theme.colors.muted_foreground)
                    .child("A native environment for the way you build."),
            )
    }

    /// One ruled list: the three ways in, equal in weight, each a full-width row.
    fn welcome_entries(&self, theme: &UiTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let busy = self.welcome.busy;
        let entry =
            |id: &'static str, icon: HugeIcon, label: &'static str, keys: Option<&'static str>| {
                let row = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(theme.space(3.))
                    .child(
                        hugeicon(icon)
                            .size(px(16.))
                            .text_color(theme.colors.muted_foreground),
                    )
                    .child(div().flex_1().child(label))
                    .children(keys.map(|k| {
                        div()
                            .text_color(theme.colors.muted_foreground)
                            .child(Kbd::new(k))
                    }));
                Button::new(id)
                    .variant(ButtonVariant::Ghost)
                    .aria_label(label)
                    .disabled(busy)
                    .w_full()
                    .child(row)
            };
        let rule = |el: gpui_kit::Div| el.border_t_1().border_color(theme.colors.border);
        div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.colors.border)
            .overflow_hidden()
            .child(tagged(
                "welcome-open",
                entry(
                    "welcome-open",
                    HugeIcon::FolderOpen,
                    "Open a project",
                    Some(super::hints::OPEN_FOLDER),
                )
                .on_click(cx.listener(|this, _, _, cx| this.welcome_open_project(cx))),
            ))
            .child(rule(tagged(
                "welcome-connect",
                entry("welcome-connect", HugeIcon::Bot, "Connect an agent", None).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.settings = Some(Section::Agents);
                        cx.notify();
                    }),
                ),
            )))
            .child(rule(tagged(
                "welcome-explore",
                entry("welcome-explore", HugeIcon::Sparkles, "Explore Foyer", None)
                    .on_click(cx.listener(|this, _, _, cx| this.welcome_explore(cx))),
            )))
    }

    fn welcome_notice(&self, theme: &UiTheme) -> Option<gpui_kit::Div> {
        self.welcome.notice.clone().map(|text| {
            div()
                .w_full()
                .text_size(theme.text(12.))
                .text_color(theme.colors.destructive)
                .child(text)
        })
    }

    /// What was found on this computer. Presence only: nothing is started or contacted, and
    /// "Not found" is said only once a search has finished.
    fn welcome_agents(&self, theme: &UiTheme) -> gpui_kit::Div {
        let rows = [
            (AgentKind::Claude, HugeIcon::ClaudeCode),
            (AgentKind::Codex, HugeIcon::Codex),
            (AgentKind::Antigravity, HugeIcon::Antigravity),
        ]
        .map(|(kind, icon)| self.welcome_agent_row(kind, icon, theme));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme.space(2.))
            .child(
                div()
                    .text_size(theme.text(12.))
                    .text_color(theme.colors.muted_foreground)
                    .child("Coding agents on this computer"),
            )
            .child(div().flex().flex_col().gap(theme.space(1.)).children(rows))
            .child(
                div()
                    .text_size(theme.text(12.))
                    .text_color(theme.colors.muted_foreground)
                    .child("None are required. Foyer also runs commands and terminals itself."),
            )
    }

    fn welcome_agent_row(&self, kind: AgentKind, icon: HugeIcon, theme: &UiTheme) -> gpui_kit::Div {
        let presence = Presence::of(
            self.agents.path(kind).is_some(),
            self.welcome.scan.running(),
        );
        let (text, color) = match presence {
            Presence::Detecting => ("Detecting…", theme.colors.muted_foreground),
            Presence::Installed => ("Installed", theme.colors.foreground),
            Presence::Unavailable => ("Not found", theme.colors.muted_foreground),
        };
        div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .text_size(theme.text(13.))
            .child(crate::icons::icon_element(
                icon,
                px(14.),
                theme.mode,
                theme.colors.foreground,
            ))
            .child(div().flex_1().child(kind.label()))
            .child(div().text_color(color).child(text))
    }

    fn welcome_footer(&self, theme: &UiTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let label = if self.projects.is_empty() {
            "Skip for now"
        } else {
            "Back to projects"
        };
        // The ghost button's own 11 px inset is pulled back so its text lines up with the
        // column (fixed-pixel exception: the inset belongs to the shared button, not a token).
        div()
            .flex()
            .ml(px(-11.))
            .child(tagged(
                "welcome-skip",
                Button::new("welcome-skip")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .aria_label(label)
                    .label(label)
                    .on_click(cx.listener(|this, _, _, cx| this.skip_welcome(cx))),
            ))
            .text_size(theme.text(12.))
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

/// Wraps a button so tests can find it by its real on-screen bounds.
fn tagged(id: &'static str, button: Button) -> gpui_kit::Div {
    div().debug_selector(move || id.into()).child(button)
}
