//! The application shell: project sidebar, workspace pane, settings, palette and dialogs.

use std::{path::PathBuf, time::Duration};

use gpui_icons::{LucideIcon, lucide};
use gpui_kit::{
    App, AppContext as _, Focusable as _, ClipboardItem, Context, Entity, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, PathPromptOptions, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, actions, div,
    prelude::FluentBuilder as _, px,
};

mod agents;

use crate::agent::{self, AgentKind, Detected};
use crate::config::Config;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant, style_button},
    command::{CommandEvent, CommandItem, CommandState, command_dialog_popup},
    dialog::{
        DialogHandle, dialog_description, dialog_footer, dialog_header, dialog_popup,
        dialog_title, dialog_with,
    },
    input::{Input, InputEvent, InputState},
    kbd::Kbd,
    menu::{Menu, MenuItem, MenuState},
    resizable::{PaneLimits, Resizable},
    sidebar::{Sidebar, SidebarItem, SidebarItemSize, sidebar_group_label},
    switch::Switch,
    tabs::{Tab, Tabs},
    theme::{Appearance, UiTheme},
    title_bar::{TITLE_BAR_HEIGHT, traffic_light_inset, window_drag_area},
    tooltip::tooltip,
};

actions!(
    aether,
    [
        TogglePalette,
        NewProject,
        OpenFolder,
        ToggleSidebar,
        OpenSettings,
        CloseSettings,
        FocusSearch,
        Quit,
        Minimize,
        Zoom
    ]
);

/// Installs the native application menu bar. GPUI only creates a main menu on
/// macOS when the app asks for one: without it the bar keeps showing the
/// previously active app and Cmd+Q does nothing.
fn install_menus(cx: &mut App) {
    use gpui_kit::{Menu, MenuItem, OsAction, SystemMenuType};
    use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.set_menus([
        Menu::new("AETHER Foyer").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Quit AETHER Foyer", Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Command Palette", TogglePalette),
            MenuItem::action("New Project", NewProject),
            MenuItem::action("Open Folder…", OpenFolder),
            MenuItem::separator(),
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
        ]),
    ]);
}

#[cfg(target_os = "macos")]
macro_rules! m { () => { "cmd-" }; }
#[cfg(not(target_os = "macos"))]
macro_rules! m { () => { "ctrl-" }; }
const SIDEBAR_DEFAULT: f32 = 264.;

struct Project {
    id: usize,
    name: SharedString,
    path: Option<PathBuf>,
    menu: Entity<MenuState>,
}

#[derive(Clone)]
enum Modal {
    Create,
    Rename(usize),
    Remove(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    General,
    Appearance,
    Shortcuts,
    Agents,
    About,
}

impl Section {
    const ALL: [Section; 5] = [
        Section::General,
        Section::Agents,
        Section::Appearance,
        Section::Shortcuts,
        Section::About,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Agents => "Agents",
            Self::Appearance => "Appearance",
            Self::Shortcuts => "Keyboard shortcuts",
            Self::About => "About",
        }
    }
    fn icon(self) -> LucideIcon {
        match self {
            Self::General => LucideIcon::SlidersHorizontal,
            Self::Agents => LucideIcon::Bot,
            Self::Appearance => LucideIcon::Palette,
            Self::Shortcuts => LucideIcon::Keyboard,
            Self::About => LucideIcon::Info,
        }
    }
}

pub struct Workspace {
    focus: FocusHandle,
    projects: Vec<Project>,
    next_id: usize,
    selected: Option<usize>,
    search: Entity<InputState>,
    name_input: Entity<InputState>,
    palette: Entity<CommandState>,
    palette_handle: DialogHandle,
    modal_handle: DialogHandle,
    modal: Modal,
    pending_folder: Option<PathBuf>,
    sidebar_width: Pixels,
    sidebar_open: bool,
    settings: Option<Section>,
    appearance: Appearance,
    confirm_remove: bool,
    show_paths: bool,
    track_claude: bool,
    agents: Detected,
    sessions: Vec<agents::SessionView>,
    agent_notice: Option<SharedString>,
    poll_task: Option<Task<()>>,
    /// Terminal.app hooks; replaced in tests so they never touch the real Terminal.
    launcher: fn(&str) -> Result<String, String>,
    focuser: fn(&str) -> Result<bool, String>,
    config_path: Option<PathBuf>,
    bounds: Option<[f32; 4]>,
    last_config: Config,
    save_task: Option<Task<()>>,
    /// Set when a dialog opens; the first rendered frame then moves focus into its field.
    focus_modal_field: bool,
    focus_palette_field: bool,
    _subs: Vec<Subscription>,
}

impl Workspace {
    pub fn new(
        config: Config,
        config_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.bind_keys([
            KeyBinding::new(concat!(m!(), "k"), TogglePalette, None),
            KeyBinding::new(concat!(m!(), "n"), NewProject, None),
            KeyBinding::new(concat!(m!(), "o"), OpenFolder, None),
            KeyBinding::new(concat!(m!(), "b"), ToggleSidebar, None),
            KeyBinding::new(concat!(m!(), ","), OpenSettings, None),
            KeyBinding::new(concat!(m!(), "f"), FocusSearch, None),
            KeyBinding::new("escape", CloseSettings, Some("Settings")),
            KeyBinding::new(concat!(m!(), "q"), Quit, None),
            KeyBinding::new(concat!(m!(), "m"), Minimize, None),
        ]);
        install_menus(cx);
        let focus = cx.focus_handle();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search projects"));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Project name"));
        let palette = cx.new(|cx| CommandState::new([], window, cx));
        let mut subs = vec![
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.subscribe_in(&name_input, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit_modal(window, cx);
                }
            }),
            cx.subscribe_in(&palette, window, |this, _, event, window, cx| match event {
                CommandEvent::Confirm(value) => {
                    this.palette_handle.close(window, cx);
                    let value = value.clone();
                    this.run_command(&value, window, cx);
                }
                CommandEvent::Cancel => this.palette_handle.close(window, cx),
                CommandEvent::Query(_) => {}
            }),
        ];
        subs.push(cx.observe_window_bounds(window, |this, window, cx| {
            if !window.is_fullscreen() && !window.is_maximized() {
                let b = window.bounds();
                this.bounds = Some([
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                ]);
                cx.notify();
            }
        }));
        subs.push(cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh_sessions(cx);
            }
        }));
        subs.push(cx.on_app_quit(|this, _| {
            this.save_now();
            async {}
        }));
        window.focus(&focus, cx);
        if std::env::var_os("AETHER_TIMING").is_some() {
            window.on_next_frame(|_, _| {
                if let Some(t) = crate::START.get() {
                    eprintln!("first frame: {:?}", t.elapsed());
                }
            });
        }

        let mut this = Self {
            focus,
            projects: Vec::new(),
            next_id: 1,
            selected: None,
            search,
            name_input,
            palette,
            palette_handle: DialogHandle::new(false),
            modal_handle: DialogHandle::new(false),
            modal: Modal::Create,
            pending_folder: None,
            sidebar_width: px(config.sidebar_width),
            sidebar_open: config.sidebar_open,
            settings: None,
            appearance: match config.appearance.as_str() {
                "light" => Appearance::Light,
                "system" => Appearance::System,
                _ => Appearance::Dark,
            },
            confirm_remove: config.confirm_remove,
            show_paths: config.show_paths,
            track_claude: config.track_claude,
            agents: Detected::detect(),
            sessions: Vec::new(),
            agent_notice: None,
            poll_task: None,
            launcher: agent::terminal_launch,
            focuser: agent::terminal_focus,
            config_path,
            bounds: config.window,
            last_config: config.clone(),
            save_task: None,
            focus_modal_field: false,
            focus_palette_field: false,
            _subs: subs,
        };
        for (name, path) in &config.projects {
            this.push_project(name.clone().into(), path.clone(), cx);
        }
        this.selected = config.selected.and_then(|i| this.projects.get(i)).map(|p| p.id);
        if let Some(base) = this.data_dir() {
            agent::prune(&base, Duration::from_secs(14 * 24 * 3600));
        }
        this.refresh_sessions(cx);
        // Demo data for visual inspection only: AETHER_DEMO=1.
        if std::env::var_os("AETHER_DEMO").is_some() {
            this.config_path = None;
            for name in ["foyer", "gpuicn", "karya-site", "notes", "dotfiles"] {
                this.add_project(name.into(), None, cx);
            }
            this.selected = Some(1);
            let mode = std::env::var("AETHER_DEMO").unwrap_or_default();
            window.defer(cx, move |window, cx| {
                let Some(entity) = window.root::<Workspace>().flatten() else { return };
                entity.update(cx, |t, cx| match mode.as_str() {
                    "palette" => t.open_palette(window, cx),
                    "settings" => t.settings = Some(Section::General),
                    "appearance" => t.settings = Some(Section::Appearance),
                    "new" => t.open_modal(Modal::Create, window, cx),
                    "folder" => t.choose_folder(true, cx),
                    "remove" => t.open_modal(Modal::Remove(2), window, cx),
                    "menu" => {
                        let menu = t.projects[1].menu.clone();
                        menu.update(cx, |m, cx| m.open_at(Some(gpui_kit::point(px(300.), px(200.))), window, cx));
                    }
                    _ => {}
                });
                cx.notify(entity.entity_id());
            });
        }
        this
    }

    // ---- state changes -------------------------------------------------

    fn push_project(&mut self, name: SharedString, path: Option<PathBuf>, cx: &mut Context<Self>) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let menu = self.build_menu(id, path.is_some(), cx);
        self.projects.push(Project { id, name, path, menu });
        id
    }

    fn add_project(&mut self, name: SharedString, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.selected = Some(self.push_project(name, path, cx));
        cx.notify();
    }

    fn snapshot(&self) -> Config {
        Config {
            projects: self.projects.iter().map(|p| (p.name.to_string(), p.path.clone())).collect(),
            selected: self.selected.and_then(|id| self.projects.iter().position(|p| p.id == id)),
            appearance: match self.appearance {
                Appearance::Dark => "dark",
                Appearance::Light => "light",
                Appearance::System => "system",
            }
            .into(),
            confirm_remove: self.confirm_remove,
            show_paths: self.show_paths,
            track_claude: self.track_claude,
            sidebar_open: self.sidebar_open,
            sidebar_width: f32::from(self.sidebar_width),
            window: self.bounds,
        }
    }

    fn save_now(&mut self) {
        let config = self.snapshot();
        if let Some(path) = &self.config_path {
            if let Err(err) = config.save(path) {
                eprintln!("could not save configuration: {err}");
            }
        }
        self.last_config = config;
    }

    /// Called from render: when persistent state changed, write it after a short quiet period.
    fn persist_if_changed(&mut self, cx: &mut Context<Self>) {
        if self.config_path.is_none() || self.snapshot() == self.last_config {
            return;
        }
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            this.update(cx, |t, _| t.save_now()).ok();
        }));
    }

    fn build_menu(&self, id: usize, has_path: bool, cx: &mut Context<Self>) -> Entity<MenuState> {
        let items = self.menu_items(id, has_path, cx);
        cx.new(|cx| MenuState::new(items, cx).width(px(208.)))
    }

    /// Re-evaluates which menu entries are enabled (e.g. after agents are re-detected).
    fn rebuild_menus(&mut self, cx: &mut Context<Self>) {
        let jobs: Vec<_> = self
            .projects
            .iter()
            .map(|p| (p.menu.clone(), self.menu_items(p.id, p.path.is_some(), cx)))
            .collect();
        for (menu, items) in jobs {
            menu.update(cx, |m, cx| m.set_items(items, cx));
        }
    }

    fn menu_items(&self, id: usize, has_path: bool, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let this = cx.entity().downgrade();
        let act = move |f: fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>)| {
            let this: WeakEntity<Workspace> = this.clone();
            move |_: &_, window: &mut Window, cx: &mut App| {
                this.update(cx, |t, cx| f(t, id, window, cx)).ok();
            }
        };
        let launch = |kind: AgentKind| !self.launch_ok(kind, has_path);
        vec![
            MenuItem::new("open", "Open")
                .icon(LucideIcon::FolderOpen)
                .on_click(act(|t, id, _, cx| {
                    t.selected = Some(id);
                    cx.notify();
                })),
            MenuItem::new("rename", "Rename…")
                .icon(LucideIcon::Pencil)
                .shortcut("f2")
                .on_click(act(|t, id, w, cx| t.open_modal(Modal::Rename(id), w, cx))),
            MenuItem::separator(),
            MenuItem::new("launch-claude", "Launch Claude Code")
                .icon(LucideIcon::Sparkles)
                .disabled(launch(AgentKind::Claude))
                .on_click(act(|t, id, _, cx| t.launch_agent(AgentKind::Claude, id, cx))),
            MenuItem::new("launch-codex", "Launch Codex")
                .icon(LucideIcon::Bot)
                .disabled(launch(AgentKind::Codex))
                .on_click(act(|t, id, _, cx| t.launch_agent(AgentKind::Codex, id, cx))),
            MenuItem::new("launch-shell", "Open shell in Terminal")
                .icon(LucideIcon::SquareTerminal)
                .disabled(launch(AgentKind::Shell))
                .on_click(act(|t, id, _, cx| t.launch_agent(AgentKind::Shell, id, cx))),
            MenuItem::separator(),
            MenuItem::new("reveal", "Reveal in Finder")
                .icon(LucideIcon::ExternalLink)
                .disabled(!has_path)
                .on_click(act(|t, id, _, cx| {
                    if let Some(path) = t.project(id).and_then(|p| p.path.clone()) {
                        cx.reveal_path(&path);
                    }
                })),
            MenuItem::new("copy", "Copy path")
                .icon(LucideIcon::Copy)
                .disabled(!has_path)
                .on_click(act(|t, id, _, cx| {
                    if let Some(path) = t.project(id).and_then(|p| p.path.clone()) {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            path.display().to_string(),
                        ));
                    }
                })),
            MenuItem::separator(),
            MenuItem::new("remove", "Remove project")
                .icon(LucideIcon::Trash2)
                .on_click(act(|t, id, w, cx| {
                    if t.confirm_remove {
                        t.open_modal(Modal::Remove(id), w, cx);
                    } else {
                        t.remove_project(id, cx);
                    }
                })),
        ]
    }

    fn project(&self, id: usize) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    fn remove_project(&mut self, id: usize, cx: &mut Context<Self>) {
        self.projects.retain(|p| p.id != id);
        if self.selected == Some(id) {
            self.selected = None;
        }
        cx.notify();
    }

    fn open_modal(&mut self, modal: Modal, window: &mut Window, cx: &mut Context<Self>) {
        let initial = match &modal {
            Modal::Rename(id) => self.project(*id).map(|p| p.name.clone()).unwrap_or_default(),
            _ => SharedString::default(),
        };
        self.pending_folder = None;
        self.name_input
            .update(cx, |input, cx| input.set_value(initial, window, cx));
        self.modal = modal.clone();
        self.modal_handle.open(window, cx);
        self.focus_modal_field = !matches!(modal, Modal::Remove(_));
        cx.notify();
    }

    fn submit_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.modal_handle.is_open() {
            return;
        }
        let typed = self.name_input.read(cx).value().trim().to_string();
        match self.modal.clone() {
            Modal::Create => {
                let folder = self.pending_folder.take();
                let name = if typed.is_empty() {
                    folder
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                } else {
                    typed
                };
                if name.is_empty() {
                    return;
                }
                self.add_project(name.into(), folder, cx);
            }
            Modal::Rename(id) => {
                if typed.is_empty() {
                    return;
                }
                if let Some(p) = self.projects.iter_mut().find(|p| p.id == id) {
                    p.name = typed.into();
                }
            }
            Modal::Remove(id) => self.remove_project(id, cx),
        }
        self.modal_handle.close(window, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn choose_folder(&mut self, open_as_project: bool, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    this.update(cx, |t, cx| {
                        if open_as_project {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| "Project".into());
                            t.add_project(name.into(), Some(path), cx);
                        } else {
                            t.pending_folder = Some(path);
                            cx.notify();
                        }
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_handle.is_open() {
            self.palette_handle.close(window, cx);
            return;
        }
        let mut items = vec![
            CommandItem::new("new", "New project")
                .group("Actions")
                .icon(LucideIcon::FolderPlus)
                .shortcut("secondary-n"),
            CommandItem::new("open-folder", "Open folder…")
                .group("Actions")
                .icon(LucideIcon::FolderOpen)
                .shortcut("secondary-o"),
            CommandItem::new("sidebar", "Toggle sidebar")
                .group("Actions")
                .icon(LucideIcon::PanelLeft)
                .shortcut("secondary-b"),
            CommandItem::new("settings", "Open settings")
                .group("Actions")
                .icon(LucideIcon::Settings)
                .shortcut("secondary-,"),
            CommandItem::new("appearance:dark", "Theme: Dark")
                .group("Appearance")
                .icon(LucideIcon::Moon),
            CommandItem::new("appearance:light", "Theme: Light")
                .group("Appearance")
                .icon(LucideIcon::Sun),
            CommandItem::new("appearance:system", "Theme: System")
                .group("Appearance")
                .icon(LucideIcon::Monitor),
        ];
        let projects = self.projects.iter().map(|p| {
            CommandItem::new(format!("project:{}", p.id), p.name.clone())
                .group("Projects")
                .icon(LucideIcon::Folder)
                .keywords(["project", "open"])
        });
        items.splice(0..0, projects);
        if let Some(path) = self.selected.and_then(|id| self.project(id)).map(|p| p.path.is_some()) {
            for (kind, icon) in [
                (AgentKind::Claude, LucideIcon::Sparkles),
                (AgentKind::Codex, LucideIcon::Bot),
                (AgentKind::Shell, LucideIcon::SquareTerminal),
            ] {
                if self.launch_ok(kind, path) {
                    let label = match kind {
                        AgentKind::Shell => "Open shell in Terminal".to_string(),
                        k => format!("Launch {}", k.label()),
                    };
                    items.push(
                        CommandItem::new(format!("launch:{}", kind.key()), label)
                            .group("Agents")
                            .icon(icon)
                            .keywords(["agent", "terminal", "project"]),
                    );
                }
            }
        }
        self.palette.update(cx, |palette, cx| {
            palette.set_items(items, cx);
            palette.set_query("", window, cx);
        });
        self.palette_handle.open(window, cx);
        self.focus_palette_field = true;
    }

    fn run_command(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        match value {
            "new" => self.open_modal(Modal::Create, window, cx),
            "open-folder" => self.choose_folder(true, cx),
            "sidebar" => self.toggle_sidebar(cx),
            "settings" => self.settings = Some(Section::General),
            "appearance:dark" => self.set_appearance(Appearance::Dark, cx),
            "appearance:light" => self.set_appearance(Appearance::Light, cx),
            "appearance:system" => self.set_appearance(Appearance::System, cx),
            v => {
                if let Some(kind) = v.strip_prefix("launch:").and_then(AgentKind::from_key) {
                    if let Some(id) = self.selected {
                        self.launch_agent(kind, id, cx);
                    }
                } else if let Some(id) = v.strip_prefix("project:").and_then(|s| s.parse().ok()) {
                    self.selected = Some(id);
                    self.settings = None;
                }
            }
        }
        cx.notify();
    }

    /// Dialogs hand focus back to nothing when they close; keep the shortcuts alive.
    fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.palette_handle.is_open() && !self.modal_handle.is_open() {
            window.focus(&self.focus, cx);
        }
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        self.appearance = appearance;
        UiTheme::set_appearance(cx, appearance);
        cx.notify();
    }

    // ---- rendering -----------------------------------------------------

    fn icon_button(
        &self,
        id: &'static str,
        icon: LucideIcon,
        label: &'static str,
        on_click: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let theme = UiTheme::read(cx).clone();
        let color = theme.colors.muted_foreground;
        let button = style_button(
            gpui_kit::base::Button::new(id),
            false,
            ButtonVariant::Ghost,
            ButtonSize::IconSm,
            &theme,
        )
            .accessibility_label(label)
            .child(lucide(icon).size(px(16.)).text_color(color))
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)));
        tooltip((id, 1usize), label, button, window, cx)
    }

    fn header(
        &self,
        id: &'static str,
        left_inset: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let inset = if left_inset { traffic_light_inset(window).max(px(12.)) } else { px(12.) };
        let bar = div()
            .id(id)
            .flex_shrink_0()
            .w_full()
            .h(TITLE_BAR_HEIGHT + px(6.))
            .pl(inset)
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(6.));
        window_drag_area(id, bar, window, cx)
    }

    fn render_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let muted = theme.colors.sidebar_muted_foreground();
        let settings = self.settings;

        let toggle = self.icon_button(
            "sidebar-toggle",
            LucideIcon::PanelLeft,
            "Toggle sidebar (⌘B)",
            |t, _, cx| t.toggle_sidebar(cx),
            window,
            cx,
        );
        let header = self
            .header("sidebar-header", true, window, cx)
            .justify_end()
            .child(toggle);

        let mut sidebar = Sidebar::new("sidebar", "Projects")
            .roving_focus(true)
            .header(header)
            .header_padding(px(0.));

        if let Some(current) = settings {
            sidebar = sidebar.child(
                SidebarItem::new("settings-back", "Back to projects")
                    .size(SidebarItemSize::Small)
                .icon(lucide(LucideIcon::ArrowLeft).size(px(16.)).text_color(muted))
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
                .icon(lucide(section.icon()).size(px(16.)).text_color(muted))
                        .selected(current == section)
                        .on_activate(cx.listener(move |this, _, _, cx| {
                            this.settings = Some(section);
                            cx.notify();
                        })),
                );
            }
            return div()
                .size_full()
                .child(sidebar.size_full())
                .into_any_element();
        }

        let query = self.search.read(cx).value().to_lowercase();
        let new_button = self.icon_button(
            "new-project",
            LucideIcon::Plus,
            "New project (⌘N)",
            |t, w, cx| t.open_modal(Modal::Create, w, cx),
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

        let mut shown = 0;
        for project in self.projects.iter() {
            if !query.is_empty() && !project.name.to_lowercase().contains(&query) {
                continue;
            }
            shown += 1;
            let id = project.id;
            let row = SidebarItem::new(("project", id), project.name.clone())
                .size(SidebarItemSize::Small)
                .icon(lucide(LucideIcon::Folder).size(px(16.)).text_color(muted))
                .selected(self.selected == Some(id))
                .when(self.project_needs_input(id), |row| {
                    row.trailing(lucide(LucideIcon::BellRing).size(px(14.)).text_color(theme.colors.warning))
                })
                .on_activate(cx.listener(move |this, _, _, cx| {
                    this.selected = Some(id);
                    cx.notify();
                }));
            sidebar = sidebar.child(Menu::new(&project.menu, "Project actions").w_full().context_area(row));
        }
        if shown == 0 {
            let text = if self.projects.is_empty() {
                "No projects yet"
            } else {
                "No matching projects"
            };
            sidebar = sidebar.child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(theme.text(13.))
                    .text_color(muted)
                    .child(text),
            );
        }

        sidebar = sidebar.footer(
            div()
                .flex()
                .flex_col()
                .child(
                    SidebarItem::new("open-settings", "Settings")
                        .size(SidebarItemSize::Small)
                .icon(lucide(LucideIcon::Settings).size(px(16.)).text_color(muted))
                        .trailing(Kbd::new("⌘,"))
                        .on_activate(cx.listener(|this, _, _, cx| {
                            this.settings = Some(Section::General);
                            cx.notify();
                        })),
                ),
        );
        div().size_full().child(sidebar.size_full()).into_any_element()
    }

    fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let mut header = self.header("main-header", !self.sidebar_open, window, cx);
        if !self.sidebar_open {
            let toggle = self.icon_button(
                "sidebar-open",
                LucideIcon::PanelLeft,
                "Show sidebar (⌘B)",
                |t, _, cx| t.toggle_sidebar(cx),
                window,
                cx,
            );
            header = header.child(toggle);
        }

        let body;
        if let Some(section) = self.settings {
            header = header.child(
                div()
                    .text_size(theme.text(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(section.label()),
            );
            body = self.render_settings(section, cx);
        } else {
            let project = self.selected.and_then(|id| self.project(id));
            if let Some(p) = project {
                header = header.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(theme.text(13.))
                        .child(div().font_weight(FontWeight::MEDIUM).child(p.name.clone()))
                        .when(self.show_paths && p.path.is_some(), |el| {
                            el.child(div().text_color(c.muted_foreground).child(
                                p.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
                            ))
                        }),
                );
            }
            header = header.child(div().flex_1()).child(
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
                            .text_color(c.muted_foreground)
                            .child("Search commands")
                            .child(Kbd::new("⌘K")),
                    ),
            );
            body = match self.selected.filter(|id| self.project(*id).is_some()) {
                Some(id) => self.render_project(id, cx),
                None => self.render_empty(None, cx),
            };
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c.background)
            .text_color(c.foreground)
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_empty(&mut self, project: Option<SharedString>, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let (title, subtitle, icon) = match &project {
            Some(name) => (name.to_string(), "This workspace is empty.".to_string(), LucideIcon::Folder),
            None => (
                "No project open".to_string(),
                "Create a project or open a folder to get started.".to_string(),
                LucideIcon::FolderPlus,
            ),
        };
        let hint = |label: &'static str, keys: &'static str| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .w(px(240.))
                .text_size(theme.text(13.))
                .text_color(c.muted_foreground)
                .child(label)
                .child(Kbd::new(keys))
        };
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .size(px(44.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(c.border)
                            .bg(c.muted.opacity(0.5))
                            .flex()
                            .items_center()
                            .justify_center()
                            .mb(px(10.))
                            .child(lucide(icon).size(px(20.)).text_color(c.muted_foreground)),
                    )
                    .child(
                        div()
                            .text_size(theme.text(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme.text(13.))
                            .text_color(c.muted_foreground)
                            .child(subtitle),
                    )
                    .child(
                        div()
                            .mt(px(14.))
                            .mb(px(14.))
                            .flex()
                            .gap(px(8.))
                            .child(
                                Button::new("empty-new")
                                    .size(ButtonSize::Sm)
                                    .label("New project")
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.open_modal(Modal::Create, w, cx)
                                    })),
                            )
                            .child(
                                Button::new("empty-open")
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::Sm)
                                    .label("Open folder")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.choose_folder(true, cx)
                                    })),
                            ),
                    )
                    .child(hint("Command palette", "⌘K"))
                    .child(hint("New project", "⌘N"))
                    .child(hint("Toggle sidebar", "⌘B")),
            )
            .into_any_element()
    }

    fn render_settings(&mut self, section: Section, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let row = |title: SharedString, desc: SharedString, control: gpui_kit::AnyElement| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(24.))
                .py(px(14.))
                .border_b_1()
                .border_color(c.border)
                .child(
                    div()
                        .flex()
                        .flex_col()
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
                                .text_color(c.muted_foreground)
                                .child(desc),
                        ),
                )
                .child(control)
        };
        let content = match section {
            Section::General => div()
                .child(row(
                    "Confirm before removing".into(),
                    "Ask for confirmation when removing a project from the sidebar.".into(),
                    Switch::new("confirm-remove")
                        .aria_label("Confirm before removing")
                        .checked(self.confirm_remove)
                        .on_change(cx.listener(|this, v: &bool, _, cx| {
                            this.confirm_remove = *v;
                            cx.notify();
                        }))
                        .into_any_element(),
                ))
                .child(row(
                    "Show project path".into(),
                    "Display the folder path next to the project name in the header.".into(),
                    Switch::new("show-paths")
                        .aria_label("Show project path")
                        .checked(self.show_paths)
                        .on_change(cx.listener(|this, v: &bool, _, cx| {
                            this.show_paths = *v;
                            cx.notify();
                        }))
                        .into_any_element(),
                ))
                .child(row(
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
                )),
            Section::Agents => self.render_agent_settings(&row, cx),
            Section::Appearance => {
                let selected = match self.appearance {
                    Appearance::Dark => "dark",
                    Appearance::Light => "light",
                    Appearance::System => "system",
                };
                let weak = cx.entity().downgrade();
                div().child(row(
                    "Theme".into(),
                    "Follow the system or pick a fixed appearance.".into(),
                    Tabs::new("appearance")
                        .aria_label("Theme")
                        .selected(selected)
                        .item(Tab::new("tab-system", "system", "System"))
                        .item(Tab::new("tab-light", "light", "Light"))
                        .item(Tab::new("tab-dark", "dark", "Dark"))
                        .on_change(move |v, _, cx| {
                            let a = match v.as_ref() {
                                "light" => Appearance::Light,
                                "system" => Appearance::System,
                                _ => Appearance::Dark,
                            };
                            weak.update(cx, |t, cx| t.set_appearance(a, cx)).ok();
                        })
                        .into_any_element(),
                ))
            }
            Section::Shortcuts => {
                let mut list = div();
                for (label, keys) in [
                    ("Command palette", "⌘K"),
                    ("New project", "⌘N"),
                    ("Open folder", "⌘O"),
                    ("Toggle sidebar", "⌘B"),
                    ("Search projects", "⌘F"),
                    ("Settings", "⌘,"),
                    ("Leave settings", "Esc"),
                ] {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .py(px(11.))
                            .border_b_1()
                            .border_color(c.border)
                            .text_size(theme.text(14.))
                            .child(label)
                            .child(Kbd::new(keys)),
                    );
                }
                list
            }
            Section::About => div()
                .child(row(
                    "AETHER Foyer".into(),
                    "A native, project-first workspace. Built with Rust and GPUI.".into(),
                    div()
                        .text_size(theme.text(13.))
                        .text_color(c.muted_foreground)
                        .child(concat!("v", env!("CARGO_PKG_VERSION")))
                        .into_any_element(),
                )),
        };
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
}

fn focus_back(
    this: Entity<Workspace>,
) -> impl Fn(bool, crate::ui::dialog::DialogChangeReason, &mut Window, &mut App) + 'static {
    move |open, _, window, cx| {
        if !open {
            let this = this.clone();
            window.defer(cx, move |window, cx| {
                this.update(cx, |t, cx| t.restore_focus(window, cx));
            });
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.persist_if_changed(cx);
        self.ensure_polling(cx);
        let theme = UiTheme::read(cx).clone();
        let c = &theme.colors;
        let main = self.render_main(window, cx);

        let content = if self.sidebar_open {
            let sidebar = self.render_sidebar(window, cx);
            let weak = cx.entity().downgrade();
            Resizable::new("sidebar-split", "Resize sidebar", self.sidebar_width)
                .size_full()
                .first_limits(PaneLimits::new(px(200.), px(420.)))
                .second_limits(PaneLimits::new(px(320.), px(20000.)))
                .on_resize(move |w, _, cx| {
                    let w = *w;
                    weak.update(cx, |t, cx| {
                        t.sidebar_width = w;
                        cx.notify();
                    })
                    .ok();
                })
                .first(sidebar)
                .second(main)
                .into_any_element()
        } else {
            main
        };

        let this = cx.entity();
        let palette = self.palette.clone();
        let palette_dialog = dialog_with(
            "palette",
            &self.palette_handle,
            move |_, cx| command_dialog_popup("palette-popup", &palette, cx),
            window,
            cx,
        )
        .on_open_change(focus_back(cx.entity()))
        .items_start()
        .pt(px(96.));

        let modal = self.modal.clone();
        let focus_back_modal = focus_back(cx.entity());
        let name_input = self.name_input.clone();
        let folder = self.pending_folder.clone();
        let handle = self.modal_handle.clone();
        let project_name = match &modal {
            Modal::Remove(id) => self.project(*id).map(|p| p.name.clone()),
            _ => None,
        };
        let modal_dialog = dialog_with(
            "modal",
            &self.modal_handle,
            move |_, cx| {
                let (title, desc, action, destructive) = match &modal {
                    Modal::Create => ("New project", "Name your project, or pick a folder to open.", "Create", false),
                    Modal::Rename(_) => ("Rename project", "Choose a new name for this project.", "Rename", false),
                    Modal::Remove(_) => ("Remove project", "", "Remove", true),
                };
                let desc: SharedString = match (&modal, &project_name) {
                    (Modal::Remove(_), Some(name)) => {
                        format!("“{name}” will be removed from the sidebar. Files on disk are not touched.").into()
                    }
                    _ => desc.into(),
                };
                let t = UiTheme::read(cx).clone();
                let submit = {
                    let this = this.clone();
                    move |_: &_, window: &mut Window, cx: &mut App| {
                        this.update(cx, |t, cx| t.submit_modal(window, cx));
                    }
                };
                let choose = {
                    let this = this.clone();
                    move |_: &_, _: &mut Window, cx: &mut App| {
                        this.update(cx, |t, cx| t.choose_folder(false, cx));
                    }
                };
                let close = {
                    let handle = handle.clone();
                    move |_: &_, window: &mut Window, cx: &mut App| handle.close(window, cx)
                };
                dialog_popup("modal-popup", title, cx)
                    .child(
                        dialog_header(cx)
                            .child(dialog_title("modal-title", cx).child(title))
                            .child(dialog_description("modal-desc", cx).child(desc)),
                    )
                    .when(!destructive, |el| {
                        el.child(Input::new(&name_input).aria_label("Project name"))
                    })
                    .when(matches!(modal, Modal::Create), |el| {
                        el.child(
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
                                        .text_size(t.text(13.))
                                        .text_color(t.colors.muted_foreground)
                                        .child(
                                            folder
                                                .as_ref()
                                                .map(|p| p.display().to_string())
                                                .unwrap_or_else(|| "No folder selected".into()),
                                        ),
                                ),
                        )
                    })
                    .child(
                        dialog_footer(cx)
                            .child(
                                Button::new("modal-cancel")
                                    .variant(ButtonVariant::Outline)
                                    .label("Cancel")
                                    .on_click(close),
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
                            ),
                    )
            },
            window,
            cx,
        )
        .on_open_change(focus_back_modal);

        // Dialogs claim focus while they mount; move it to their field once they have.
        if self.focus_modal_field && self.modal_handle.is_open() {
            self.focus_modal_field = false;
            let input = self.name_input.clone();
            window.defer(cx, move |window, cx| {
                let focus = input.read(cx).focus_handle(cx);
                focus.focus(window, cx);
            });
        }
        if self.focus_palette_field && self.palette_handle.is_open() {
            self.focus_palette_field = false;
            let palette = self.palette.clone();
            window.defer(cx, move |window, cx| palette.update(cx, |p, cx| p.focus(window, cx)));
        }

        let sidebar_border = c.sidebar_border;
        div()
            .id("root")
            .key_context(if self.settings.is_some() { "Workspace Settings" } else { "Workspace" })
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .bg(c.sidebar)
            .text_color(c.foreground)
            .font_family(theme.fonts.body.clone())
            .on_action(|_: &Minimize, w, _| w.minimize_window())
            .on_action(|_: &Zoom, w, _| w.zoom_window())
            .on_action(cx.listener(|this, _: &TogglePalette, w, cx| this.open_palette(w, cx)))
            .on_action(cx.listener(|this, _: &NewProject, w, cx| this.open_modal(Modal::Create, w, cx)))
            .on_action(cx.listener(|this, _: &OpenFolder, _, cx| this.choose_folder(true, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.settings = Some(this.settings.unwrap_or(Section::General));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CloseSettings, w, cx| {
                this.settings = None;
                w.focus(&this.focus, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, w, cx| {
                this.sidebar_open = true;
                this.settings = None;
                let focus = this.search.read(cx).focus_handle(cx);
                focus.focus(w, cx);
                cx.notify();
            }))
            .child(div().size_full().border_color(sidebar_border).child(content))
            .child(palette_dialog)
            .child(modal_dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Entity, MouseButton, TestAppContext, VisualTestContext, point};

    fn open(
        cx: &mut TestAppContext,
        config: Config,
        path: Option<PathBuf>,
    ) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.update(crate::ui::theme::init);
        let (view, cx) = cx.add_window_view(move |window, cx| Workspace::new(config, path, window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (view, cx)
    }

    fn seeded() -> Config {
        Config {
            projects: vec![("alpha".into(), None), ("beta".into(), None), ("gamma".into(), None)],
            selected: Some(0),
            ..Config::default()
        }
    }

    #[gpui_kit::test]
    fn shortcuts_drive_palette_settings_sidebar_and_search(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, seeded(), None);
        let state = |cx: &mut VisualTestContext| {
            view.read_with(cx, |t, _| {
                (t.palette_handle.is_open(), t.settings.is_some(), t.sidebar_open, t.modal_handle.is_open())
            })
        };
        cx.simulate_keystrokes("cmd-k");
        assert_eq!(state(cx), (true, false, true, false), "cmd-k opens the palette");
        cx.simulate_keystrokes("escape");
        assert!(!state(cx).0, "escape closes the palette");
        cx.simulate_keystrokes("cmd-,");
        assert!(state(cx).1, "cmd-, opens settings");
        cx.simulate_keystrokes("escape");
        assert!(!state(cx).1, "escape leaves settings");
        cx.simulate_keystrokes("cmd-b");
        assert!(!state(cx).2, "cmd-b collapses the sidebar");
        cx.simulate_keystrokes("cmd-b");
        assert!(state(cx).2);
        cx.simulate_keystrokes("cmd-n");
        assert!(state(cx).3, "cmd-n opens the dialog");
        cx.simulate_keystrokes("escape");
        assert!(!state(cx).3, "escape closes the dialog");
        cx.simulate_keystrokes("cmd-f");
        let focused = view.read_with(cx, |t, cx| t.search.read(cx).focus_handle(cx));
        cx.update(|window, _| assert!(focused.is_focused(window), "cmd-f focuses search"));
    }

    #[gpui_kit::test]
    fn dialog_creates_renames_and_removes_with_the_keyboard(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, Config::default(), None);
        cx.simulate_keystrokes("cmd-n");
        cx.simulate_input("Demo");
        cx.simulate_keystrokes("enter");
        let names = |cx: &mut VisualTestContext| {
            view.read_with(cx, |t, _| t.projects.iter().map(|p| p.name.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(names(cx), ["Demo"]);
        assert!(!view.read_with(cx, |t, _| t.modal_handle.is_open()));
        // Focus returns to the workspace so shortcuts keep working.
        cx.simulate_keystrokes("cmd-k");
        assert!(view.read_with(cx, |t, _| t.palette_handle.is_open()));
        cx.simulate_keystrokes("escape");
        // Palette search field is focused: type to filter, Enter opens the match.
        view.update(cx, |t, _| t.selected = None);
        cx.simulate_keystrokes("cmd-k");
        cx.simulate_input("dem");
        cx.simulate_keystrokes("enter");
        assert!(view.read_with(cx, |t, _| t.selected.is_some() && !t.palette_handle.is_open()));

        let id = view.read_with(cx, |t, _| t.projects[0].id);
        cx.update(|window, cx| view.update(cx, |t, cx| t.open_modal(Modal::Rename(id), window, cx)));
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("Renamed");
        cx.simulate_keystrokes("enter");
        assert_eq!(names(cx), ["Renamed"]);

        cx.update(|window, cx| view.update(cx, |t, cx| t.open_modal(Modal::Remove(id), window, cx)));
        cx.simulate_keystrokes("escape");
        assert_eq!(names(cx), ["Renamed"], "escape cancels removal");
    }

    #[gpui_kit::test]
    fn context_menu_opens_and_navigates_by_keyboard(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, seeded(), None);
        let menu = view.read_with(cx, |t, _| t.projects[1].menu.clone());
        cx.update(|window, cx| menu.update(cx, |m, cx| m.open_at(Some(point(px(300.), px(200.))), window, cx)));
        cx.run_until_parked();
        assert!(menu.read_with(cx, |m, _| m.is_open()));
        // Open (selected by default) → down → Rename…
        cx.simulate_keystrokes("down enter");
        assert!(!menu.read_with(cx, |m, _| m.is_open()), "activating closes the menu");
        assert!(matches!(view.read_with(cx, |t, _| t.modal.clone()), Modal::Rename(_)));
        assert!(view.read_with(cx, |t, _| t.modal_handle.is_open()));
        cx.simulate_keystrokes("escape");

        cx.update(|window, cx| menu.update(cx, |m, cx| m.open_at(Some(point(px(300.), px(200.))), window, cx)));
        cx.simulate_keystrokes("escape");
        assert!(!menu.read_with(cx, |m, _| m.is_open()), "escape dismisses the menu");
    }

    #[gpui_kit::test]
    fn sidebar_resizes_by_drag_within_limits(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, seeded(), None);
        let start = view.read_with(cx, |t, _| f32::from(t.sidebar_width));
        let y = px(300.);
        let handle = px(start + 4.);
        cx.simulate_mouse_down(point(handle, y), MouseButton::Left, Default::default());
        cx.simulate_mouse_move(point(handle + px(60.), y), MouseButton::Left, Default::default());
        cx.simulate_mouse_up(point(handle + px(60.), y), MouseButton::Left, Default::default());
        let after = view.read_with(cx, |t, _| f32::from(t.sidebar_width));
        assert!((after - (start + 60.)).abs() < 2., "dragged from {start} to {after}");

        cx.simulate_mouse_down(point(px(after + 4.), y), MouseButton::Left, Default::default());
        cx.simulate_mouse_move(point(px(2000.), y), MouseButton::Left, Default::default());
        cx.simulate_mouse_up(point(px(2000.), y), MouseButton::Left, Default::default());
        let clamped = view.read_with(cx, |t, _| f32::from(t.sidebar_width));
        assert!(clamped <= 420.01, "max width respected, got {clamped}");
    }

    #[gpui_kit::test]
    fn state_persists_and_restores(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("foyer-ws-{}", std::process::id()));
        let path = dir.join("config");
        let (view, cx) = open(cx, seeded(), Some(path.clone()));
        cx.simulate_keystrokes("cmd-b");
        cx.update(|window, cx| view.update(cx, |t, cx| {
            t.add_project("delta".into(), Some("/tmp/delta".into()), cx);
            t.set_appearance(Appearance::Light, cx);
            let _ = window;
        }));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        let saved = Config::load(&path);
        assert_eq!(saved.projects.len(), 4);
        assert_eq!(saved.projects[3], ("delta".to_string(), Some("/tmp/delta".into())));
        assert_eq!(saved.selected, Some(3));
        assert_eq!(saved.appearance, "light");
        assert!(!saved.sidebar_open);
        assert!(!path.with_extension("tmp").exists());
        std::fs::remove_dir_all(dir).ok();
    }

    static LAUNCHED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

    #[gpui_kit::test]
    fn launches_track_hook_events_and_return_to_terminal(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("foyer-agents-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let project = dir.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let config = Config {
            projects: vec![("proj".into(), Some(project.clone())), ("bare".into(), None)],
            selected: Some(0),
            track_claude: true,
            ..Config::default()
        };
        let (view, cx) = open(cx, config, Some(dir.join("config")));
        view.update(cx, |t, _| {
            t.agents.claude = Some("/fake/bin/claude".into());
            t.agents.codex = None;
            t.launcher = |cmd| {
                LAUNCHED.lock().unwrap().push(cmd.to_string());
                Ok("/dev/ttysTEST".into())
            };
            t.focuser = |tty| Ok(tty == "/dev/ttysTEST");
        });
        let id = view.read_with(cx, |t, _| t.projects[0].id);
        let bare = view.read_with(cx, |t, _| t.projects[1].id);

        // Availability rules: no folder or no executable means no launch.
        assert!(view.read_with(cx, |t, _| t.launch_ok(AgentKind::Shell, true) && !t.launch_ok(AgentKind::Codex, true)));
        assert!(!view.read_with(cx, |t, _| t.launch_ok(AgentKind::Shell, false)));
        view.update(cx, |t, cx| t.launch_agent(AgentKind::Claude, bare, cx));
        assert!(view.read_with(cx, |t, _| t.sessions.is_empty() && t.agent_notice.is_some()));

        view.update(cx, |t, cx| t.launch_agent(AgentKind::Claude, id, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let command = LAUNCHED.lock().unwrap().pop().expect("terminal launcher called");
        assert!(command.starts_with(&format!("cd '{}' && env AETHER_FOYER_LAUNCH=", project.display())), "{command}");
        assert!(command.contains("'/fake/bin/claude' --settings '"), "{command}");
        assert!(!command.contains("dangerously") && !command.contains("permission"), "{command}");
        let (launch_id, tty) = view.read_with(cx, |t, _| {
            assert_eq!(t.sessions.len(), 1);
            (t.sessions[0].session.launch.id.clone(), t.sessions[0].session.observed.tty.clone())
        });
        assert_eq!(tty.as_deref(), Some("/dev/ttysTEST"));
        assert!(std::fs::read_to_string(dir.join("claude-hooks.json")).unwrap().contains("--hook"));

        // A hook event written by `aether-foyer --hook` shows up through the poll, with no manual refresh.
        let log = dir.join("sessions").join(format!("{launch_id}.log"));
        let line = agent::event_line(
            r#"{"hook_event_name":"PermissionRequest","session_id":"abcdef123456","tool_name":"Bash","model":"claude-x"}"#,
            agent::now_ms(),
        )
        .unwrap();
        use std::io::Write as _;
        std::fs::OpenOptions::new().append(true).open(&log).unwrap().write_all(line.as_bytes()).unwrap();
        cx.executor().advance_clock(Duration::from_millis(1600));
        cx.run_until_parked();
        view.read_with(cx, |t, _| {
            let o = &t.sessions[0].session.observed;
            assert_eq!(o.activity, agent::Activity::NeedsInput);
            assert_eq!(o.model.as_deref(), Some("claude-x"));
            assert!(t.project_needs_input(id) && !t.project_needs_input(bare));
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // Return to the terminal: a live tab clears the notice, a closed tab reports it.
        view.update(cx, |t, cx| t.open_session_terminal(&launch_id, cx));
        cx.run_until_parked();
        assert!(view.read_with(cx, |t, _| t.agent_notice.is_none()));
        view.update(cx, |t, _| t.sessions[0].session.observed.tty = Some("/dev/ttysGONE".into()));
        view.update(cx, |t, cx| t.open_session_terminal(&launch_id, cx));
        cx.run_until_parked();
        assert!(view.read_with(cx, |t, _| t.agent_notice.as_ref().is_some_and(|n| n.contains("closed"))));

        // Untracked launches are listed honestly and never get hooks; failures leave no session.
        view.update(cx, |t, cx| {
            t.track_claude = false;
            t.launch_agent(AgentKind::Shell, id, cx)
        });
        cx.run_until_parked();
        assert_eq!(LAUNCHED.lock().unwrap().pop().unwrap(), format!("cd '{}'", project.display()));
        view.update(cx, |t, cx| {
            t.launcher = |_| Err("denied".into());
            t.launch_agent(AgentKind::Claude, id, cx)
        });
        cx.run_until_parked();
        view.read_with(cx, |t, _| {
            assert_eq!(t.sessions.len(), 2, "failed launch is removed");
            assert!(t.agent_notice.as_ref().is_some_and(|n| n.contains("denied")));
            let shell = t.sessions.iter().find(|s| s.session.launch.kind == AgentKind::Shell).unwrap();
            assert!(!shell.session.launch.tracked);
        });

        // Forget removes the log; the project menu offers launch actions.
        view.update(cx, |t, cx| t.forget_session(&launch_id, cx));
        assert!(!log.exists());
        std::fs::remove_dir_all(dir).ok();
    }
}
