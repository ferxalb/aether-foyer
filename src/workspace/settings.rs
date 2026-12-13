use super::*;

type SettingRow = dyn Fn(SharedString, SharedString, gpui_kit::AnyElement) -> gpui_kit::Div;

impl Workspace {
    pub(super) fn render_settings(
        &mut self,
        section: Section,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let row_theme = theme.clone();
        let row = move |title, desc, control| setting_row(title, desc, control, &row_theme);
        let content = match section {
            Section::General => self.general_settings(&row, cx),
            Section::Agents => self.render_agent_settings(&row, cx),
            Section::Appearance => self.appearance_settings(&row, cx),
            Section::Shortcuts => shortcuts_settings(&theme),
            Section::About => about_settings(&row, &theme).child(self.update_settings(&row, cx)),
        };
        settings_page(section, content, &theme)
    }

    fn general_settings(&mut self, row: &SettingRow, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .child(self.confirm_remove_setting(row, cx))
            .child(self.confirm_close_setting(row, cx))
            .child(self.remember_commands_setting(row, cx))
            .child(self.work_history_settings(row, cx))
            .child(self.work_sandbox_setting(row, cx))
            .child(self.work_network_setting(row, cx))
            .child(self.show_paths_setting(row, cx))
            .child(self.sidebar_width_setting(row, cx))
            .child(self.welcome_setting(row, cx))
    }

    fn confirm_remove_setting(&self, row: &SettingRow, cx: &mut Context<Self>) -> gpui_kit::Div {
        row(
            "Confirm before removing".into(),
            "Ask for confirmation when removing a project from the sidebar.".into(),
            Switch::new("confirm-remove")
                .aria_label("Confirm before removing")
                .checked(self.confirm_remove)
                .on_change(cx.listener(|this, value: &bool, _, cx| {
                    this.confirm_remove = *value;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn confirm_close_setting(&self, row: &SettingRow, cx: &mut Context<Self>) -> gpui_kit::Div {
        row(
            "Confirm before closing sessions".into(),
            "Ask before ending a session whose process is still running. Removing a project with running sessions always asks.".into(),
            Switch::new("confirm-close")
                .aria_label("Confirm before closing running sessions")
                .checked(self.confirm_close)
                .on_change(cx.listener(|this, value: &bool, _, cx| {
                    this.confirm_close = *value;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn remember_commands_setting(&self, row: &SettingRow, cx: &mut Context<Self>) -> gpui_kit::Div {
        let controls = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                Button::new("clear-commands")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .label("Clear")
                    .disabled(self.commands.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.commands.clear();
                        cx.notify();
                    })),
            )
            .child(
                Switch::new("remember-commands")
                    .aria_label("Remember custom commands")
                    .checked(self.remember_commands)
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        this.remember_commands = *value;
                        if !*value {
                            this.commands.clear();
                        }
                        cx.notify();
                    })),
            )
            .into_any_element();
        row(
            "Remember custom commands".into(),
            "Keep recent commands in the New session menu. Turning this off also clears them."
                .into(),
            controls,
        )
    }

    fn show_paths_setting(&self, row: &SettingRow, cx: &mut Context<Self>) -> gpui_kit::Div {
        row(
            "Show project path".into(),
            "Display the folder path next to the project name in the header.".into(),
            Switch::new("show-paths")
                .aria_label("Show project path")
                .checked(self.show_paths)
                .on_change(cx.listener(|this, value: &bool, _, cx| {
                    this.show_paths = *value;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn sidebar_width_setting(&self, row: &SettingRow, cx: &mut Context<Self>) -> gpui_kit::Div {
        row(
            "Sidebar width".into(),
            "Drag the sidebar edge to resize it. Reset restores the default.".into(),
            Button::new("reset-sidebar")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .label("Reset")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sidebar_width = px(SIDEBAR_DEFAULT);
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn appearance_settings(&self, row: &SettingRow, cx: &mut Context<Self>) -> gpui_kit::Div {
        let selected = match self.appearance {
            Appearance::Dark => "dark",
            Appearance::Light => "light",
            Appearance::System => "system",
        };
        let weak = cx.entity().downgrade();
        let dither = self.dither_settings(row, cx);
        div().child(row(
            "Theme".into(),
            "Follow the system or pick a fixed appearance.".into(),
            Tabs::new("appearance")
                .aria_label("Theme")
                .selected(selected)
                .item(Tab::new("tab-system", "system", "System"))
                .item(Tab::new("tab-light", "light", "Light"))
                .item(Tab::new("tab-dark", "dark", "Dark"))
                .on_change(move |value, _, cx| {
                    let appearance = match value.as_ref() {
                        "light" => Appearance::Light,
                        "system" => Appearance::System,
                        _ => Appearance::Dark,
                    };
                    weak.update(cx, |this, cx| this.set_appearance(appearance, cx))
                        .ok();
                })
                .into_any_element(),
        ))
        .child(dither)
    }
}

fn setting_row(
    title: SharedString,
    desc: SharedString,
    control: gpui_kit::AnyElement,
    theme: &UiTheme,
) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(24.))
        .py(px(14.))
        .border_b_1()
        .border_color(theme.colors.border)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(theme.text(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(theme.text(13.))
                        .text_color(theme.colors.muted_foreground)
                        .child(desc),
                ),
        )
        .child(div().flex_none().child(control))
}

fn shortcuts_settings(theme: &UiTheme) -> gpui_kit::Div {
    let mut list = div();
    for (label, keys) in [
        ("Command palette", super::hints::PALETTE),
        ("New project", super::hints::NEW_PROJECT),
        ("Open folder", super::hints::OPEN_FOLDER),
        ("Toggle sidebar", super::hints::SIDEBAR),
        ("Search projects", super::hints::SEARCH_PROJECTS),
        (
            "New shell session",
            if cfg!(target_os = "macos") {
                "⌘T"
            } else {
                "Ctrl+Shift+T"
            },
        ),
        (
            "Close session",
            if cfg!(target_os = "macos") {
                "⌘W"
            } else {
                "Ctrl+Shift+W"
            },
        ),
        (
            "Switch session (all projects)",
            if cfg!(target_os = "macos") {
                "⌘P"
            } else {
                "Ctrl+P"
            },
        ),
        (
            "Session inspector",
            if cfg!(target_os = "macos") {
                "⌘⇧I"
            } else {
                "Ctrl+Shift+I"
            },
        ),
        (
            "Move session left / right",
            if cfg!(target_os = "macos") {
                "⌘⌥← / ⌘⌥→"
            } else {
                "Ctrl+Shift+PgUp / PgDn"
            },
        ),
        (
            "Next / previous session",
            if cfg!(target_os = "macos") {
                "⌘⇧] / ⌘⇧["
            } else {
                "Ctrl+PgDn / PgUp"
            },
        ),
        (
            "Copy / paste in a terminal",
            if cfg!(target_os = "macos") {
                "⌘C / ⌘V"
            } else {
                "Ctrl+Shift+C / V"
            },
        ),
        ("Settings", super::hints::SETTINGS),
        ("Leave settings", "Esc"),
    ] {
        list = list.child(shortcut_row(label, keys, theme));
    }
    list
}

fn shortcut_row(label: &'static str, keys: &'static str, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .py(px(11.))
        .border_b_1()
        .border_color(theme.colors.border)
        .text_size(theme.text(14.))
        .child(label)
        .child(Kbd::new(keys))
}

fn about_settings(row: &SettingRow, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .child(
            gpui_kit::img("brand/foyer.png")
                .size(theme.space(20.))
                .mb(theme.space(3.)),
        )
        .child(row(
            "AETHER Foyer".into(),
            "A native, project-first workspace. Built with Rust and GPUI.".into(),
            div()
                .text_size(theme.text(13.))
                .text_color(theme.colors.muted_foreground)
                .child(concat!("v", env!("CARGO_PKG_VERSION")))
                .into_any_element(),
        ))
}

fn settings_page(
    section: Section,
    content: gpui_kit::Div,
    theme: &UiTheme,
) -> gpui_kit::AnyElement {
    div()
        .id("settings-scroll")
        .flex_1()
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .max_w(px(640.))
                .mx_auto()
                .px(px(24.))
                .py(px(20.))
                .child(
                    div()
                        .text_size(theme.text(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .mb(px(8.))
                        .child(section.label()),
                )
                .child(content),
        )
        .into_any_element()
}
