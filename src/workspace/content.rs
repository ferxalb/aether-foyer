use super::*;

impl Workspace {
    pub(super) fn render_main(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let body = self.render_main_body(window, cx);
        let header = self.render_main_header(window, cx, &theme);
        let has_terminal_tabs = self.settings.is_none()
            && self.selected.is_some_and(|id| {
                self.work.read(cx).shows_terminals(id) && self.project_sessions(id).next().is_some()
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.colors.background)
            .text_color(theme.colors.foreground)
            .child(header)
            .when(!has_terminal_tabs, |main| {
                main.child(div().flex_none().h(theme.space(6.)))
            })
            .child(body)
            .into_any_element()
    }

    fn render_main_header(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        theme: &UiTheme,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let base = self.base_main_header(window, cx);
        if let Some(section) = self.settings {
            return base
                .child(
                    div()
                        .text_size(theme.text(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(section.label()),
                )
                .child(div().flex_1())
                .children(self.attention_trigger(theme));
        }
        self.project_main_header(base, theme, cx)
    }

    fn base_main_header(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let mut header = self
            .header("main-header", !self.sidebar_open, window, cx)
            .debug_selector(|| "main-header".into());
        if !self.sidebar_open {
            let toggle = self.icon_button(
                "sidebar-open",
                HugeIcon::PanelLeft,
                super::hints::SHOW_SIDEBAR_TIP,
                |this, _, cx| this.toggle_sidebar(cx),
                window,
                cx,
            );
            header = header.child(toggle);
        }
        header
    }

    fn project_main_header(
        &self,
        header: gpui_kit::Stateful<gpui_kit::Div>,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        if self.work_visible(cx) {
            let mut header = header.child(self.work_header.clone());
            if let Some(id) = self.selected {
                header = header
                    .children(self.git_branch_badge(id, theme))
                    .child(self.project_view_switch(id, cx).flex_none());
            }
            return header.children(self.attention_trigger(theme));
        }
        let header = if let Some(project) = self.selected.and_then(|id| self.project(id)) {
            // Name and view switch never shrink; the path truncates first in narrow windows.
            let summary = div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .text_size(theme.text(13.))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .child(project.name.clone()),
                )
                .children(self.git_branch_badge(project.id, theme))
                .child(self.project_view_switch(project.id, cx).flex_none())
                .when(self.show_paths && project.path.is_some(), |el| {
                    el.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.colors.muted_foreground)
                            .child(project.path.as_ref().unwrap().display().to_string()),
                    )
                });
            header.child(summary)
        } else {
            header
        };
        header
            .child(div().flex_1())
            .children(self.attention_trigger(theme))
            .child(div().flex_none().child(self.palette_hint(cx, theme)))
    }

    fn git_branch_badge(&self, project: usize, theme: &UiTheme) -> Option<gpui_kit::Div> {
        let branch = self.git_branches.get(&project)?.as_ref()?;
        Some(
            div()
                .debug_selector(|| "project-git-branch".into())
                .flex_none()
                .max_w(px(160.))
                .truncate()
                .px(px(6.))
                .py(px(2.))
                .rounded(px(5.))
                .bg(theme.colors.muted.opacity(0.6))
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.text(11.))
                .text_color(theme.colors.muted_foreground)
                .child(branch.clone()),
        )
    }

    fn attention_trigger(&self, theme: &UiTheme) -> Option<Menu> {
        (!self.attention.is_empty()).then(|| {
            let style_theme = theme.clone();
            Menu::new(&self.attention_menu, "Needs attention")
                .trigger(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            hugeicon(HugeIcon::BellRing)
                                .size(px(14.))
                                .text_color(theme.colors.warning),
                        )
                        .child(
                            div()
                                .text_size(theme.text(12.))
                                .child(self.attention.len().to_string()),
                        ),
                )
                .trigger_style_with(move |button| {
                    style_button(
                        button,
                        false,
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        &style_theme,
                    )
                })
        })
    }

    fn palette_hint(&self, cx: &mut Context<Self>, theme: &UiTheme) -> impl IntoElement {
        Button::new("palette-hint")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .aria_label("Command palette")
            .on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(theme.colors.muted_foreground)
                    .child("Search commands")
                    .child(Kbd::new(super::hints::PALETTE)),
            )
    }

    fn render_main_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        if let Some(section) = self.settings {
            return self.render_settings(section, cx);
        }
        match self.selected.filter(|id| self.project(*id).is_some()) {
            Some(id) => {
                enter_motion::forget("empty");
                self.render_project_page(id, window, cx)
            }
            None => self.render_empty(None, cx),
        }
    }

    pub(super) fn render_empty(
        &mut self,
        project: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let (title, subtitle, icon) = match project {
            Some(name) => (
                name.to_string(),
                "This workspace is empty.",
                HugeIcon::Folder,
            ),
            None => (
                "No project open".to_string(),
                "Create a project or open a folder to get started.",
                HugeIcon::FolderPlus,
            ),
        };
        self.empty_state(title, subtitle, icon, &theme, cx)
    }

    fn empty_state(
        &self,
        title: String,
        subtitle: &'static str,
        icon: HugeIcon,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let block = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .child(self.empty_icon(icon, theme))
            .child(self.empty_copy(title, subtitle, theme))
            .child(self.empty_actions(cx))
            .child(self.empty_hint("Command palette", super::hints::PALETTE, theme))
            .child(self.empty_hint("New project", super::hints::NEW_PROJECT, theme))
            .child(self.empty_hint("Toggle sidebar", super::hints::SIDEBAR, theme));
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(enter_motion::enter_up(block, ("empty", 0), 0))
            .into_any_element()
    }

    fn empty_icon(&self, icon: HugeIcon, theme: &UiTheme) -> gpui_kit::Div {
        div()
            .size(px(44.))
            .rounded(px(12.))
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.muted.opacity(0.5))
            .flex()
            .items_center()
            .justify_center()
            .mb(px(10.))
            .child(
                hugeicon(icon)
                    .size(px(20.))
                    .text_color(theme.colors.muted_foreground),
            )
    }

    fn empty_copy(&self, title: String, subtitle: &'static str, theme: &UiTheme) -> gpui_kit::Div {
        div()
            .flex()
            .flex_col()
            .items_center()
            .text_size(theme.text(16.))
            .font_weight(FontWeight::MEDIUM)
            .child(title)
            .child(
                div()
                    .text_size(theme.text(13.))
                    .text_color(theme.colors.muted_foreground)
                    .child(subtitle),
            )
    }

    fn empty_actions(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .mt(px(14.))
            .mb(px(14.))
            .flex()
            .gap(px(8.))
            .child(
                Button::new("empty-new")
                    .size(ButtonSize::Sm)
                    .label("New project")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_modal(Modal::Create, window, cx)
                    })),
            )
            .child(
                Button::new("empty-open")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .label("Open folder")
                    .on_click(cx.listener(|this, _, _, cx| this.choose_folder(true, cx))),
            )
    }

    fn empty_hint(
        &self,
        label: &'static str,
        keys: &'static str,
        theme: &UiTheme,
    ) -> gpui_kit::Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .w(px(240.))
            .text_size(theme.text(13.))
            .text_color(theme.colors.muted_foreground)
            .child(label)
            .child(Kbd::new(keys))
    }
}
