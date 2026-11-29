//! The application shell: project sidebar, workspace pane, settings, palette and dialogs.

use std::{collections::HashMap, path::PathBuf, time::Duration};

use crate::agent::Stamp;

use crate::icons::{HugeIcon, hugeicon};
use gpui_kit::{
    App, AppContext as _, Focusable as _, ClipboardItem, Context, Entity, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, PathPromptOptions, Pixels, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, actions, div,
    prelude::FluentBuilder as _, px,
};

mod splits;
mod terminals;

use crate::agent::{self, AgentKind, Detected, Session};
use crate::panes::{Axis, Dir, Panes};
use crate::terminal_view::{Find, FindNext, FindPrev, SendBackTab, SendTab};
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
        Zoom,
        NewTerminal,
        CloseTerminal,
        NextTab,
        PrevTab,
        SwitchSession,
        ToggleInspector,
        MoveTabLeft,
        MoveTabRight,
        SplitRight,
        SplitDown,
        FocusPaneLeft,
        FocusPaneRight,
        FocusPaneUp,
        FocusPaneDown,
        MovePaneLeft,
        MovePaneRight,
        MovePaneUp,
        MovePaneDown,
        ResizePaneLeft,
        ResizePaneRight,
        ResizePaneUp,
        ResizePaneDown,
        NextPane,
        PrevPane,
        ToggleZoomPane,
        ClosePane,
        FindInTerminal
    ]
);

/// Installs the native application menu bar. GPUI only creates a main menu on
/// macOS when the app asks for one: without it the bar keeps showing the
/// previously active app and Cmd+Q does nothing.
fn install_menus(cx: &mut App) {
    use gpui_kit::{Menu, MenuItem, OsAction, SystemMenuType};
    use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
    cx.on_action(|_: &Quit, cx| {
        // Quit goes through the workspace so running sessions can be confirmed first.
        let mut asked = false;
        for handle in cx.windows() {
            handle
                .update(cx, |_, window, cx| {
                    if let Some(entity) = window.root::<Workspace>().flatten() {
                        entity.update(cx, |t, cx| t.request_quit(window, cx));
                        asked = true;
                    }
                })
                .ok();
        }
        if !asked {
            cx.quit();
        }
    });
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
        Menu::new("Session").items([
            MenuItem::action("New Shell", NewTerminal),
            MenuItem::action("Close Session", CloseTerminal),
            MenuItem::separator(),
            MenuItem::action("Switch Session…", SwitchSession),
            MenuItem::action("Next Session", NextTab),
            MenuItem::action("Previous Session", PrevTab),
            MenuItem::action("Move Session Left", MoveTabLeft),
            MenuItem::action("Move Session Right", MoveTabRight),
            MenuItem::separator(),
            MenuItem::action("Toggle Session Inspector", ToggleInspector),
        ]),
        Menu::new("Pane").items([
            MenuItem::action("Split Right", SplitRight),
            MenuItem::action("Split Down", SplitDown),
            MenuItem::separator(),
            MenuItem::action("Next Pane", NextPane),
            MenuItem::action("Previous Pane", PrevPane),
            MenuItem::action("Maximize Pane", ToggleZoomPane),
            MenuItem::action("Close Pane", ClosePane),
            MenuItem::separator(),
            MenuItem::action("Find in Terminal…", FindInTerminal),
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
// ⌘T/⌘W on macOS; elsewhere Ctrl-T and Ctrl-W belong to the shell, so use Ctrl-Shift.
#[cfg(target_os = "macos")]
macro_rules! tab_keys { () => { ("cmd-t", "cmd-w", "cmd-shift-]", "cmd-shift-[") }; }
#[cfg(not(target_os = "macos"))]
macro_rules! tab_keys { () => { ("ctrl-shift-t", "ctrl-shift-w", "ctrl-pagedown", "ctrl-pageup") }; }
// Reordering a tab: ⌘⌥←/→ on macOS, Ctrl-Shift-PageUp/PageDown elsewhere.
#[cfg(target_os = "macos")]
macro_rules! move_keys { () => { ("cmd-alt-left", "cmd-alt-right") }; }
#[cfg(not(target_os = "macos"))]
macro_rules! move_keys { () => { ("ctrl-shift-pageup", "ctrl-shift-pagedown") }; }
// Panes. Focus, move a session, and resize each take the four arrows with a growing chord.
#[cfg(target_os = "macos")]
macro_rules! pane_keys { () => { ("cmd-d", "cmd-shift-d", "cmd-]", "cmd-[", "cmd-shift-enter", "cmd-alt-w") }; }
#[cfg(not(target_os = "macos"))]
macro_rules! pane_keys { () => { ("ctrl-shift-d", "ctrl-alt-d", "ctrl-alt-]", "ctrl-alt-[", "ctrl-shift-enter", "ctrl-alt-w") }; }
#[cfg(target_os = "macos")]
macro_rules! focus_prefix { () => { "cmd-ctrl-" }; }
#[cfg(not(target_os = "macos"))]
macro_rules! focus_prefix { () => { "ctrl-alt-" }; }
#[cfg(target_os = "macos")]
macro_rules! move_prefix { () => { "cmd-ctrl-shift-" }; }
#[cfg(not(target_os = "macos"))]
macro_rules! move_prefix { () => { "ctrl-alt-shift-" }; }
#[cfg(target_os = "macos")]
macro_rules! resize_prefix { () => { "cmd-ctrl-alt-" }; }
#[cfg(not(target_os = "macos"))]
macro_rules! resize_prefix { () => { "ctrl-shift-" }; }
macro_rules! arrows {
    ($prefix:ident, [$left:ident, $right:ident, $up:ident, $down:ident]) => {
        [
            KeyBinding::new(concat!($prefix!(), "left"), $left, None),
            KeyBinding::new(concat!($prefix!(), "right"), $right, None),
            KeyBinding::new(concat!($prefix!(), "up"), $up, None),
            KeyBinding::new(concat!($prefix!(), "down"), $down, None),
        ]
    };
}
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
    /// Rename a session (by session id).
    RenameSession(usize),
    /// Confirm terminating a session whose process is still running.
    CloseSession(usize),
    /// Run a custom command line in a project.
    Command(usize),
    /// Confirm quitting while sessions are running.
    Quit,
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
    fn icon(self) -> HugeIcon {
        match self {
            Self::General => HugeIcon::SlidersHorizontal,
            Self::Agents => HugeIcon::Bot,
            Self::Appearance => HugeIcon::Palette,
            Self::Shortcuts => HugeIcon::Keyboard,
            Self::About => HugeIcon::Info,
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
    confirm_close: bool,
    inspector_open: bool,
    /// Custom session commands, most recent first.
    commands: Vec<String>,
    remember_commands: bool,
    agents: Detected,
    /// Login shell used for shell sessions and to start agents; replaced in tests.
    shell: PathBuf,
    terminals: Vec<terminals::TermSession>,
    next_session: usize,
    /// Split panes of the projects that have them; the rest show their active session alone.
    layouts: HashMap<usize, Panes>,
    /// Set while a new session is launched to open in a split instead of replacing a pane.
    pending_split: Option<Axis>,
    /// The tab shown per project.
    active: HashMap<usize, usize>,
    /// Hook-log data of tracked Claude Code sessions (optional; empty when tracking is off).
    observed: Vec<Session>,
    /// Last seen size/time of each tracked hook log, so quiet logs are never re-read.
    stamps: HashMap<String, Stamp>,
    /// Sessions that need the user right now (derived; see `sync_attention`).
    attention: Vec<terminals::Attention>,
    attention_menu: Entity<MenuState>,
    new_menu: Entity<MenuState>,
    new_menu_key: terminals::NewMenuKey,
    tabs_scroll: ScrollHandle,
    /// Set when the active tab should be scrolled into view on the next frame.
    scroll_tabs: bool,
    switcher: Entity<CommandState>,
    switcher_handle: DialogHandle,
    focus_switcher_field: bool,
    /// Set once quitting is confirmed, so the window-close hook lets it through.
    quit_now: bool,
    agent_notice: Option<SharedString>,
    poll_task: Option<Task<()>>,
    /// Set when the visible terminal should take keyboard focus on the next frame.
    focus_terminal: bool,
    last_selected: Option<usize>,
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
            KeyBinding::new(tab_keys!().0, NewTerminal, None),
            KeyBinding::new(tab_keys!().1, CloseTerminal, None),
            KeyBinding::new(tab_keys!().2, NextTab, None),
            KeyBinding::new(tab_keys!().3, PrevTab, None),
            KeyBinding::new(concat!(m!(), "p"), SwitchSession, None),
            KeyBinding::new(concat!(m!(), "shift-i"), ToggleInspector, None),
            KeyBinding::new(move_keys!().0, MoveTabLeft, None),
            KeyBinding::new(move_keys!().1, MoveTabRight, None),
            // Tab and Shift-Tab move focus elsewhere in the app; in a terminal they are input.
            KeyBinding::new(pane_keys!().0, SplitRight, None),
            KeyBinding::new(pane_keys!().1, SplitDown, None),
            KeyBinding::new(pane_keys!().2, NextPane, None),
            KeyBinding::new(pane_keys!().3, PrevPane, None),
            KeyBinding::new(pane_keys!().4, ToggleZoomPane, None),
            KeyBinding::new(pane_keys!().5, ClosePane, None),
            // ⌘F finds in the terminal that has the keyboard; the project search moves to ⌘⇧F.
            KeyBinding::new(concat!(m!(), "shift-f"), FocusSearch, None),
            KeyBinding::new(concat!(m!(), "f"), Find, Some("Terminal")),
            KeyBinding::new(concat!(m!(), "g"), FindNext, Some("Terminal")),
            KeyBinding::new(concat!(m!(), "shift-g"), FindPrev, Some("Terminal")),
            KeyBinding::new("tab", SendTab, Some("Terminal")),
            KeyBinding::new("shift-tab", SendBackTab, Some("Terminal")),
        ]);
        cx.bind_keys(arrows!(focus_prefix, [FocusPaneLeft, FocusPaneRight, FocusPaneUp, FocusPaneDown]));
        cx.bind_keys(arrows!(move_prefix, [MovePaneLeft, MovePaneRight, MovePaneUp, MovePaneDown]));
        cx.bind_keys(arrows!(resize_prefix, [ResizePaneLeft, ResizePaneRight, ResizePaneUp, ResizePaneDown]));
        install_menus(cx);
        let focus = cx.focus_handle();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search projects"));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Project name"));
        let palette = cx.new(|cx| CommandState::new([], window, cx));
        let switcher = cx.new(|cx| {
            let mut state = CommandState::new([], window, cx);
            state.set_placeholder("Switch to a session…", window, cx);
            state
        });
        let attention_menu = cx.new(|cx| MenuState::new([], cx).width(px(300.)));
        let new_menu = cx.new(|cx| MenuState::new([], cx).width(px(232.)));
        let mut subs = vec![
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.subscribe_in(&name_input, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit_modal(window, cx);
                }
            }),
            cx.subscribe_in(&switcher, window, |this, _, event, window, cx| match event {
                CommandEvent::Confirm(value) => {
                    this.switcher_handle.close(window, cx);
                    if let Some(id) = value.strip_prefix("session:").and_then(|s| s.parse().ok()) {
                        this.focus_session(id, cx);
                    }
                }
                CommandEvent::Cancel => this.switcher_handle.close(window, cx),
                CommandEvent::Query(_) => {}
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
        subs.push(cx.on_app_quit(|this, cx| {
            this.save_now();
            this.drop_sessions_of(None, cx);
            async {}
        }));
        // Closing the window quits the app, so it asks the same question.
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |t, cx| {
                if t.quit_now || t.live_total(cx) == 0 {
                    return true;
                }
                t.open_modal(Modal::Quit, window, cx);
                false
            })
            .unwrap_or(true)
        });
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
            confirm_close: config.confirm_close,
            inspector_open: config.inspector_open,
            commands: config.commands.clone(),
            remember_commands: config.remember_commands,
            agents: Detected::detect(),
            shell: crate::terminal::default_shell(),
            terminals: Vec::new(),
            next_session: 1,
            layouts: HashMap::new(),
            pending_split: None,
            active: HashMap::new(),
            observed: Vec::new(),
            stamps: HashMap::new(),
            attention: Vec::new(),
            attention_menu,
            new_menu,
            new_menu_key: Default::default(),
            tabs_scroll: ScrollHandle::new(),
            scroll_tabs: false,
            switcher,
            switcher_handle: DialogHandle::new(false),
            focus_switcher_field: false,
            quit_now: false,
            agent_notice: None,
            poll_task: None,
            focus_terminal: false,
            last_selected: None,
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
            // Logs of sessions from earlier runs: their processes are gone with the app.
            agent::prune(&base, Duration::from_secs(24 * 3600));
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
                    "terminal" => {
                        let id = t.projects[1].id;
                        t.launch_agent(AgentKind::Shell, id, window, cx);
                        t.launch_agent(AgentKind::Shell, id, window, cx);
                    }
                    "split" | "splitmenu" | "splitfind" | "splitzoom" => {
                        let id = t.projects[1].id;
                        t.launch_command("seq 1 60 | sed 's/^/build log line /'; echo; echo 'pane one: server'; exec cat", id, window, cx);
                        t.pending_split = Some(Axis::Row);
                        t.launch_command("echo 'pane two: tests'; for i in 1 2 3; do echo ok test_$i; done; exec cat", id, window, cx);
                        t.pending_split = Some(Axis::Column);
                        t.launch_command("echo 'pane three: agent shell'; exec cat", id, window, cx);
                        t.launch_command("echo 'a parked session'; exec cat", id, window, cx);
                        t.focus_dir(Dir::Left, cx);
                        match mode.as_str() {
                            "splitmenu" => {
                                let (project, session) = (id, t.active_session(id).map(|s| s.id).unwrap_or(0));
                                t.load_pane_menu_for_demo(project, session, cx);
                                let menu = t.terminals.iter().find(|s| s.id == session).unwrap().pane_menu.clone();
                                window.defer(cx, move |window, cx| {
                                    menu.update(cx, |m, cx| m.open_at(Some(gpui_kit::point(px(560.), px(300.))), window, cx))
                                });
                            }
                            "splitfind" => t.find_in_terminal(window, cx),
                            "splitzoom" => t.toggle_zoom(cx),
                            _ => {}
                        }
                    }
                    "inspector" => {
                        let id = t.projects[1].id;
                        t.inspector_open = true;
                        t.launch_agent(AgentKind::Shell, id, window, cx);
                    }
                    "tabs" | "newmenu" | "switcher" | "attention" => {
                        let (a, b, c3) = (t.projects[1].id, t.projects[2].id, t.projects[3].id);
                        t.launch_agent(AgentKind::Shell, a, window, cx);
                        t.launch_command("htop-like-long-named-process --watch", a, window, cx);
                        t.launch_agent(AgentKind::Shell, b, window, cx);
                        t.launch_command("exit 3", c3, window, cx);
                        if mode == "tabs" {
                            for i in 0..8 {
                                t.launch_command(&format!("echo tab number {i}"), a, window, cx);
                            }
                        }
                        t.selected = Some(a);
                        t.active.remove(&a);
                        match mode.as_str() {
                            "newmenu" => {
                                let menu = t.new_menu.clone();
                                window.defer(cx, move |window, cx| menu.update(cx, |m, cx| m.open(window, cx)));
                            }
                            "switcher" => t.open_switcher(window, cx),
                            "attention" => {
                                cx.spawn_in(window, async move |this, cx| {
                                    cx.background_executor().timer(Duration::from_millis(900)).await;
                                    this.update_in(cx, |t, window, cx| {
                                        let menu = t.attention_menu.clone();
                                        menu.update(cx, |m, cx| m.open(window, cx));
                                    })
                                    .ok();
                                })
                                .detach();
                            }
                            _ => {}
                        }
                    }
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
            confirm_close: self.confirm_close,
            inspector_open: self.inspector_open,
            commands: self.commands.clone(),
            remember_commands: self.remember_commands,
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
                .icon(HugeIcon::FolderOpen)
                .on_click(act(|t, id, _, cx| {
                    t.selected = Some(id);
                    t.settings = None;
                    cx.notify();
                })),
            MenuItem::new("rename", "Rename…")
                .icon(HugeIcon::Pencil)
                .shortcut("f2")
                .on_click(act(|t, id, w, cx| t.open_modal(Modal::Rename(id), w, cx))),
            MenuItem::separator(),
            MenuItem::new("launch-claude", "Launch Claude Code")
                .icon(HugeIcon::ClaudeCode)
                .disabled(launch(AgentKind::Claude))
                .on_click(act(|t, id, w, cx| t.launch_agent(AgentKind::Claude, id, w, cx))),
            MenuItem::new("launch-codex", "Launch Codex")
                .icon(HugeIcon::Codex)
                .disabled(launch(AgentKind::Codex))
                .on_click(act(|t, id, w, cx| t.launch_agent(AgentKind::Codex, id, w, cx))),
            MenuItem::new("launch-shell", "New shell session")
                .icon(HugeIcon::SquareTerminal)
                .disabled(launch(AgentKind::Shell))
                .on_click(act(|t, id, w, cx| t.launch_agent(AgentKind::Shell, id, w, cx))),
            MenuItem::separator(),
            MenuItem::new("reveal", "Reveal in Finder")
                .icon(HugeIcon::ExternalLink)
                .disabled(!has_path)
                .on_click(act(|t, id, _, cx| {
                    if let Some(path) = t.project(id).and_then(|p| p.path.clone()) {
                        cx.reveal_path(&path);
                    }
                })),
            MenuItem::new("copy", "Copy path")
                .icon(HugeIcon::Copy)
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
                .icon(HugeIcon::Trash2)
                .on_click(act(|t, id, w, cx| t.request_remove_project(id, w, cx))),
        ]
    }

    fn project(&self, id: usize) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    fn remove_project(&mut self, id: usize, cx: &mut Context<Self>) {
        self.drop_sessions_of(Some(id), cx);
        self.projects.retain(|p| p.id != id);
        if self.selected == Some(id) {
            self.selected = None;
        }
        cx.notify();
    }

    fn open_modal(&mut self, modal: Modal, window: &mut Window, cx: &mut Context<Self>) {
        let initial = match &modal {
            Modal::Rename(id) => self.project(*id).map(|p| p.name.clone()).unwrap_or_default(),
            Modal::RenameSession(id) => self
                .terminals
                .iter()
                .find(|t| t.id == *id)
                .map(|t| self.session_label(t, cx))
                .unwrap_or_default(),
            _ => SharedString::default(),
        };
        let placeholder = match &modal {
            Modal::RenameSession(_) => "Session name",
            Modal::Command(_) => "Command, e.g. npm run dev",
            _ => "Project name",
        };
        self.name_input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
        self.pending_folder = None;
        self.name_input
            .update(cx, |input, cx| input.set_value(initial, window, cx));
        self.modal = modal.clone();
        self.modal_handle.open(window, cx);
        self.focus_modal_field = !matches!(modal, Modal::Remove(_) | Modal::CloseSession(_) | Modal::Quit);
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
            Modal::RenameSession(id) => self.rename_session(id, &typed, cx),
            Modal::CloseSession(id) => self.close_session(id, window, cx),
            Modal::Quit => {
                self.quit_now = true;
                cx.quit();
                return;
            }
            Modal::Command(project) => {
                if typed.is_empty() {
                    return;
                }
                self.launch_command(&typed, project, window, cx);
            }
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
                .icon(HugeIcon::FolderPlus)
                .shortcut("secondary-n"),
            CommandItem::new("open-folder", "Open folder…")
                .group("Actions")
                .icon(HugeIcon::FolderOpen)
                .shortcut("secondary-o"),
            CommandItem::new("sidebar", "Toggle sidebar")
                .group("Actions")
                .icon(HugeIcon::PanelLeft)
                .shortcut("secondary-b"),
            CommandItem::new("settings", "Open settings")
                .group("Actions")
                .icon(HugeIcon::Settings)
                .shortcut("secondary-,"),
            CommandItem::new("appearance:dark", "Theme: Dark")
                .group("Appearance")
                .icon(HugeIcon::Moon),
            CommandItem::new("appearance:light", "Theme: Light")
                .group("Appearance")
                .icon(HugeIcon::Sun),
            CommandItem::new("appearance:system", "Theme: System")
                .group("Appearance")
                .icon(HugeIcon::Monitor),
        ];
        items.push(
            CommandItem::new("switch-session", "Switch session…")
                .group("Sessions")
                .icon(HugeIcon::Search)
                .shortcut("secondary-p")
                .keywords(["terminal", "tab", "jump"]),
        );
        items.push(
            CommandItem::new("inspector", "Toggle session inspector")
                .group("Sessions")
                .icon(HugeIcon::PanelRight)
                .shortcut("secondary-shift-i"),
        );
        if self.selected.is_some_and(|p| self.project_sessions(p).next().is_some()) && self.settings.is_none() {
            let split = self.selected.is_some_and(|p| self.layouts.contains_key(&p));
            let mut panes = vec![
                CommandItem::new("split-right", "Split pane right").icon(HugeIcon::PanelRight).shortcut("secondary-d"),
                CommandItem::new("split-down", "Split pane down").icon(HugeIcon::Minus).shortcut("secondary-shift-d"),
                CommandItem::new("find", "Find in terminal").icon(HugeIcon::Search).shortcut("secondary-f"),
            ];
            if split {
                panes.push(CommandItem::new("zoom-pane", "Maximize or restore pane").icon(HugeIcon::Square).shortcut("secondary-shift-enter"));
                panes.push(CommandItem::new("next-pane", "Next pane").icon(HugeIcon::ChevronRight).shortcut("secondary-]"));
                panes.push(CommandItem::new("close-pane", "Close pane (session keeps running)").icon(HugeIcon::X));
            }
            items.extend(panes.into_iter().map(|i| i.group("Panes").keywords(["split", "pane", "window", "scrollback"])));
        }
        let projects = self.projects.iter().map(|p| {
            CommandItem::new(format!("project:{}", p.id), p.name.clone())
                .group("Projects")
                .icon(HugeIcon::Folder)
                .keywords(["project", "open"])
        });
        items.splice(0..0, projects);
        if let Some(path) = self.selected.and_then(|id| self.project(id)).map(|p| p.path.is_some()) {
            for (kind, icon) in [
                (AgentKind::Claude, HugeIcon::ClaudeCode),
                (AgentKind::Codex, HugeIcon::Codex),
                (AgentKind::Shell, HugeIcon::SquareTerminal),
            ] {
                if self.launch_ok(kind, path) {
                    let label = match kind {
                        AgentKind::Shell => "New shell session".to_string(),
                        k => format!("New {} session", k.label()),
                    };
                    items.push(
                        CommandItem::new(format!("launch:{}", kind.key()), label)
                            .group("Sessions")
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

    fn modal_texts(&self, cx: &App) -> (&'static str, SharedString, &'static str, bool) {
        match &self.modal {
            Modal::Create => ("New project", "Name your project, or pick a folder to open.".into(), "Create", false),
            Modal::Rename(_) => ("Rename project", "Choose a new name for this project.".into(), "Rename", false),
            Modal::Remove(id) => {
                let name = self.project(*id).map(|p| p.name.clone()).unwrap_or_default();
                let live = self.live_sessions(*id, cx);
                let mut text = format!("“{name}” will be removed from the sidebar. Files on disk are not touched.");
                if live > 0 {
                    let what = if live == 1 { "session is" } else { "sessions are" };
                    text.push_str(&format!(" {live} running {what} still running and will be terminated."));
                }
                ("Remove project", text.into(), "Remove", true)
            }
            Modal::RenameSession(_) => {
                ("Rename session", "Leave it empty to use the automatic name.".into(), "Rename", false)
            }
            Modal::CloseSession(id) => {
                let name = self.terminals.iter().find(|t| t.id == *id).map(|t| self.session_label(t, cx)).unwrap_or_default();
                (
                    "Terminate session",
                    format!("“{name}” is still running. Closing it ends its process, and anything unsaved in it is lost.").into(),
                    "Terminate",
                    true,
                )
            }
            Modal::Quit => {
                let live = self.live_total(cx);
                let what = if live == 1 { "session is" } else { "sessions are" };
                (
                    "Quit AETHER Foyer",
                    format!("{live} {what} still running. Quitting ends their processes, and anything unsaved in them is lost.").into(),
                    "Quit",
                    true,
                )
            }
            Modal::Command(_) => (
                "Run a command",
                "Runs through your login shell in the project's folder, and is remembered in the New session menu.".into(),
                "Run",
                false,
            ),
        }
    }

    fn open_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.switcher_handle.is_open() {
            self.switcher_handle.close(window, cx);
            return;
        }
        let items = self.switcher_items(cx);
        self.switcher.update(cx, |s, cx| {
            s.set_items(items, cx);
            s.set_query("", window, cx);
        });
        self.switcher_handle.open(window, cx);
        self.focus_switcher_field = true;
        cx.notify();
    }

    fn toggle_inspector(&mut self, cx: &mut Context<Self>) {
        self.inspector_open = !self.inspector_open;
        cx.notify();
    }

    fn overlay_open(&self) -> bool {
        self.palette_handle.is_open() || self.modal_handle.is_open() || self.switcher_handle.is_open()
    }

    fn run_command(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        match value {
            "new" => self.open_modal(Modal::Create, window, cx),
            "open-folder" => self.choose_folder(true, cx),
            "sidebar" => self.toggle_sidebar(cx),
            "switch-session" => {
                self.palette_handle.close(window, cx);
                self.open_switcher(window, cx);
            }
            "inspector" => self.toggle_inspector(cx),
            "split-right" => self.split_new(Axis::Row, window, cx),
            "split-down" => self.split_new(Axis::Column, window, cx),
            "zoom-pane" => self.toggle_zoom(cx),
            "next-pane" => self.cycle_pane(1, cx),
            "close-pane" => self.close_pane(cx),
            "find" => {
                self.palette_handle.close(window, cx);
                self.find_in_terminal(window, cx);
            }
            "settings" => self.settings = Some(Section::General),
            "appearance:dark" => self.set_appearance(Appearance::Dark, cx),
            "appearance:light" => self.set_appearance(Appearance::Light, cx),
            "appearance:system" => self.set_appearance(Appearance::System, cx),
            v => {
                if let Some(kind) = v.strip_prefix("launch:").and_then(AgentKind::from_key) {
                    if let Some(id) = self.selected {
                        self.launch_agent(kind, id, window, cx);
                    }
                } else if let Some(id) = v.strip_prefix("project:").and_then(|s| s.parse().ok()) {
                    self.selected = Some(id);
                    self.settings = None;
                    self.focus_terminal = true;
                }
            }
        }
        cx.notify();
    }

    /// Dialogs hand focus back to nothing when they close; keep the shortcuts alive.
    fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.overlay_open() {
            // A visible terminal gets the keyboard back; its shortcuts still reach the root.
            match self.visible_terminal() {
                Some(view) => view.read(cx).focus_handle(cx).focus(window, cx),
                None => window.focus(&self.focus, cx),
            }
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
        icon: HugeIcon,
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
            .child(hugeicon(icon).size(px(16.)).text_color(color))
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
            HugeIcon::PanelLeft,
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
                .icon(hugeicon(HugeIcon::ArrowLeft).size(px(16.)).text_color(muted))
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
            return div()
                .size_full()
                .child(sidebar.size_full())
                .into_any_element();
        }

        let query = self.search.read(cx).value().to_lowercase();
        let new_button = self.icon_button(
            "new-project",
            HugeIcon::Plus,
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
                .icon(hugeicon(HugeIcon::Folder).size(px(16.)).text_color(muted))
                .selected(self.selected == Some(id))
                .when_some(self.project_badge(id, cx), |row, badge| row.trailing(badge))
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
                .icon(hugeicon(HugeIcon::Settings).size(px(16.)).text_color(muted))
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
                HugeIcon::PanelLeft,
                "Show sidebar (⌘B)",
                |t, _, cx| t.toggle_sidebar(cx),
                window,
                cx,
            );
            header = header.child(toggle);
        }

        // Shown only while something needs the user; it works from Settings too.
        let bell = (!self.attention.is_empty()).then(|| {
            let style_theme = theme.clone();
            Menu::new(&self.attention_menu, "Needs attention")
                .trigger(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(hugeicon(HugeIcon::BellRing).size(px(14.)).text_color(c.warning))
                        .child(div().text_size(theme.text(12.)).child(self.attention.len().to_string())),
                )
                .trigger_style_with(move |b| style_button(b, false, ButtonVariant::Ghost, ButtonSize::Sm, &style_theme))
        });

        let body;
        if let Some(section) = self.settings {
            header = header
                .child(
                    div()
                        .text_size(theme.text(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(section.label()),
                )
                .child(div().flex_1())
                .children(bell);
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
            header = header.child(div().flex_1()).children(bell).child(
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
                Some(id) => self.render_project(id, window, cx),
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
            Some(name) => (name.to_string(), "This workspace is empty.".to_string(), HugeIcon::Folder),
            None => (
                "No project open".to_string(),
                "Create a project or open a folder to get started.".to_string(),
                HugeIcon::FolderPlus,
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
                            .child(hugeicon(icon).size(px(20.)).text_color(c.muted_foreground)),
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
                                .text_color(c.muted_foreground)
                                .child(desc),
                        ),
                )
                .child(div().flex_none().child(control))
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
                    "Confirm before closing sessions".into(),
                    "Ask before ending a session whose process is still running. Removing a project with running sessions always asks.".into(),
                    Switch::new("confirm-close")
                        .aria_label("Confirm before closing running sessions")
                        .checked(self.confirm_close)
                        .on_change(cx.listener(|this, v: &bool, _, cx| {
                            this.confirm_close = *v;
                            cx.notify();
                        }))
                        .into_any_element(),
                ))
                .child(row(
                    "Remember custom commands".into(),
                    "Keep recent commands in the New session menu. Turning this off also clears them.".into(),
                    div()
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
                                .on_change(cx.listener(|this, v: &bool, _, cx| {
                                    this.remember_commands = *v;
                                    if !*v {
                                        this.commands.clear();
                                    }
                                    cx.notify();
                                })),
                        )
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
                    ("New shell session", if cfg!(target_os = "macos") { "⌘T" } else { "Ctrl+Shift+T" }),
                    ("Close session", if cfg!(target_os = "macos") { "⌘W" } else { "Ctrl+Shift+W" }),
                    ("Switch session (all projects)", if cfg!(target_os = "macos") { "⌘P" } else { "Ctrl+P" }),
                    ("Session inspector", if cfg!(target_os = "macos") { "⌘⇧I" } else { "Ctrl+Shift+I" }),
                    ("Move session left / right", if cfg!(target_os = "macos") { "⌘⌥← / ⌘⌥→" } else { "Ctrl+Shift+PgUp / PgDn" }),
                    ("Next / previous session", if cfg!(target_os = "macos") { "⌘⇧] / ⌘⇧[" } else { "Ctrl+PgDn / PgUp" }),
                    ("Copy / paste in a terminal", if cfg!(target_os = "macos") { "⌘C / ⌘V" } else { "Ctrl+Shift+C / V" }),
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
        self.sync_attention(cx);
        self.sync_new_menu(cx);
        if self.selected != self.last_selected {
            self.last_selected = self.selected;
            self.focus_terminal = true;
        }
        // The terminal takes the keyboard once it has been rendered (not while a dialog is up).
        if self.focus_terminal && !self.overlay_open() {
            self.focus_terminal = false;
            if let Some(view) = self.visible_terminal() {
                window.defer(cx, move |window, cx| view.read(cx).focus_handle(cx).focus(window, cx));
            }
        }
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

        let switcher = self.switcher.clone();
        let switcher_dialog = dialog_with(
            "switcher",
            &self.switcher_handle,
            move |_, cx| command_dialog_popup("switcher-popup", &switcher, cx),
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
        let (title, desc, action, destructive) = self.modal_texts(cx);
        let field_label = match &modal {
            Modal::RenameSession(_) => "Session name",
            Modal::Command(_) => "Command",
            _ => "Project name",
        };
        let modal_dialog = dialog_with(
            "modal",
            &self.modal_handle,
            move |_, cx| {
                let desc = desc.clone();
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
                    .when(!matches!(modal, Modal::Remove(_) | Modal::CloseSession(_) | Modal::Quit), |el| {
                        el.child(Input::new(&name_input).aria_label(field_label))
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
        if self.focus_switcher_field && self.switcher_handle.is_open() {
            self.focus_switcher_field = false;
            let switcher = self.switcher.clone();
            window.defer(cx, move |window, cx| switcher.update(cx, |p, cx| p.focus(window, cx)));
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
            .on_action(cx.listener(|this, _: &NewTerminal, w, cx| {
                if let Some(id) = this.selected.filter(|_| this.settings.is_none()) {
                    this.launch_agent(AgentKind::Shell, id, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CloseTerminal, w, cx| this.close_active_session(w, cx)))
            .on_action(cx.listener(|this, _: &SwitchSession, w, cx| this.open_switcher(w, cx)))
            .on_action(cx.listener(|this, _: &ToggleInspector, _, cx| this.toggle_inspector(cx)))
            .on_action(cx.listener(|this, _: &MoveTabLeft, _, cx| this.move_active_session(-1, cx)))
            .on_action(cx.listener(|this, _: &MoveTabRight, _, cx| this.move_active_session(1, cx)))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| this.cycle_session(1, cx)))
            .on_action(cx.listener(|this, _: &PrevTab, _, cx| this.cycle_session(-1, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|this, _: &SplitRight, w, cx| this.split_new(Axis::Row, w, cx)))
            .on_action(cx.listener(|this, _: &SplitDown, w, cx| this.split_new(Axis::Column, w, cx)))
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
            .on_action(cx.listener(|this, _: &FindInTerminal, w, cx| this.find_in_terminal(w, cx)))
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
            .child(switcher_dialog)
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
        // PTY threads wake the executor from outside it.
        cx.executor().allow_parking();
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

    /// Polls `f` while letting the executor run; PTY output arrives from real threads.
    fn wait_for(cx: &mut VisualTestContext, what: &str, mut f: impl FnMut(&mut VisualTestContext) -> bool) {
        let start = std::time::Instant::now();
        while !f(cx) {
            assert!(start.elapsed() < Duration::from_secs(15), "timed out waiting for {what}");
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    fn core_of(view: &Entity<Workspace>, cx: &mut VisualTestContext, session: usize) -> std::sync::Arc<crate::terminal::Core> {
        view.read_with(cx, |t, cx| t.terminals[session].view.read(cx).core().clone())
    }

    fn launch(view: &Entity<Workspace>, cx: &mut VisualTestContext, kind: AgentKind, project: usize) {
        view.update_in(cx, |t, window, cx| t.launch_agent(kind, project, window, cx));
        draw(cx);
        draw(cx);
    }

    fn script(dir: &std::path::Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("foyer-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn with_shell(view: &Entity<Workspace>, cx: &mut VisualTestContext) {
        view.update(cx, |t, _| t.shell = "/bin/sh".into());
    }

    #[gpui_kit::test]
    fn sessions_are_independent_real_terminals_scoped_to_projects(cx: &mut TestAppContext) {
        let dir = tmp("sessions");
        let project = dir.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let config = Config {
            projects: vec![("proj".into(), Some(project.clone())), ("other".into(), Some(dir.clone()))],
            selected: Some(0),
            ..Config::default()
        };
        let (view, cx) = open(cx, config, None);
        with_shell(&view, cx);
        let (p, other) = view.read_with(cx, |t, _| (t.projects[0].id, t.projects[1].id));

        launch(&view, cx, AgentKind::Shell, p);
        launch(&view, cx, AgentKind::Shell, p);
        launch(&view, cx, AgentKind::Shell, other);
        view.read_with(cx, |t, _| {
            assert_eq!(t.terminals.len(), 3);
            assert_eq!(t.project_sessions(p).count(), 2);
            assert_eq!(t.project_sessions(other).count(), 1);
        });

        // Each session is its own process in the project's folder.
        let (a, b, c) = (core_of(&view, cx, 0), core_of(&view, cx, 1), core_of(&view, cx, 2));
        assert_ne!(a.pid, b.pid);
        a.write(b"echo only-in-$((1+1))-a; pwd\r");
        b.write(b"echo only-in-$((2+2))-b\r");
        c.write(b"pwd\r");
        wait_for(cx, "session output", |_| {
            a.text().contains("only-in-2-a") && b.text().contains("only-in-4-b") && c.text().lines().any(|l| l.trim() == dir.canonicalize().unwrap().display().to_string())
        });
        assert!(!a.text().contains("only-in-4-b") && !b.text().contains("only-in-2-a"));
        assert!(a.text().lines().any(|l| l.trim().ends_with("/proj")), "starts in the project folder:\n{}", a.text());

        // Tabs: the newest session is active; cycling and closing stay inside the project.
        view.update(cx, |t, _| t.selected = Some(p));
        let ids: Vec<usize> = view.read_with(cx, |t, _| t.project_sessions(p).map(|s| s.id).collect());
        view.read_with(cx, |t, _| assert_eq!(t.active_session(p).map(|s| s.id), Some(ids[1])));
        view.update(cx, |t, cx| t.cycle_session(1, cx));
        view.read_with(cx, |t, _| assert_eq!(t.active_session(p).map(|s| s.id), Some(ids[0])));
        view.update(cx, |t, cx| t.cycle_session(-1, cx));
        view.read_with(cx, |t, _| assert_eq!(t.active_session(p).map(|s| s.id), Some(ids[1])));
        view.update_in(cx, |t, w, cx| t.close_session(ids[1], w, cx));
        view.read_with(cx, |t, _| {
            assert_eq!(t.project_sessions(p).count(), 1);
            assert_eq!(t.active_session(p).map(|s| s.id), Some(ids[0]));
            assert_eq!(t.project_sessions(other).count(), 1);
        });
        wait_for(cx, "closed process to exit", |_| b.exit().is_some());
        assert!(a.exit().is_none() && c.exit().is_none(), "other sessions keep running");

        // Removing a project hangs up its sessions.
        view.update(cx, |t, cx| t.remove_project(p, cx));
        wait_for(cx, "removed project's process to exit", |_| a.exit().is_some());
        assert!(c.exit().is_none());
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn keyboard_reaches_the_focused_terminal_including_control_keys(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, Config { projects: vec![("p".into(), None)], selected: Some(0), ..Config::default() }, None);
        with_shell(&view, cx);
        let p = view.read_with(cx, |t, _| t.projects[0].id);
        launch(&view, cx, AgentKind::Shell, p);
        let core = core_of(&view, cx, 0);
        let focused = view.read_with(cx, |t, cx| t.terminals[0].view.read(cx).focus_handle(cx));
        cx.update(|window, _| assert!(focused.is_focused(window), "a new session takes the keyboard"));

        cx.simulate_keystrokes("e c h o space f o y e r - k e y enter");
        wait_for(cx, "typed command", |_| core.text().matches("foyer-key").count() >= 2);
        // Ctrl-C interrupts a running process instead of being swallowed by the app.
        cx.simulate_keystrokes("s l e e p space 30 enter");
        cx.simulate_keystrokes("ctrl-c");
        cx.simulate_keystrokes("e c h o space b a c k - 4 2 enter");
        wait_for(cx, "shell back after interrupt", |_| core.text().matches("back-42").count() >= 2);
        // App shortcuts still work while the terminal has focus, and never reach the process.
        cx.simulate_keystrokes("cmd-k");
        assert!(view.read_with(cx, |t, _| t.palette_handle.is_open()));
        assert!(!core.text().contains('\u{b}'));
        cx.simulate_keystrokes("escape");
        // ⌘W on a running session asks first; confirming ends the process.
        view.update_in(cx, |t, w, cx| t.close_active_session(w, cx));
        assert!(view.read_with(cx, |t, _| t.modal_handle.is_open() && matches!(t.modal, Modal::CloseSession(_))));
        view.update_in(cx, |t, w, cx| t.submit_modal(w, cx));
        wait_for(cx, "exit", |_| core.exit().is_some());
    }

    #[gpui_kit::test]
    fn agents_run_unmodified_and_tracking_is_optional(cx: &mut TestAppContext) {
        let dir = tmp("agents");
        let project = dir.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let fake = script(&dir, "claude", "echo \"FAKE-CLAUDE [$@] launch=[$AETHER_FOYER_LAUNCH]\"; exec cat");
        let config = Config {
            projects: vec![("proj".into(), Some(project.clone())), ("bare".into(), None)],
            selected: Some(0),
            track_claude: true,
            ..Config::default()
        };
        let (view, cx) = open(cx, config, Some(dir.join("config").join("config")));
        with_shell(&view, cx);
        view.update(cx, |t, _| {
            t.agents.claude = Some(fake.clone());
            t.agents.codex = None;
        });
        let (id, bare) = view.read_with(cx, |t, _| (t.projects[0].id, t.projects[1].id));

        // Availability: agents need a folder and an executable; a shell needs neither.
        view.read_with(cx, |t, _| {
            assert!(t.launch_ok(AgentKind::Shell, false) && t.launch_ok(AgentKind::Claude, true));
            assert!(!t.launch_ok(AgentKind::Codex, true) && !t.launch_ok(AgentKind::Claude, false));
        });
        launch(&view, cx, AgentKind::Claude, bare);
        view.read_with(cx, |t, _| assert!(t.terminals.is_empty() && t.agent_notice.is_some()));

        // Tracked: the binary is exec'd as-is with only --settings and the launch env added.
        launch(&view, cx, AgentKind::Claude, id);
        let core = core_of(&view, cx, 0);
        wait_for(cx, "agent banner", |_| core.text().contains("FAKE-CLAUDE"));
        let text = core.text();
        assert!(text.contains(&format!("--settings {}", dir.join("config").join("claude-hooks.json").display())), "{text}");
        let launch_id = view.read_with(cx, |t, _| t.terminals[0].launch_id.clone().expect("tracked"));
        assert!(text.contains(&format!("launch=[{launch_id}]")), "{text}");
        assert!(!text.contains("dangerously") && !text.contains("bypass"), "no permission flags are added");
        // Interactive: the agent owns the PTY and reads what is typed.
        core.write(b"hello-agent\r");
        wait_for(cx, "agent echo", |_| core.text().matches("hello-agent").count() >= 2);

        // No hook data yet: nothing is claimed about the session.
        view.read_with(cx, |t, _| {
            let s = t.observed_for(&launch_id).expect("launch record");
            assert!(s.observed.last_ms.is_none() && s.observed.activity == agent::Activity::Unknown);
            assert!(!t.project_needs_input(id));
        });

        // A hook event appears through the poll, with no manual refresh.
        let log = dir.join("config").join("sessions").join(format!("{launch_id}.log"));
        let line = agent::event_line(
            r#"{"hook_event_name":"PermissionRequest","session_id":"abcdef123456","tool_name":"Bash","model":"claude-x"}"#,
            agent::now_ms(),
        )
        .unwrap();
        use std::io::Write as _;
        std::fs::OpenOptions::new().append(true).open(&log).unwrap().write_all(line.as_bytes()).unwrap();
        view.update(cx, |t, cx| t.refresh_sessions(cx));
        view.read_with(cx, |t, _| {
            let o = &t.observed_for(&launch_id).unwrap().observed;
            assert_eq!((o.activity, o.model.as_deref()), (agent::Activity::NeedsInput, Some("claude-x")));
            assert!(t.project_needs_input(id) && !t.project_needs_input(bare));
        });
        draw(cx);

        // Untracked: same terminal, no log, no status.
        view.update(cx, |t, _| t.track_claude = false);
        launch(&view, cx, AgentKind::Claude, id);
        let untracked = core_of(&view, cx, 1);
        wait_for(cx, "untracked banner", |_| untracked.text().contains("launch=[]"));
        assert!(untracked.text().contains("FAKE-CLAUDE []"), "{}", untracked.text());
        view.read_with(cx, |t, _| assert!(t.terminals[1].launch_id.is_none()));

        // Closing removes the hook log and hangs up the process.
        view.update_in(cx, |t, w, cx| t.close_session(t.terminals[0].id, w, cx));
        assert!(!log.exists());
        wait_for(cx, "agent to exit", |_| core.exit().is_some());
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn failures_are_visible_and_restart_runs_the_same_command(cx: &mut TestAppContext) {
        let dir = tmp("failures");
        let config = Config { projects: vec![("p".into(), Some(dir.clone()))], selected: Some(0), ..Config::default() };
        let (view, cx) = open(cx, config, None);
        let p = view.read_with(cx, |t, _| t.projects[0].id);

        // A shell that cannot start is reported, not shown as a dead tab.
        view.update(cx, |t, _| t.shell = "/definitely/not/a/shell".into());
        launch(&view, cx, AgentKind::Shell, p);
        view.read_with(cx, |t, _| {
            assert!(t.terminals.is_empty());
            assert!(t.agent_notice.as_ref().is_some_and(|n| n.contains("could not start")), "{:?}", t.agent_notice);
        });

        // A process that exits keeps its output and can be restarted.
        with_shell(&view, cx);
        let fail = script(&dir, "codex", "echo ran-and-failed; exit 9");
        view.update(cx, |t, _| t.agents.codex = Some(fail));
        launch(&view, cx, AgentKind::Codex, p);
        let first = core_of(&view, cx, 0);
        wait_for(cx, "exit", |_| first.exit().is_some());
        assert_eq!(first.exit().map(|e| e.code), Some(9));
        assert!(first.text().contains("ran-and-failed"));
        let id = view.read_with(cx, |t, _| t.terminals[0].id);
        view.update_in(cx, |t, w, cx| t.restart_session(id, w, cx));
        let second = core_of(&view, cx, 0);
        assert!(!std::sync::Arc::ptr_eq(&first, &second));
        wait_for(cx, "second run", |_| second.exit().is_some());
        assert!(second.text().contains("ran-and-failed"));
        view.read_with(cx, |t, _| assert_eq!(t.terminals.len(), 1, "restart reuses the tab"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn live_sessions_need_confirmation_and_exited_ones_do_not(cx: &mut TestAppContext) {
        let dir = tmp("confirm");
        let config = Config { projects: vec![("p".into(), Some(dir.clone())), ("q".into(), None)], selected: Some(0), ..Config::default() };
        let (view, cx) = open(cx, config, None);
        with_shell(&view, cx);
        let (p, q) = view.read_with(cx, |t, _| (t.projects[0].id, t.projects[1].id));
        launch(&view, cx, AgentKind::Shell, p);
        let core = core_of(&view, cx, 0);
        let id = view.read_with(cx, |t, _| t.terminals[0].id);

        // A running session is not closed without asking; cancelling keeps it alive.
        view.update_in(cx, |t, w, cx| t.request_close_session(id, w, cx));
        view.read_with(cx, |t, _| {
            assert!(t.modal_handle.is_open() && matches!(t.modal, Modal::CloseSession(i) if i == id));
            assert_eq!(t.terminals.len(), 1);
        });
        cx.simulate_keystrokes("escape");
        assert!(core.exit().is_none() && view.read_with(cx, |t, _| t.terminals.len()) == 1);

        // Removing a project with a running process asks even when the setting is off.
        view.update(cx, |t, _| t.confirm_remove = false);
        view.update_in(cx, |t, w, cx| t.request_remove_project(p, w, cx));
        view.read_with(cx, |t, _| {
            assert!(matches!(t.modal, Modal::Remove(i) if i == p) && t.modal_handle.is_open());
            assert_eq!(t.projects.len(), 2);
        });
        cx.simulate_keystrokes("escape");
        // ...but an empty project goes straight away.
        view.update_in(cx, |t, w, cx| t.request_remove_project(q, w, cx));
        view.read_with(cx, |t, _| assert_eq!(t.projects.len(), 1));

        // Confirming terminates the process.
        view.update_in(cx, |t, w, cx| t.request_close_session(id, w, cx));
        view.update_in(cx, |t, w, cx| t.submit_modal(w, cx));
        view.read_with(cx, |t, _| assert!(t.terminals.is_empty()));
        wait_for(cx, "terminated process", |_| core.exit().is_some());

        // An exited session closes without a prompt.
        launch(&view, cx, AgentKind::Shell, p);
        let again = core_of(&view, cx, 0);
        again.write(b"exit 0\r");
        wait_for(cx, "exit", |cx| view.read_with(cx, |t, cx| t.terminals[0].view.read(cx).exited().is_some()));
        let id = view.read_with(cx, |t, _| t.terminals[0].id);
        view.update_in(cx, |t, w, cx| t.request_close_session(id, w, cx));
        view.read_with(cx, |t, _| assert!(t.terminals.is_empty() && !t.modal_handle.is_open()));
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn tabs_rename_reorder_and_custom_commands(cx: &mut TestAppContext) {
        let dir = tmp("tabs");
        let config = Config { projects: vec![("p".into(), Some(dir.clone()))], selected: Some(0), ..Config::default() };
        let (view, cx) = open(cx, config, None);
        with_shell(&view, cx);
        let p = view.read_with(cx, |t, _| t.projects[0].id);
        for _ in 0..3 {
            launch(&view, cx, AgentKind::Shell, p);
        }
        let ids = |cx: &mut VisualTestContext| view.read_with(cx, |t, _| t.project_sessions(p).map(|s| s.id).collect::<Vec<_>>());
        let [a, b, c] = ids(cx)[..] else { panic!() };

        view.update(cx, |t, cx| t.move_session(c, -1, cx));
        assert_eq!(ids(cx), [a, c, b]);
        view.update(cx, |t, cx| t.move_session(a, -1, cx));
        assert_eq!(ids(cx), [a, c, b], "the first tab cannot move left");
        view.update(cx, |t, cx| t.move_session(a, 1, cx));
        assert_eq!(ids(cx), [c, a, b]);

        // Rename through the dialog; an empty name goes back to the automatic one.
        cx.update(|w, cx| view.update(cx, |t, cx| t.open_modal(Modal::RenameSession(a), w, cx)));
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("build");
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |t, cx| {
            let s = t.terminals.iter().find(|s| s.id == a).unwrap();
            assert_eq!(t.session_label(s, cx).as_ref(), "build");
        });
        view.update(cx, |t, cx| t.rename_session(a, "  ", cx));
        view.read_with(cx, |t, _| assert!(t.terminals.iter().find(|s| s.id == a).unwrap().name.is_none()));

        // Right-click loads that tab's menu; its first entry renames that very session.
        let (abc_a, abc_c) = (a, c);
        view.update(cx, |t, cx| t.select_session(p, abc_a, cx));
        view.update(cx, |t, cx| t.load_tab_menu(abc_c, cx));
        let menu = view.read_with(cx, |t, _| t.terminals.iter().find(|s| s.id == abc_c).unwrap().tab_menu.clone());
        cx.update(|w, cx| menu.update(cx, |m, cx| m.open_at(Some(point(px(300.), px(100.))), w, cx)));
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |t, _| assert!(matches!(t.modal, Modal::RenameSession(i) if i == abc_c)));
        cx.simulate_keystrokes("escape");

        // A custom command runs through the shell and is remembered, newest first, without duplicates.
        view.update_in(cx, |t, w, cx| t.launch_command("echo custom-$((20+22))", p, w, cx));
        let core = core_of(&view, cx, 3);
        wait_for(cx, "custom output", |_| core.text().contains("custom-42"));
        view.update_in(cx, |t, w, cx| t.launch_command("echo second", p, w, cx));
        view.update_in(cx, |t, w, cx| t.launch_command("echo custom-$((20+22))", p, w, cx));
        view.read_with(cx, |t, _| {
            assert_eq!(t.commands, ["echo custom-$((20+22))", "echo second"]);
            assert_eq!(t.terminals[3].kind, AgentKind::Custom);
        });
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn switcher_spans_projects_and_attention_navigates_from_settings(cx: &mut TestAppContext) {
        let dir = tmp("attn");
        let fake = script(&dir, "claude", "exec cat");
        let config = Config {
            projects: vec![("one".into(), Some(dir.clone())), ("two".into(), Some(dir.clone()))],
            selected: Some(0),
            track_claude: true,
            ..Config::default()
        };
        let (view, cx) = open(cx, config, Some(dir.join("config").join("config")));
        with_shell(&view, cx);
        view.update(cx, |t, _| t.agents.claude = Some(fake.clone()));
        let (one, two) = view.read_with(cx, |t, _| (t.projects[0].id, t.projects[1].id));
        launch(&view, cx, AgentKind::Shell, one);
        launch(&view, cx, AgentKind::Claude, two);
        launch(&view, cx, AgentKind::Shell, two);
        let claude = view.read_with(cx, |t, _| t.terminals[1].id);

        // The switcher lists every session of every project, grouped by project.
        let items = view.read_with(cx, |t, cx| t.switcher_items(cx).len());
        assert_eq!(items, 3);
        view.update(cx, |t, _| t.selected = Some(one));
        draw(cx);
        draw(cx);
        cx.simulate_keystrokes("cmd-p");
        assert!(view.read_with(cx, |t, _| t.switcher_handle.is_open()));
        cx.simulate_input("claude");
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |t, _| {
            assert!(!t.switcher_handle.is_open());
            assert_eq!((t.selected, t.active_session(two).map(|s| s.id)), (Some(two), Some(claude)));
        });

        // Nothing reported yet: no attention is invented.
        draw(cx);
        view.read_with(cx, |t, _| assert!(t.attention.is_empty() && !t.project_needs_input(two)));

        // A real hook report arrives while Settings is open and project one is selected.
        view.update(cx, |t, _| {
            t.selected = Some(one);
            t.settings = Some(Section::General);
        });
        let launch_id = view.read_with(cx, |t, _| t.terminals[1].launch_id.clone().unwrap());
        let log = dir.join("config").join("sessions").join(format!("{launch_id}.log"));
        let line = agent::event_line(r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash"}"#, agent::now_ms()).unwrap();
        use std::io::Write as _;
        std::fs::OpenOptions::new().append(true).open(&log).unwrap().write_all(line.as_bytes()).unwrap();
        view.update(cx, |t, cx| t.refresh_sessions(cx));
        draw(cx);
        view.read_with(cx, |t, cx| {
            assert_eq!(t.attention.len(), 1);
            assert_eq!((t.attention[0].session, t.attention[0].project), (claude, two));
            assert_eq!(t.project_attention(two), 1);
            assert!(t.project_badge(two, cx).is_some());
        });

        // Choosing it in the attention list leaves Settings and lands on that session.
        view.update(cx, |t, cx| t.focus_session(claude, cx));
        view.read_with(cx, |t, _| {
            assert!(t.settings.is_none());
            assert_eq!((t.selected, t.active_session(two).map(|s| s.id)), (Some(two), Some(claude)));
        });

        // A failed exit raises attention until the user has looked at it.
        launch(&view, cx, AgentKind::Shell, one);
        let core = core_of(&view, cx, 3);
        let sh = view.read_with(cx, |t, _| t.terminals[3].id);
        view.update(cx, |t, cx| t.select_session(two, claude, cx));
        core.write(b"exit 5\r");
        wait_for(cx, "exit", |cx| view.read_with(cx, |t, cx| t.terminals[3].view.read(cx).exited().is_some()));
        draw(cx);
        view.read_with(cx, |t, _| {
            assert!(t.attention.iter().any(|a| a.session == sh && a.reason == terminals::Reason::Failed(5)));
        });
        view.update(cx, |t, cx| t.focus_session(sh, cx));
        draw(cx);
        view.read_with(cx, |t, _| assert!(!t.attention.iter().any(|a| a.session == sh)));
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn tracking_failure_still_starts_the_agent_untracked(cx: &mut TestAppContext) {
        let dir = tmp("trackfail");
        let fake = script(&dir, "claude", "echo UNTRACKED-OK; exec cat");
        // The config directory is a plain file, so the hooks file cannot be written.
        let blocker = dir.join("blocked");
        std::fs::write(&blocker, "x").unwrap();
        let config = Config { projects: vec![("p".into(), Some(dir.clone()))], selected: Some(0), track_claude: true, ..Config::default() };
        let (view, cx) = open(cx, config, Some(blocker.join("config")));
        with_shell(&view, cx);
        view.update(cx, |t, _| t.agents.claude = Some(fake));
        let p = view.read_with(cx, |t, _| t.projects[0].id);
        launch(&view, cx, AgentKind::Claude, p);
        let core = core_of(&view, cx, 0);
        wait_for(cx, "agent banner", |_| core.text().contains("UNTRACKED-OK"));
        view.read_with(cx, |t, _| {
            assert!(t.terminals[0].launch_id.is_none());
            assert!(t.agent_notice.as_ref().is_some_and(|n| n.contains("without it")), "{:?}", t.agent_notice);
        });
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn quit_asks_while_sessions_run_and_history_can_be_disabled(cx: &mut TestAppContext) {
        let dir = tmp("quit");
        let config = Config { projects: vec![("p".into(), Some(dir.clone()))], selected: Some(0), ..Config::default() };
        let (view, cx) = open(cx, config, None);
        with_shell(&view, cx);
        let p = view.read_with(cx, |t, _| t.projects[0].id);
        launch(&view, cx, AgentKind::Shell, p);
        view.update_in(cx, |t, w, cx| t.request_quit(w, cx));
        view.read_with(cx, |t, _| {
            assert!(t.modal_handle.is_open() && matches!(t.modal, Modal::Quit) && !t.quit_now);
        });
        cx.simulate_keystrokes("escape");

        view.update_in(cx, |t, w, cx| t.launch_command("echo one", p, w, cx));
        assert_eq!(view.read_with(cx, |t, _| t.commands.clone()), ["echo one"]);
        view.update(cx, |t, _| {
            t.remember_commands = false;
            t.commands.clear();
        });
        view.update_in(cx, |t, w, cx| t.launch_command("echo two", p, w, cx));
        view.read_with(cx, |t, _| assert!(t.commands.is_empty(), "nothing is remembered while disabled"));
        std::fs::remove_dir_all(dir).ok();
    }

    /// Two projects' worth of setup for split tests: one project with one running shell.
    fn split_setup<'a>(cx: &'a mut TestAppContext, name: &str) -> (Entity<Workspace>, &'a mut VisualTestContext, usize, PathBuf) {
        let dir = tmp(name);
        let config = Config { projects: vec![("p".into(), Some(dir.clone()))], selected: Some(0), ..Config::default() };
        let (view, cx) = open(cx, config, None);
        with_shell(&view, cx);
        let p = view.read_with(cx, |t, _| t.projects[0].id);
        launch(&view, cx, AgentKind::Shell, p);
        (view, cx, p, dir)
    }

    fn focused_session(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
        view.read_with(cx, |t, _| t.layouts.values().next().map(|l| l.focused_session()).or(t.active.values().next().copied()).unwrap())
    }

    #[gpui_kit::test]
    fn splits_route_keys_to_the_focused_pane_and_never_restart_processes(cx: &mut TestAppContext) {
        let (view, cx, p, dir) = split_setup(cx, "splits");
        let first = view.read_with(cx, |t, _| t.terminals[0].id);
        let a = core_of(&view, cx, 0);

        // ⌘D splits right with a new shell that takes the keyboard.
        cx.simulate_keystrokes("cmd-d");
        draw(cx);
        draw(cx);
        let second = view.read_with(cx, |t, _| {
            assert_eq!(t.terminals.len(), 2);
            let l = t.layouts.get(&p).expect("the project is split");
            assert_eq!(l.len(), 2);
            assert_eq!(l.sessions(), [first, t.terminals[1].id]);
            t.terminals[1].id
        });
        let b = core_of(&view, cx, 1);
        assert_ne!(a.pid, b.pid);
        let (view_a, view_b) = view.read_with(cx, |t, cx| (t.terminals[0].view.read(cx).focus_handle(cx), t.terminals[1].view.read(cx).focus_handle(cx)));
        cx.update(|window, _| assert!(view_b.is_focused(window) && !view_a.is_focused(window)));

        // Typing goes to the focused pane only; panes keep independent focus.
        cx.simulate_keystrokes("e c h o space r - $ ( ( 3 + 4 ) ) enter");
        wait_for(cx, "typing in the second pane", |_| b.text().contains("r-7"));
        assert!(!a.text().contains("r-7"));
        cx.simulate_keystrokes("cmd-ctrl-left");
        draw(cx);
        assert_eq!(focused_session(&view, cx), first);
        cx.update(|window, _| assert!(view_a.is_focused(window)));
        cx.simulate_keystrokes("e c h o space l - $ ( ( 5 + 4 ) ) enter");
        wait_for(cx, "typing in the first pane", |_| a.text().contains("l-9"));
        assert!(!b.text().contains("l-9"));
        view.read_with(cx, |t, _| assert_eq!(t.active_session(p).map(|s| s.id), Some(first), "the tab bar follows the focused pane"));

        // Clicking a pane focuses it.
        view.update_in(cx, |t, _, cx| t.terminal_focused(second, cx));
        assert_eq!(focused_session(&view, cx), second);
        view.update_in(cx, |t, _, cx| t.terminal_focused(first, cx));

        // Moving a session to the other side swaps places; the processes are the same ones.
        cx.simulate_keystrokes("cmd-ctrl-shift-right");
        draw(cx);
        view.read_with(cx, |t, _| {
            let l = t.layouts.get(&p).unwrap();
            assert_eq!(l.sessions(), [second, first]);
            assert_eq!(l.focused_session(), first, "focus travels with the session");
        });
        assert!(std::sync::Arc::ptr_eq(&a, &core_of(&view, cx, 0)) && std::sync::Arc::ptr_eq(&b, &core_of(&view, cx, 1)));
        assert!(a.exit().is_none() && b.exit().is_none());
        cx.simulate_keystrokes("e c h o space m - $ ( ( 6 + 6 ) ) enter");
        wait_for(cx, "typing after the move", |_| a.text().contains("m-12"));

        // Resizing by keyboard and maximizing.
        let ratio = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
            view.read_with(cx, |t, _| match &t.layouts.get(&p).unwrap().root {
                crate::panes::Node::Split { ratio, .. } => *ratio,
                _ => unreachable!(),
            })
        };
        assert_eq!(ratio(&view, cx), 0.5);
        cx.simulate_keystrokes("cmd-ctrl-alt-right");
        assert!((ratio(&view, cx) - 0.55).abs() < 1e-5);
        cx.simulate_keystrokes("cmd-shift-enter");
        view.read_with(cx, |t, _| {
            assert!(t.layouts.get(&p).unwrap().zoomed);
            assert_eq!(t.visible_sessions(p), [first]);
        });
        draw(cx);
        cx.simulate_keystrokes("cmd-shift-enter");
        view.read_with(cx, |t, _| assert!(!t.layouts.get(&p).unwrap().zoomed));

        // Closing a pane hides the session; it keeps running and stays a tab.
        cx.simulate_keystrokes("cmd-alt-w");
        view.read_with(cx, |t, _| {
            assert!(t.layouts.is_empty(), "one pane left means no split");
            assert_eq!(t.terminals.len(), 2);
            assert_eq!(t.active_session(p).map(|s| s.id), Some(second));
        });
        assert!(a.exit().is_none() && b.exit().is_none());

        // A hidden session can be shown again in a split without a restart.
        view.update(cx, |t, cx| t.split_with(p, crate::panes::Axis::Column, first, cx));
        view.read_with(cx, |t, _| assert_eq!(t.layouts.get(&p).unwrap().sessions(), [second, first]));
        assert!(std::sync::Arc::ptr_eq(&a, &core_of(&view, cx, 0)));
        assert!(a.exit().is_none());
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn closing_sessions_in_splits_keeps_confirmations_and_collapses_panes(cx: &mut TestAppContext) {
        let (view, cx, p, dir) = split_setup(cx, "split-close");
        view.update_in(cx, |t, w, cx| t.split_new(crate::panes::Axis::Row, w, cx));
        view.update_in(cx, |t, w, cx| t.split_new(crate::panes::Axis::Column, w, cx));
        draw(cx);
        let ids: Vec<usize> = view.read_with(cx, |t, _| t.terminals.iter().map(|s| s.id).collect());
        assert_eq!(view.read_with(cx, |t, _| t.layouts.get(&p).unwrap().len()), 3);
        let cores: Vec<_> = (0..3).map(|i| core_of(&view, cx, i)).collect();

        // A running session in a pane still asks before it is terminated.
        view.update_in(cx, |t, w, cx| t.request_close_session(ids[1], w, cx));
        view.read_with(cx, |t, _| {
            assert!(t.modal_handle.is_open() && matches!(t.modal, Modal::CloseSession(i) if i == ids[1]));
            assert_eq!(t.layouts.get(&p).unwrap().len(), 3);
        });
        cx.simulate_keystrokes("escape");
        assert!(cores[1].exit().is_none());
        view.update_in(cx, |t, w, cx| t.request_close_session(ids[1], w, cx));
        view.update_in(cx, |t, w, cx| t.submit_modal(w, cx));
        wait_for(cx, "terminated session", |_| cores[1].exit().is_some());
        view.read_with(cx, |t, _| {
            assert_eq!(t.layouts.get(&p).unwrap().sessions(), [ids[0], ids[2]]);
            assert!(cores[0].exit().is_none() && cores[2].exit().is_none());
            assert_eq!(t.active_session(p).map(|s| s.id), Some(t.layouts.get(&p).unwrap().focused_session()));
        });

        // Removing the project hangs up what is in its panes and forgets the layout.
        view.update(cx, |t, cx| t.remove_project(p, cx));
        view.read_with(cx, |t, _| assert!(t.layouts.is_empty()));
        wait_for(cx, "panes' processes to exit", |_| cores[0].exit().is_some() && cores[2].exit().is_some());
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn tabs_show_sessions_in_the_focused_pane_and_dragging_resizes(cx: &mut TestAppContext) {
        let (view, cx, p, dir) = split_setup(cx, "split-tabs");
        launch(&view, cx, AgentKind::Shell, p);
        let ids: Vec<usize> = view.read_with(cx, |t, _| t.terminals.iter().map(|s| s.id).collect());
        // Split with the first session in a pane beside the active (second) one.
        view.update(cx, |t, cx| t.split_with(p, crate::panes::Axis::Row, ids[0], cx));
        draw(cx);
        draw(cx);
        view.read_with(cx, |t, _| assert_eq!(t.layouts.get(&p).unwrap().sessions(), [ids[1], ids[0]]));
        let before = core_of(&view, cx, 1);

        // Launching a third session while split replaces nothing it must not: it takes the
        // focused pane (a tab behaves like a tab), and the displaced session keeps running.
        launch(&view, cx, AgentKind::Shell, p);
        let third = view.read_with(cx, |t, _| t.terminals[2].id);
        view.read_with(cx, |t, _| assert_eq!(t.layouts.get(&p).unwrap().sessions(), [ids[1], third]));
        assert!(before.exit().is_none());
        // Selecting the hidden tab swaps it back into the focused pane.
        view.update(cx, |t, cx| t.select_session(p, ids[0], cx));
        view.read_with(cx, |t, _| assert_eq!(t.layouts.get(&p).unwrap().sessions(), [ids[1], ids[0]]));
        // Selecting a session shown in the other pane focuses that pane instead.
        view.update(cx, |t, cx| t.select_session(p, ids[1], cx));
        view.read_with(cx, |t, _| {
            let l = t.layouts.get(&p).unwrap();
            assert_eq!(l.focused_session(), ids[1]);
            assert_eq!(l.sessions(), [ids[1], ids[0]]);
        });

        // Dragging the divider changes the split ratio, within limits.
        draw(cx);
        draw(cx);
        let ratio = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
            view.read_with(cx, |t, _| match &t.layouts.get(&p).unwrap().root {
                crate::panes::Node::Split { ratio, .. } => *ratio,
                _ => unreachable!(),
            })
        };
        let start = ratio(&view, cx);
        let (x, y) = view.read_with(cx, |t, _| {
            let crate::panes::Node::Split { extent, .. } = &t.layouts.get(&p).unwrap().root else { unreachable!() };
            (f32::from(t.sidebar_width) + 8. + (extent.get() - 8.) * start + 4., 300.)
        });
        cx.simulate_mouse_down(point(px(x), px(y)), MouseButton::Left, Default::default());
        cx.simulate_mouse_move(point(px(x + 80.), px(y)), MouseButton::Left, Default::default());
        cx.simulate_mouse_up(point(px(x + 80.), px(y)), MouseButton::Left, Default::default());
        let after = ratio(&view, cx);
        assert!(after > start + 0.02, "dragged from {start} to {after}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn find_searches_scrollback_and_escape_returns_to_the_terminal(cx: &mut TestAppContext) {
        let (view, cx, _p, dir) = split_setup(cx, "find");
        let core = core_of(&view, cx, 0);
        core.write(b"for i in $(seq 1 120); do echo \"row $i needle\"; done; echo done-marker\r");
        wait_for(cx, "output", |_| core.text().contains("done-marker") && core.text().matches("needle").count() >= 120);
        let term = view.read_with(cx, |t, _| t.terminals[0].view.clone());

        cx.simulate_keystrokes("cmd-f");
        draw(cx);
        draw(cx);
        cx.simulate_input("needle");
        draw(cx);
        let status = term.read_with(cx, |v, _| v.find_status());
        assert!(matches!(status, Some((Some(_), n)) if n >= 120), "searching scrollback, got {status:?}");
        let first = status.unwrap().0.unwrap();
        cx.simulate_keystrokes("enter");
        let second = term.read_with(cx, |v, _| v.find_status()).unwrap().0.unwrap();
        assert_ne!(first, second, "Enter moves to the next match");
        cx.simulate_keystrokes("shift-enter");
        assert_eq!(term.read_with(cx, |v, _| v.find_status()).unwrap().0.unwrap(), first);
        assert!(!core.text().contains("needlee"), "find input never reaches the process");

        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(term.read_with(cx, |v, _| v.find_status()).is_none());
        let focus = term.read_with(cx, |v, cx| v.focus_handle(cx));
        cx.update(|window, _| assert!(focus.is_focused(window), "the terminal has the keyboard again"));
        cx.simulate_keystrokes("e c h o space z - $ ( ( 1 + 1 ) ) enter");
        wait_for(cx, "typing after find", |_| core.text().contains("z-2"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[gpui_kit::test]
    fn tab_menu_split_works_from_an_agent_session(cx: &mut TestAppContext) {
        let (view, cx, p, dir) = split_setup(cx, "tabsplit");
        let fake = script(&dir, "codex", "exec cat");
        view.update(cx, |t, _| t.agents.codex = Some(fake.clone()));
        launch(&view, cx, AgentKind::Codex, p);
        let codex = view.read_with(cx, |t, _| t.terminals[1].id);
        view.update(cx, |t, cx| t.select_session(p, codex, cx));
        view.update(cx, |t, cx| t.load_tab_menu(codex, cx));
        let menu = view.read_with(cx, |t, _| t.terminals.iter().find(|s| s.id == codex).unwrap().tab_menu.clone());
        cx.update(|w, cx| menu.update(cx, |m, cx| m.open_at(Some(point(px(300.), px(100.))), w, cx)));
        cx.run_until_parked();
        // Rename, Move left, (Move right disabled), Split right
        cx.simulate_keystrokes("down down down right");
        // Split right opens a chooser; its first entry is a new shell.
        cx.simulate_keystrokes("enter");
        draw(cx);
        draw(cx);
        view.read_with(cx, |t, _| {
            assert_eq!(t.terminals.len(), 3, "a new shell was started");
            assert!(t.layouts.get(&p).is_some(), "the project is split");
        });
        // Choosing an existing session shows it without starting anything.
        let (shell, codex2) = view.read_with(cx, |t, _| (t.terminals[0].id, t.terminals[1].id));
        view.update(cx, |t, cx| t.close_pane(cx));
        view.update(cx, |t, cx| t.select_session(p, codex2, cx));
        view.update(cx, |t, cx| t.split_with(p, crate::panes::Axis::Row, shell, cx));
        view.read_with(cx, |t, _| {
            assert_eq!(t.terminals.len(), 3);
            assert!(t.layouts.get(&p).unwrap().pane_of(shell).is_some());
        });
        std::fs::remove_dir_all(dir).ok();
    }

    /// Real mouse clicks on rows of a tab's menu, with several tabs on screen.
    #[gpui_kit::test]
    fn tab_menu_rows_react_to_mouse_clicks_with_several_tabs(cx: &mut TestAppContext) {
        let (view, cx, p, dir) = split_setup(cx, "tabclick");
        launch(&view, cx, AgentKind::Shell, p);
        let second = view.read_with(cx, |t, _| t.terminals[1].id);
        view.update(cx, |t, cx| t.select_session(p, second, cx));
        view.update(cx, |t, cx| t.load_tab_menu(second, cx));
        draw(cx);
        let menu = view.read_with(cx, |t, _| t.terminals.iter().find(|s| s.id == second).unwrap().tab_menu.clone());
        cx.update(|w, cx| menu.update(cx, |m, cx| m.open_at(Some(point(px(300.), px(100.))), w, cx)));
        draw(cx);
        draw(cx);
        let rename = menu.read_with(cx, |m, _| m.row_bounds(0, 0));
        cx.simulate_mouse_move(rename.center(), None, Default::default());
        draw(cx);
        cx.simulate_click(rename.center(), Default::default());
        draw(cx);
        let renamed = view.read_with(cx, |t, _| matches!(t.modal, Modal::RenameSession(_)));
        assert!(renamed, "a mouse click on Rename opens its dialog with two tabs open");
        cx.simulate_keystrokes("escape");
        view.update(cx, |t, cx| t.load_tab_menu(second, cx));
        cx.update(|w, cx| menu.update(cx, |m, cx| m.open_at(Some(point(px(300.), px(100.))), w, cx)));
        draw(cx);
        draw(cx);
        let row = menu.read_with(cx, |m, _| m.row_bounds(0, 4));
        cx.simulate_mouse_move(row.center(), None, Default::default());
        draw(cx);
        cx.simulate_click(row.center(), Default::default());
        draw(cx);
        let row = menu.read_with(cx, |m, _| m.row_bounds(1, 0));
        cx.simulate_mouse_move(row.center(), None, Default::default());
        draw(cx);
        cx.simulate_click(row.center(), Default::default());
        draw(cx);
        draw(cx);
        let n = view.read_with(cx, |t, _| t.terminals.len());
        assert_eq!(n, 3, "clicking New shell in the submenu starts a shell");
        std::fs::remove_dir_all(dir).ok();
    }
}
