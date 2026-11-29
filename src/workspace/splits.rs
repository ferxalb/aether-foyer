//! Split panes: several sessions of one project on screen at once.
//!
//! A project has a `Panes` layout only while it is split; without one everything behaves as it
//! did before. Sessions stay owned by `Workspace::terminals`; a pane merely shows one of them,
//! so moving a session between panes, hiding it or maximizing a pane never touches its PTY.
//! The focused pane always shows the project's active session, which keeps tabs, the inspector,
//! shortcuts and attention tracking working unchanged.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Pixels, Styled as _, Window, canvas, div, px,
};

use super::Workspace;
use super::terminals::kind_icon;
use crate::agent::AgentKind;
use crate::icons::HugeIcon;
use crate::panes::{Axis, Dir, Node, Panes};
use crate::ui::{
    menu::{Menu, MenuItem},
    resizable::{PaneLimits, Resizable},
    theme::UiTheme,
};

/// Width of the divider `Resizable` draws between two panes.
const DIVIDER: f32 = 8.;
const MIN_WIDTH: f32 = 160.;
const MIN_HEIGHT: f32 = 80.;

#[path = "split_layout.rs"]
mod split_layout;
#[path = "split_menus.rs"]
mod split_menus;
#[path = "split_render.rs"]
mod split_render;
