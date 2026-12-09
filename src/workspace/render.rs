use super::*;

fn focus_back(
    this: Entity<Workspace>,
) -> impl Fn(bool, crate::ui::dialog::DialogChangeReason, &mut Window, &mut App) + 'static {
    move |open, _, window, cx| {
        if !open {
            let this = this.clone();
            window.defer(cx, move |window, cx| {
                this.update(cx, |workspace, cx| workspace.restore_focus(window, cx));
            });
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_frame(window, cx);
        let content = self.render_workspace_content(window, cx);
        let overlays = self.render_overlays(window, cx);
        self.focus_overlay_fields(window, cx);
        self.render_root(content, overlays, cx)
    }
}

impl Workspace {
    fn prepare_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.persist_if_changed(cx);
        self.ensure_polling(cx);
        self.sync_attention(cx);
        self.sync_new_menu(cx);
        self.sync_work_projects(cx);
        self.sync_git_branch(cx);
        if self.selected != self.last_selected {
            self.last_selected = self.selected;
            self.focus_terminal = true;
            if let Some(id) = self.selected {
                // Re-read `.git/HEAD` off the UI thread whenever switching projects.
                self.git_branches.remove(&id);
                self.sync_git_branch(cx);
            }
        }
        self.sync_welcome_focus(window, cx);
        self.focus_visible_terminal(window, cx);
        self.release_hidden_composer(window, cx);
    }

    fn sync_git_branch(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected else {
            return;
        };
        if self.git_branches.contains_key(&id) || self.git_branch_in_flight.contains(&id) {
            return;
        }
        let Some(path) = self.project(id).and_then(|p| p.path.clone()) else {
            self.git_branches.insert(id, None);
            return;
        };
        self.git_branch_in_flight.insert(id);
        cx.spawn(async move |this, cx| {
            let branch = cx
                .background_executor()
                .spawn(async move { git_branch::read_branch(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.git_branch_in_flight.remove(&id);
                let changed = this.git_branches.get(&id).cloned().flatten() != branch;
                this.git_branches.insert(id, branch);
                if changed {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn focus_visible_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_terminal || self.overlay_open() {
            return;
        }
        self.focus_terminal = false;
        if let Some(view) = self.visible_terminal(cx) {
            window.defer(cx, move |window, cx| {
                view.read(cx).focus_handle(cx).focus(window, cx)
            });
        } else if !self.focus_work(cx) {
            // Nothing focusable is on screen (launcher): keep the root's shortcuts alive.
            window.focus(&self.focus, cx);
        }
    }

    fn render_workspace_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        if self.welcome_active() {
            return self.render_welcome(window, cx);
        }
        let main = self.render_main(window, cx);
        if !self.sidebar_open {
            return main;
        }
        let sidebar = self.render_sidebar(window, cx);
        self.resized_content(sidebar, main, cx)
    }

    fn resized_content(
        &self,
        sidebar: gpui_kit::AnyElement,
        main: gpui_kit::AnyElement,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let weak = cx.entity().downgrade();
        Resizable::new("sidebar-split", "Resize sidebar", self.sidebar_width)
            .size_full()
            .first_limits(PaneLimits::new(px(176.), px(360.)))
            .second_limits(PaneLimits::new(px(320.), px(20000.)))
            .on_resize(move |width, _, cx| {
                let width = *width;
                weak.update(cx, |this, cx| {
                    this.sidebar_width = width;
                    cx.notify();
                })
                .ok();
            })
            .first(sidebar)
            .second(main)
            .into_any_element()
    }

    fn render_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let usage = self.usage.open.then(|| self.render_usage(window, cx));
        let mut overlays: Vec<gpui_kit::AnyElement> = usage.into_iter().collect();
        overlays.extend([
            self.render_palette_dialog(window, cx),
            self.render_switcher_dialog(window, cx),
            self.render_modal_dialog(window, cx),
        ]);
        overlays
    }

    fn render_palette_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let palette = self.palette.clone();
        immediate_dialog_with(
            "palette",
            &self.palette_handle,
            move |_, cx| command_dialog_popup("palette-popup", &palette, cx),
            window,
            cx,
        )
        .on_open_change(focus_back(cx.entity()))
        .items_start()
        .pt(px(96.))
        .into_any_element()
    }

    fn render_switcher_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let switcher = self.switcher.clone();
        immediate_dialog_with(
            "switcher",
            &self.switcher_handle,
            move |_, cx| command_dialog_popup("switcher-popup", &switcher, cx),
            window,
            cx,
        )
        .on_open_change(focus_back(cx.entity()))
        .items_start()
        .pt(px(96.))
        .into_any_element()
    }

    fn render_modal_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let modal = self.modal.clone();
        let (title, description, action, destructive) = self.modal_texts(cx);
        let field_label = modal_field_label(&modal);
        let input = self.name_input.clone();
        let folder = self.pending_folder.clone();
        let handle = self.modal_handle.clone();
        let workspace = cx.entity();
        dialog_with(
            "modal",
            &self.modal_handle,
            move |_, cx| {
                modal_popup(
                    modal,
                    title,
                    description,
                    action,
                    destructive,
                    field_label,
                    input,
                    folder,
                    handle,
                    workspace,
                    cx,
                )
            },
            window,
            cx,
        )
        .on_open_change(focus_back(cx.entity()))
        .into_any_element()
    }

    fn focus_overlay_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_modal_field(window, cx);
        self.focus_switcher_field(window, cx);
        self.focus_palette_field(window, cx);
    }

    fn focus_modal_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_modal_field || !self.modal_handle.is_open() {
            return;
        }
        self.focus_modal_field = false;
        let input = self.name_input.clone();
        window.defer(cx, move |window, cx| {
            input.read(cx).focus_handle(cx).focus(window, cx);
        });
    }

    fn focus_switcher_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_switcher_field || !self.switcher_handle.is_open() {
            return;
        }
        self.focus_switcher_field = false;
        let switcher = self.switcher.clone();
        window.defer(cx, move |window, cx| {
            switcher.update(cx, |p, cx| p.focus(window, cx))
        });
    }

    fn focus_palette_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_palette_field || !self.palette_handle.is_open() {
            return;
        }
        self.focus_palette_field = false;
        let palette = self.palette.clone();
        window.defer(cx, move |window, cx| {
            palette.update(cx, |p, cx| p.focus(window, cx))
        });
    }

    fn render_root(
        &self,
        content: gpui_kit::AnyElement,
        overlays: Vec<gpui_kit::AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = UiTheme::read(cx).clone();
        let root = div()
            .id("root")
            .key_context(if self.settings.is_some() || self.usage.open {
                "Workspace Settings"
            } else {
                "Workspace"
            })
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .bg(theme.colors.sidebar)
            .text_color(theme.colors.foreground)
            .font_family(theme.fonts.body.clone());
        let root = self.bind_window_actions(root);
        let root = self.bind_session_actions(root, cx);
        let root = self.bind_pane_actions(root, cx);
        let root = self.bind_settings_actions(root, cx);
        root.child(
            div()
                .size_full()
                .border_color(theme.colors.sidebar_border)
                .child(content),
        )
        .child(gpui_kit::base::TextSelectionLayer)
        .children(overlays)
    }

    fn bind_window_actions(
        &self,
        root: gpui_kit::Stateful<gpui_kit::Div>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        root.on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
    }

    fn bind_session_actions(
        &self,
        root: gpui_kit::Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        root.on_action(
            cx.listener(|this, _: &TogglePalette, window, cx| this.open_palette(window, cx)),
        )
        .on_action(cx.listener(|this, _: &NewProject, window, cx| {
            this.open_modal(Modal::Create, window, cx)
        }))
        .on_action(cx.listener(|this, _: &OpenFolder, _, cx| this.choose_folder(true, cx)))
        .on_action(cx.listener(|this, _: &NewTerminal, window, cx| {
            if let Some(id) = this.selected.filter(|_| this.settings.is_none()) {
                this.launch_agent(AgentKind::Shell, id, window, cx);
            }
        }))
        .on_action(
            cx.listener(|this, _: &CloseTerminal, window, cx| {
                this.close_active_session(window, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &SwitchSession, window, cx| this.open_switcher(window, cx)),
        )
        .on_action(cx.listener(|this, _: &ToggleInspector, _, cx| this.toggle_inspector(cx)))
        .on_action(cx.listener(|this, _: &MoveTabLeft, _, cx| this.move_active_session(-1, cx)))
        .on_action(cx.listener(|this, _: &MoveTabRight, _, cx| this.move_active_session(1, cx)))
        .on_action(cx.listener(|this, _: &NextTab, _, cx| this.cycle_session(1, cx)))
        .on_action(cx.listener(|this, _: &PrevTab, _, cx| this.cycle_session(-1, cx)))
        .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
    }

    fn bind_pane_actions(
        &self,
        root: gpui_kit::Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        root.on_action(
            cx.listener(|this, _: &SplitRight, window, cx| this.split_new(Axis::Row, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &SplitDown, window, cx| this.split_new(Axis::Column, window, cx)),
        )
        .on_action(cx.listener(|this, _: &FocusPaneLeft, _, cx| this.focus_dir(Dir::Left, cx)))
        .on_action(cx.listener(|this, _: &FocusPaneRight, _, cx| this.focus_dir(Dir::Right, cx)))
        .on_action(cx.listener(|this, _: &FocusPaneUp, _, cx| this.focus_dir(Dir::Up, cx)))
        .on_action(cx.listener(|this, _: &FocusPaneDown, _, cx| this.focus_dir(Dir::Down, cx)))
        .on_action(cx.listener(|this, _: &MovePaneLeft, _, cx| this.move_pane(Dir::Left, cx)))
        .on_action(cx.listener(|this, _: &MovePaneRight, _, cx| this.move_pane(Dir::Right, cx)))
        .on_action(cx.listener(|this, _: &MovePaneUp, _, cx| this.move_pane(Dir::Up, cx)))
        .on_action(cx.listener(|this, _: &MovePaneDown, _, cx| this.move_pane(Dir::Down, cx)))
        .on_action(cx.listener(|this, _: &ResizePaneLeft, _, cx| this.resize_pane(Dir::Left, cx)))
        .on_action(cx.listener(|this, _: &ResizePaneRight, _, cx| this.resize_pane(Dir::Right, cx)))
        .on_action(cx.listener(|this, _: &ResizePaneUp, _, cx| this.resize_pane(Dir::Up, cx)))
        .on_action(cx.listener(|this, _: &ResizePaneDown, _, cx| this.resize_pane(Dir::Down, cx)))
        .on_action(cx.listener(|this, _: &NextPane, _, cx| this.cycle_pane(1, cx)))
        .on_action(cx.listener(|this, _: &PrevPane, _, cx| this.cycle_pane(-1, cx)))
        .on_action(cx.listener(|this, _: &ToggleZoomPane, _, cx| this.toggle_zoom(cx)))
        .on_action(cx.listener(|this, _: &ClosePane, _, cx| this.close_pane(cx)))
        .on_action(
            cx.listener(|this, _: &FindInTerminal, window, cx| this.find_in_terminal(window, cx)),
        )
    }

    fn bind_settings_actions(
        &self,
        root: gpui_kit::Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        root.on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
            this.settings = Some(this.settings.unwrap_or(Section::General));
            this.usage.open = false;
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &OpenUsage, window, cx| this.open_usage(window, cx)))
        .on_action(cx.listener(|this, _: &CloseSettings, window, cx| {
            this.usage.open = false;
            this.settings = None;
            window.focus(&this.focus, cx);
            // The next frame hands the keyboard to the visible terminal or composer.
            this.focus_terminal = true;
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
            this.sidebar_open = true;
            this.settings = None;
            this.search.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }))
    }
}

fn modal_field_label(modal: &Modal) -> &'static str {
    match modal {
        Modal::RenameSession(_) => "Session name",
        Modal::Command(_) => "Command",
        _ => "Project name",
    }
}

fn modal_popup(
    modal: Modal,
    title: &'static str,
    description: SharedString,
    action: &'static str,
    destructive: bool,
    field_label: &'static str,
    input: Entity<InputState>,
    folder: Option<PathBuf>,
    handle: DialogHandle,
    workspace: Entity<Workspace>,
    cx: &mut App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let theme = UiTheme::read(cx).clone();
    dialog_popup("modal-popup", title, cx)
        .child(modal_header(title, description, cx))
        .when(
            !matches!(
                &modal,
                Modal::Remove(_)
                    | Modal::CloseSession(_)
                    | Modal::Quit
                    | Modal::RestoreWorkspace(_)
            ),
            |element| element.child(Input::new(&input).aria_label(field_label)),
        )
        .when(matches!(&modal, Modal::Create), |element| {
            element.child(modal_folder_row(folder, theme, workspace.clone()))
        })
        .child(modal_footer(action, destructive, handle, workspace, cx))
}

fn modal_header(title: &'static str, description: SharedString, cx: &mut App) -> gpui_kit::Div {
    dialog_header(cx)
        .child(dialog_title("modal-title", cx).child(title))
        .child(dialog_description("modal-desc", cx).child(description))
}

fn modal_folder_row(
    folder: Option<PathBuf>,
    theme: UiTheme,
    workspace: Entity<Workspace>,
) -> gpui_kit::Div {
    let choose = move |_: &_, _: &mut Window, cx: &mut App| {
        workspace.update(cx, |this, cx| this.choose_folder(false, cx));
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            Button::new("choose-folder")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .label("Choose folder…")
                .on_click(choose),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme.text(13.))
                .text_color(theme.colors.muted_foreground)
                .child(
                    folder
                        .as_ref()
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|| "No folder selected".into()),
                ),
        )
}

fn modal_footer(
    action: &'static str,
    destructive: bool,
    handle: DialogHandle,
    workspace: Entity<Workspace>,
    cx: &mut App,
) -> gpui_kit::Div {
    let cancel_handle = handle;
    let cancel = move |_: &_, window: &mut Window, cx: &mut App| {
        cancel_handle.close(window, cx);
    };
    let submit = move |_: &_, window: &mut Window, cx: &mut App| {
        workspace.update(cx, |this, cx| this.submit_modal(window, cx));
    };
    dialog_footer(cx)
        .child(
            Button::new("modal-cancel")
                .variant(ButtonVariant::Outline)
                .label("Cancel")
                .on_click(cancel),
        )
        .child(
            Button::new("modal-ok")
                .variant(if destructive {
                    ButtonVariant::Destructive
                } else {
                    ButtonVariant::Default
                })
                .label(action)
                .on_click(submit),
        )
}
