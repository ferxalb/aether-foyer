//! Terminal sessions of a project: launching shells, agent CLIs and custom commands in real
//! PTYs, the scrollable session tabs, the switcher, attention tracking and the inspector.
//!
//! Two kinds of facts are kept apart everywhere they are shown:
//! * **process state** (running, exit code, pid, command, folder) comes from the PTY itself;
//! * **provider-reported activity** (working, needs input, model) exists only when Claude Code
//!   was launched with the optional hooks and actually reported it.
//!
//! Running a process never depends on tracking. A tracked session merely has a launch id
//! that links it to the hook log; every other session is a plain terminal with no status.

use std::{path::PathBuf, time::Duration};

use crate::icons::{HugeIcon, hugeicon};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, prelude::FluentBuilder as _, px,
};

use super::{Modal, Workspace};
use crate::agent::{self, Activity, AgentKind, Session, Tracking};
use crate::terminal::{self, Core, SpawnSpec};
use crate::terminal_view::{TerminalEvent, TerminalView};
use crate::ui::menu::MenuState;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant, style_button},
    command::CommandItem,
    menu::{Menu, MenuItem},
    switch::Switch,
    theme::UiTheme,
};

/// Everything needed to start (or restart) a session's process.
#[derive(Clone)]
struct Plan {
    program: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
    cwd: PathBuf,
}

/// One running terminal in a project.
pub(super) struct TermSession {
    pub(super) id: usize,
    pub(super) project: usize,
    pub(super) kind: AgentKind,
    pub(super) view: Entity<TerminalView>,
    /// Set only for sessions launched with Claude Code tracking on.
    pub(super) launch_id: Option<String>,
    /// A name chosen by the user; wins over the terminal title.
    pub(super) name: Option<SharedString>,
    /// What was started, for display: the shell, the agent executable, or the command line.
    pub(super) command: SharedString,
    pub(super) started_ms: u64,
    /// Whether the user has seen this session's failed exit (clears its attention).
    /// Each session owns its menus: a menu entity drawn by several tabs or panes is rendered
    /// (and clicked) once per copy, which broke every click as soon as a project had two sessions.
    pub(super) tab_menu: Entity<MenuState>,
    pub(super) pane_menu: Entity<MenuState>,
    exit_seen: bool,
    plan: Plan,
    _sub: Subscription,
}

/// Why a session wants the user: provider-reported input, a failed process exit, or a built-in
/// agent awaiting approval in a work session.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Reason {
    NeedsInput(Option<String>),
    Failed(u32),
    NeedsApproval { title: String, detail: String },
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Attention {
    pub(super) session: usize,
    pub(super) work_session: Option<crate::work::ids::SessionId>,
    pub(super) project: usize,
    pub(super) reason: Reason,
}

/// Inputs of the "New session" menu; it is rebuilt only when one of them changes.
#[derive(Clone, PartialEq, Default)]
pub(super) struct NewMenuKey {
    project: Option<usize>,
    has_path: bool,
    claude: bool,
    codex: bool,
    antigravity: bool,
    scanning: bool,
    commands: Vec<String>,
}

fn ago(ms: u64) -> String {
    let secs = agent::now_ms().saturating_sub(ms) / 1000;
    match secs {
        0..=4 => "just now".into(),
        5..=59 => format!("{secs}s ago"),
        60..=3599 => format!("{}m ago", secs / 60),
        _ => format!("{}h ago", secs / 3600),
    }
}

#[path = "restore.rs"]
mod restore;
#[path = "term_attention.rs"]
mod term_attention;
#[path = "term_launch.rs"]
mod term_launch;
#[path = "term_launcher.rs"]
mod term_launcher;
#[path = "term_lifecycle.rs"]
mod term_lifecycle;
#[path = "term_menus.rs"]
mod term_menus;
#[path = "term_polling.rs"]
mod term_polling;
#[path = "term_project_view.rs"]
mod term_project_view;
#[path = "term_state.rs"]
mod term_state;
#[path = "term_status.rs"]
mod term_status;
#[path = "term_tabs.rs"]
mod term_tabs;
#[path = "usage_inspector.rs"]
mod usage_inspector;

pub(super) fn kind_icon(kind: AgentKind) -> HugeIcon {
    match kind {
        AgentKind::Claude => HugeIcon::ClaudeCode,
        AgentKind::Codex => HugeIcon::Codex,
        AgentKind::Antigravity => HugeIcon::Antigravity,
        AgentKind::Shell | AgentKind::Custom => HugeIcon::SquareTerminal,
    }
}
