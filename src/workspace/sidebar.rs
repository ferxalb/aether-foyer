use super::*;

impl Workspace {
    pub(super) fn render_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let muted = theme.colors.sidebar_muted_foreground();
        let sidebar = self.sidebar_shell(window, cx);
        match self.settings {
            Some(section) => self.settings_sidebar(sidebar, section, muted, cx),
            None => self.projects_sidebar(sidebar, muted, &theme, window, cx),
        }
    }

    fn sidebar_shell(&self, window: &mut Window, cx: &mut Context<Self>) -> Sidebar {
        let toggle = self.icon_button(
            "sidebar-toggle",
            HugeIcon::PanelLeft,
            super::hints::TOGGLE_SIDEBAR_TIP,
            |this, _, cx| this.toggle_sidebar(cx),
            window,
            cx,
        );
        let header = self
            .header("sidebar-header", true, window, cx)
            .justify_end()
            .child(toggle);
        Sidebar::new("sidebar", "Projects")
            .roving_focus(true)
            .header(header)
            .header_padding(px(0.))
    }

    fn settings_sidebar(
        &self,
        mut sidebar: Sidebar,
        current: Section,
        muted: gpui_kit::Rgba,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        sidebar = sidebar.child(
            SidebarItem::new("settings-back", "Back to projects")
                .size(SidebarItemSize::Small)
                .icon(
                    hugeicon(HugeIcon::ArrowLeft)
                        .size(px(16.))
                        .text_color(muted),
                )
                .trailing(Kbd::new("Esc"))
                .on_activate(cx.listener(|this, _, _, cx| {
                    this.settings = None;
                    cx.notify();
                })),
        );
        sidebar = sidebar.child(sidebar_group_label("Settings", cx));
        for section in Section::ALL {
            sidebar = sidebar.child(
                SidebarItem::new(("section", section as usize), section.label())
                    .size(SidebarItemSize::Small)
                    .icon(hugeicon(section.icon()).size(px(16.)).text_color(muted))
                    .selected(current == section)
                    .on_activate(cx.listener(move |this, _, _, cx| {
                        this.settings = Some(section);
                        cx.notify();
                    })),
            );
        }
        div()
            .size_full()
            .child(sidebar.size_full())
            .into_any_element()
    }

    fn projects_sidebar(
        &mut self,
        mut sidebar: Sidebar,
        muted: gpui_kit::Rgba,
        theme: &UiTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        sidebar = self.project_search(sidebar, window, cx);
        let query = self.search.read(cx).value().to_lowercase();
        let mut shown = 0;
        for project in &self.projects {
            if !query.is_empty() && !project.name.to_lowercase().contains(&query) {
                continue;
            }
            shown += 1;
            sidebar = sidebar.child(self.project_row(project, muted, cx));
            if self.project_expanded(project.id) {
                sidebar = self.work_session_rows(sidebar, project.id, muted, window, cx);
            }
        }
        if shown == 0 {
            sidebar = sidebar.child(self.empty_projects_message(theme, muted));
        }
        sidebar = self.settings_footer(sidebar, muted, cx);
        div()
            .size_full()
            .child(sidebar.size_full())
            .into_any_element()
    }

    fn project_search(
        &self,
        mut sidebar: Sidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Sidebar {
        let new_button = self.icon_button(
            "new-project",
            HugeIcon::Plus,
            super::hints::NEW_PROJECT_TIP,
            |this, window, cx| this.open_modal(Modal::Create, window, cx),
            window,
            cx,
        );
        sidebar = sidebar
            .child(
                div()
                    .px(px(2.))
                    .pb(px(4.))
                    .child(Input::new(&self.search).aria_label("Search projects")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(sidebar_group_label("Projects", cx))
                    .child(new_button),
            );
        sidebar
    }

    fn project_expanded(&self, id: usize) -> bool {
        self.selected == Some(id) && self.collapsed_project != Some(id)
    }

    fn project_row(
        &self,
        project: &Project,
        muted: gpui_kit::Rgba,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let id = project.id;
        let expanded = self.project_expanded(id);
        let chevron = if expanded {
            HugeIcon::ChevronDown
        } else {
            HugeIcon::ChevronRight
        };
        let row = SidebarItem::new(("project", id), project.name.clone())
            .size(SidebarItemSize::Small)
            .icon(hugeicon(HugeIcon::Folder).size(px(16.)).text_color(muted))
            .selected(self.selected == Some(id))
            .trailing(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .children(self.project_badge(id, cx))
                    .child(hugeicon(chevron).size(px(12.)).text_color(muted)),
            )
            .on_activate(cx.listener(move |this, _, _, cx| {
                this.collapsed_project = this.project_expanded(id).then_some(id);
                this.selected = Some(id);
                this.usage.open = false;
                cx.notify();
            }));
        let row = Menu::new(&project.menu, "Project actions")
            .w_full()
            .context_area(row);
        // Tests click the real row.
        let row = div()
            .w_full()
            .debug_selector(move || format!("project-row-{id}"))
            .child(row);
        if self.entering_project == Some(id) {
            return enter_motion::fade_in(div().w_full().child(row), ("project-row", id));
        }
        row.into_any_element()
    }

    fn empty_projects_message(&self, theme: &UiTheme, muted: gpui_kit::Rgba) -> gpui_kit::Div {
        let text = if self.projects.is_empty() {
            "No projects yet"
        } else {
            "No matching projects"
        };
        div()
            .px(px(8.))
            .py(px(6.))
            .text_size(theme.text(13.))
            .text_color(muted)
            .child(text)
    }

    fn settings_footer(
        &self,
        sidebar: Sidebar,
        muted: gpui_kit::Rgba,
        cx: &mut Context<Self>,
    ) -> Sidebar {
        let update = self.updates.pending().map(|label| {
            div().debug_selector(|| "open-update".into()).child(
                SidebarItem::new("open-update", label)
                    .size(SidebarItemSize::Small)
                    .icon(
                        hugeicon(HugeIcon::ArrowDown)
                            .size(px(16.))
                            .text_color(muted),
                    )
                    .on_activate(cx.listener(|this, _, _, cx| {
                        this.settings = Some(Section::About);
                        this.usage.open = false;
                        cx.notify();
                    })),
            )
        });
        sidebar.footer(
            div()
                .flex()
                .flex_col()
                .gap(UiTheme::read(cx).space(1.))
                .children(update)
                .child(
                    div().debug_selector(|| "open-usage".into()).child(
                        SidebarItem::new("open-usage", "Usage")
                            .size(SidebarItemSize::Small)
                            .icon(hugeicon(HugeIcon::ChartBar).size(px(16.)).text_color(muted))
                            .selected(self.usage.open)
                            .trailing(Kbd::new(super::hints::USAGE))
                            .on_activate(
                                cx.listener(|this, _, window, cx| this.open_usage(window, cx)),
                            ),
                    ),
                )
                .child(
                    SidebarItem::new("open-settings", "Settings")
                        .size(SidebarItemSize::Small)
                        .icon(hugeicon(HugeIcon::Settings).size(px(16.)).text_color(muted))
                        .trailing(Kbd::new(super::hints::SETTINGS))
                        .on_activate(cx.listener(|this, _, _, cx| {
                            this.settings = Some(Section::General);
                            cx.notify();
                        })),
                ),
        )
    }
}
