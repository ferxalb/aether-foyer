//! The application shell: project sidebar, workspace pane, settings, palette and dialogs.

use std::{collections::HashMap, path::PathBuf, time::Duration};

use crate::agent::Stamp;

use crate::icons::{HugeIcon, hugeicon};
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, PathPromptOptions,
    Pixels, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, WeakEntity, Window, actions, div, prelude::FluentBuilder as _, px,
};

use crate::agent::{self, AgentKind, Detected, Session};
use crate::config::Config;
use crate::panes::{Axis, Dir, Panes};
use crate::terminal_view::{ClearTerminal, Find, FindNext, FindPrev, SendBackTab, SendTab};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant, style_button},
    command::{CommandEvent, CommandItem, CommandState, command_dialog_popup},
    dialog::{
        DialogHandle, dialog_description, dialog_footer, dialog_header, dialog_popup, dialog_title,
        dialog_with, immediate_dialog_with,
    },
    enter_motion,
    input::{Input, InputEvent, InputState},
    kbd::Kbd,
    menu::{Menu, MenuItem, MenuState},
    resizable::{PaneLimits, Resizable},
    sidebar::{Sidebar, SidebarItem, SidebarItemSize, sidebar_group_label},
    switch::Switch,
    tabs::{Tab, Tabs},
    theme::{Appearance, UiTheme},
    title_bar::window_drag_area,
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
        FindInTerminal,
        OpenUsage
    ]
);

#[cfg(target_os = "macos")]
macro_rules! m {
    () => {
        "cmd-"
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! m {
    () => {
        "ctrl-"
    };
}
// ⌘T/⌘W on macOS; elsewhere Ctrl-T and Ctrl-W belong to the shell, so use Ctrl-Shift.
#[cfg(target_os = "macos")]
macro_rules! tab_keys {
    () => {
        ("cmd-t", "cmd-w", "cmd-shift-]", "cmd-shift-[")
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! tab_keys {
    () => {
        (
            "ctrl-shift-t",
            "ctrl-shift-w",
            "ctrl-pagedown",
            "ctrl-pageup",
        )
    };
}
// Reordering a tab: ⌘⌥←/→ on macOS, Ctrl-Shift-PageUp/PageDown elsewhere.
#[cfg(target_os = "macos")]
macro_rules! move_keys {
    () => {
        ("cmd-alt-left", "cmd-alt-right")
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! move_keys {
    () => {
        ("ctrl-shift-pageup", "ctrl-shift-pagedown")
    };
}
// Panes. Focus, move a session, and resize each take the four arrows with a growing chord.
#[cfg(target_os = "macos")]
macro_rules! pane_keys {
    () => {
        (
            "cmd-d",
            "cmd-shift-d",
            "cmd-]",
            "cmd-[",
            "cmd-shift-enter",
            "cmd-alt-w",
        )
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! pane_keys {
    () => {
        (
            "ctrl-shift-d",
            "ctrl-alt-d",
            "ctrl-alt-]",
            "ctrl-alt-[",
            "ctrl-shift-enter",
            "ctrl-alt-w",
        )
    };
}
#[cfg(target_os = "macos")]
macro_rules! focus_prefix {
    () => {
        "cmd-ctrl-"
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! focus_prefix {
    () => {
        "ctrl-alt-"
    };
}
#[cfg(target_os = "macos")]
macro_rules! move_prefix {
    () => {
        "cmd-ctrl-shift-"
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! move_prefix {
    () => {
        "ctrl-alt-shift-"
    };
}
#[cfg(target_os = "macos")]
macro_rules! resize_prefix {
    () => {
        "cmd-ctrl-alt-"
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! resize_prefix {
    () => {
        "ctrl-shift-"
    };
}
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
const SIDEBAR_DEFAULT: f32 = 220.;

struct Project {
    id: usize,
    /// Stable identity (saved in the configuration); work history refers to this.
    uid: crate::work::ids::ProjectUid,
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
    RestoreWorkspace(usize),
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
    /// Project row that fades in once after being added (never on startup load or search).
    entering_project: Option<usize>,
    selected: Option<usize>,
    collapsed_project: Option<usize>,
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
    /// Whether new work sessions are saved (Settings › General).
    save_work_history: bool,
    agents: Detected,
    /// Login shell used for shell sessions and to start agents; replaced in tests.
    shell: PathBuf,
    terminals: Vec<terminals::TermSession>,
    saved_workspaces: HashMap<usize, serde_json::Value>,
    next_session: usize,
    /// Split panes of the projects that have them; the rest show their active session alone.
    layouts: HashMap<usize, Panes>,
    /// Set while a new session is launched to open in a split instead of replacing a pane.
    pending_split: Option<Axis>,
    /// The tab shown per project.
    active: HashMap<usize, usize>,
    /// Hook-log data of tracked Claude Code sessions (optional; empty when tracking is off).
    observed: Vec<Session>,
    /// Usage Observatory: observations, opt-ins and the Usage view state.
    usage: usage_state::UsageUi,
    /// In-app updater: what Settings › About shows and the background task behind it.
    updates: update_state::UpdateUi,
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
    /// The native work surface (work sessions, composer, inspector); owns its own state.
    work: Entity<work::WorkSurface>,
    work_header: Entity<work::WorkHeader>,
    /// Cached Git branch per project id (read off the UI thread from `.git/HEAD`).
    git_branches: HashMap<usize, Option<String>>,
    /// Projects whose `.git/HEAD` read is currently in flight.
    git_branch_in_flight: std::collections::HashSet<usize>,
    /// First-run onboarding state (see `welcome.rs`).
    welcome: welcome::Welcome,
    _subs: Vec<Subscription>,
}

#[path = "app_menu.rs"]
mod app_menu;
#[path = "git_branch.rs"]
mod git_branch;
#[path = "chrome.rs"]
mod chrome;
#[path = "content.rs"]
mod content;
#[path = "demo.rs"]
mod demo;
#[path = "dialogs.rs"]
mod dialogs;
#[path = "hints.rs"]
mod hints;
#[path = "init.rs"]
mod init;
#[path = "palette.rs"]
mod palette;
#[path = "projects.rs"]
mod projects;
#[path = "render.rs"]
mod render;
#[path = "settings.rs"]
mod settings;
#[path = "sidebar.rs"]
mod sidebar;
#[path = "splits.rs"]
mod splits;
#[path = "terminals.rs"]
mod terminals;
#[cfg(test)]
#[path = "test_support.rs"]
mod test_support;
#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
#[path = "dither_settings.rs"]
mod dither_settings;
#[path = "dither_tests.rs"]
#[cfg(test)]
mod dither_tests;
#[path = "update_run.rs"]
mod update_run;
#[path = "update_settings.rs"]
mod update_settings;
#[path = "update_state.rs"]
mod update_state;
#[cfg(test)]
#[path = "update_tests.rs"]
mod update_tests;
#[path = "usage_cards.rs"]
mod usage_cards;
#[path = "usage_demo.rs"]
mod usage_demo;
#[path = "usage_guidance.rs"]
mod usage_guidance;
#[path = "usage_launch.rs"]
mod usage_launch;
#[path = "usage_settings.rs"]
mod usage_settings;
#[path = "usage_state.rs"]
mod usage_state;
#[cfg(test)]
#[path = "usage_tests.rs"]
mod usage_tests;
#[path = "usage_view.rs"]
mod usage_view;
#[path = "welcome.rs"]
mod welcome;
#[path = "welcome_view.rs"]
mod welcome_view;
#[cfg(test)]
#[path = "welcome_tests.rs"]
mod welcome_tests;
#[path = "work/mod.rs"]
mod work;
#[path = "work_demo.rs"]
mod work_demo;
#[path = "work_gallery.rs"]
mod work_gallery;
#[path = "work_history.rs"]
mod work_history;
#[path = "work_page.rs"]
mod work_page;
#[path = "work_settings.rs"]
mod work_settings;
#[path = "work_store.rs"]
mod work_store;
