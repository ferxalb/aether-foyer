//! Split panes: several sessions of one project on screen at once.
//!
//! A project has a `Panes` layout only while it is split; without one everything behaves as it
//! did before. Sessions stay owned by `Workspace::terminals`; a pane merely shows one of them,
//! so moving a session between panes, hiding it or maximizing a pane never touches its PTY.
//! The focused pane always shows the project's active session, which keeps tabs, the inspector,
//! shortcuts and attention tracking working unchanged.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels,
    Styled as _, Window, canvas, div, px,
};

use super::Workspace;
use crate::agent::AgentKind;
use crate::icons::HugeIcon;
use super::terminals::kind_icon;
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

impl Workspace {
    /// The project whose panes the keyboard acts on: the open one, outside Settings.
    fn pane_project(&self) -> Option<usize> {
        self.selected.filter(|_| self.settings.is_none())
    }

    /// Sessions of `project` that are on screen right now.
    pub(super) fn visible_sessions(&self, project: usize) -> Vec<usize> {
        match self.layouts.get(&project) {
            Some(l) if l.zoomed => vec![l.focused_session()],
            Some(l) => l.sessions(),
            None => self.active_session(project).map(|t| t.id).into_iter().collect(),
        }
    }

    fn has_session(&self, id: usize) -> bool {
        self.terminals.iter().any(|t| t.id == id)
    }

    /// The focused pane changed: the active session follows, and the keyboard goes there.
    fn pane_changed(&mut self, project: usize, cx: &mut Context<Self>) {
        if let Some(l) = self.layouts.get(&project) {
            self.active.insert(project, l.focused_session());
        }
        self.focus_terminal = true;
        self.scroll_tabs = true;
        cx.notify();
    }

    // ---- structure -------------------------------------------------------

    /// Splits the focused pane and starts a new shell in the new one.
    pub(super) fn split_new(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        self.split_launch(axis, AgentKind::Shell, window, cx);
    }

    /// Splits the focused pane and starts a new session of `kind` (shell or agent) in it.
    pub(super) fn split_launch(&mut self, axis: Axis, kind: AgentKind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else { return };
        if self.active_session(project).is_none() {
            return;
        }
        self.pending_split = Some(axis);
        self.launch_agent(kind, project, window, cx);
        // A launch that failed leaves nothing to place.
        self.pending_split = None;
    }

    /// Shows `session` in a new pane next to the focused one. A session that is already in
    /// another pane moves there; either way its process is untouched.
    pub(super) fn split_with(&mut self, project: usize, axis: Axis, session: usize, cx: &mut Context<Self>) {
        let Some(current) = self.active_session(project).map(|t| t.id) else { return };
        if current == session || !self.has_session(session) {
            return;
        }
        let layout = self.layouts.entry(project).or_insert_with(|| Panes::single(current));
        layout.remove_session(session);
        layout.split(axis, session);
        self.selected = Some(project);
        self.settings = None;
        self.pane_changed(project, cx);
    }

    /// Takes the focused session out of view without touching its process; it stays a tab.
    pub(super) fn close_pane(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else { return };
        let Some(layout) = self.layouts.get_mut(&project) else { return };
        let session = layout.focused_session();
        if layout.remove_session(session) {
            self.collapse_if_single(project);
            self.pane_changed(project, cx);
        }
    }

    fn collapse_if_single(&mut self, project: usize) {
        if let Some(l) = self.layouts.get(&project) {
            if l.len() == 1 {
                let only = l.focused_session();
                self.layouts.remove(&project);
                self.active.insert(project, only);
            }
        }
    }

    /// Called by `close_session`: removes the session from its project's panes. Returns whether
    /// it was shown, in which case the active session has already been moved to a neighbor.
    pub(super) fn forget_in_layout(&mut self, project: usize, session: usize) -> bool {
        let Some(layout) = self.layouts.get_mut(&project) else { return false };
        if layout.pane_of(session).is_none() {
            return false;
        }
        if !layout.remove_session(session) {
            self.layouts.remove(&project);
            return false;
        }
        self.collapse_if_single(project);
        if let Some(l) = self.layouts.get(&project) {
            self.active.insert(project, l.focused_session());
        }
        true
    }

    /// Makes `session` the one shown in the focused pane, or focuses the pane that has it.
    pub(super) fn show_in_layout(&mut self, project: usize, session: usize) {
        let Some(l) = self.layouts.get_mut(&project) else { return };
        match l.pane_of(session) {
            Some(pane) => {
                l.focus_pane(pane);
            }
            None => {
                let pane = l.focus;
                l.set_session(pane, session);
            }
        }
    }

    /// A terminal took the keyboard (a click): its pane becomes the focused one.
    pub(super) fn terminal_focused(&mut self, session: usize, cx: &mut Context<Self>) {
        let Some(project) = self.terminals.iter().find(|t| t.id == session).map(|t| t.project) else { return };
        let Some(layout) = self.layouts.get_mut(&project) else { return };
        if let Some(pane) = layout.pane_of(session).filter(|p| *p != layout.focus) {
            layout.focus_pane(pane);
            self.active.insert(project, session);
            self.scroll_tabs = true;
            cx.notify();
        }
    }

    // ---- navigation ------------------------------------------------------

    pub(super) fn focus_dir(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else { return };
        let Some(layout) = self.layouts.get_mut(&project) else { return };
        if let Some(pane) = layout.neighbor(dir) {
            layout.focus_pane(pane);
            layout.zoomed = false;
            self.pane_changed(project, cx);
        }
    }

    pub(super) fn cycle_pane(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else { return };
        let Some(layout) = self.layouts.get_mut(&project) else { return };
        let next = layout.cycle(step);
        layout.focus_pane(next);
        self.pane_changed(project, cx);
    }

    /// Moves the focused session into the neighboring pane, swapping places with what is there.
    /// Focus goes with the session; no process restarts.
    pub(super) fn move_pane(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else { return };
        let Some(layout) = self.layouts.get_mut(&project) else { return };
        if let Some(other) = layout.neighbor(dir) {
            let mine = layout.focus;
            layout.swap(mine, other);
            layout.focus_pane(other);
            self.pane_changed(project, cx);
        }
    }

    pub(super) fn resize_pane(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else { return };
        if self.layouts.get_mut(&project).is_some_and(|l| !l.zoomed && l.resize(dir)) {
            cx.notify();
        }
    }

    pub(super) fn toggle_zoom(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.pane_project() else { return };
        if let Some(l) = self.layouts.get_mut(&project) {
            l.toggle_zoom();
            self.pane_changed(project, cx);
        }
    }

    fn set_split_ratio(&mut self, project: usize, split: usize, first: Pixels, total: f32, cx: &mut Context<Self>) {
        if let Some(l) = self.layouts.get_mut(&project) {
            l.set_ratio(split, f32::from(first) / total.max(1.));
            cx.notify();
        }
    }

    /// Opens find in the focused terminal.
    pub(super) fn find_in_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.visible_terminal() {
            view.update(cx, |v, cx| v.open_find(window, cx));
        }
    }

    // ---- menu ------------------------------------------------------------

    /// A right click: that pane takes focus, and the menu is filled for it.
    fn pane_context(&mut self, project: usize, session: usize, cx: &mut Context<Self>) {
        if let Some(l) = self.layouts.get_mut(&project) {
            if let Some(pane) = l.pane_of(session) {
                l.focus_pane(pane);
                self.active.insert(project, session);
            }
        }
        self.load_pane_menu(project, session, cx);
        cx.notify();
    }

    pub(super) fn load_pane_menu_for_demo(&mut self, project: usize, session: usize, cx: &mut Context<Self>) {
        self.load_pane_menu(project, session, cx);
    }

    fn load_pane_menu(&mut self, project: usize, session: usize, cx: &mut Context<Self>) {
        let Some(view) = self.terminals.iter().find(|t| t.id == session).map(|t| t.view.clone()) else { return };
        let layout = self.layouts.get(&project);
        let (count, zoomed) = layout.map_or((1, false), |l| (l.len(), l.zoomed));
        let neighbor = |d: Dir| layout.is_some_and(|l| !l.zoomed && l.neighbor(d).is_some());
        let (has_selection, exited) = (view.read(cx).has_selection(), view.read(cx).exited().is_some());
        let weak = cx.entity().downgrade();
        let act = move |f: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
            let weak = weak.clone();
            move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                weak.update(cx, |t, cx| f(t, window, cx)).ok();
            }
        };
        let mac = cfg!(target_os = "macos");
        let key = |mac_keys: &'static str, other: &'static str| if mac { mac_keys } else { other };
        let mut items = vec![
            MenuItem::new("p-copy", "Copy").icon(HugeIcon::Copy).disabled(!has_selection).on_click({
                let view = view.clone();
                move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                    view.update(cx, |v, cx| {
                        v.copy_selection(cx);
                    })
                }
            }),
            MenuItem::new("p-paste", "Paste").disabled(exited).on_click({
                let view = view.clone();
                move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| view.update(cx, |v, cx| v.paste(cx))
            }),
            MenuItem::separator(),
            MenuItem::new("p-find", "Find…")
                .icon(HugeIcon::Search)
                .shortcut(key("secondary-f", "ctrl-shift-f"))
                .on_click(act(|t, w, cx| t.find_in_terminal(w, cx))),
            MenuItem::separator(),
            self.split_submenu("p-right", "Split right", Axis::Row, session, key("secondary-d", "ctrl-shift-d"), HugeIcon::PanelRight, cx),
            self.split_submenu("p-down", "Split down", Axis::Column, session, key("secondary-shift-d", "ctrl-alt-d"), HugeIcon::Minus, cx),
        ];
        if count > 1 {
            items.push(MenuItem::separator());
            items.push(
                MenuItem::new("p-zoom", if zoomed { "Restore panes" } else { "Maximize pane" })
                    .shortcut(key("secondary-shift-enter", "ctrl-shift-enter"))
                    .on_click(act(|t, _, cx| t.toggle_zoom(cx))),
            );
            for (id, label, icon, dir) in [
                ("p-mleft", "Move session left", HugeIcon::ArrowLeft, Dir::Left),
                ("p-mright", "Move session right", HugeIcon::ArrowRight, Dir::Right),
                ("p-mup", "Move session up", HugeIcon::ArrowUp, Dir::Up),
                ("p-mdown", "Move session down", HugeIcon::ArrowDown, Dir::Down),
            ] {
                if neighbor(dir) {
                    let weak = cx.entity().downgrade();
                    items.push(MenuItem::new(id, label).icon(icon).on_click(
                        move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                            weak.update(cx, |t, cx| t.move_pane(dir, cx)).ok();
                        },
                    ));
                }
            }
            items.push(
                MenuItem::new("p-hide", "Close pane")
                    .description("The session keeps running")
                    .on_click(act(|t, _, cx| t.close_pane(cx))),
            );
        }
        items.push(MenuItem::separator());
        {
            let weak = cx.entity().downgrade();
            items.push(
                MenuItem::new("p-close", if exited { "Close session" } else { "Terminate session…" })
                    .icon(HugeIcon::X)
                    .on_click(move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                        weak.update(cx, |t, cx| t.request_close_session(session, window, cx)).ok();
                    }),
            );
        }
        if let Some(t) = self.terminals.iter().find(|t| t.id == session) {
            t.pane_menu.clone().update(cx, |m, cx| m.set_items(items, cx));
        }
    }

    // ---- rendering -------------------------------------------------------

    /// The terminal area of a project: one terminal, or its tree of split panes.
    pub(super) fn render_panes(&self, project: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.layouts.get(&project) {
            None => match self.active_session(project) {
                Some(t) => self.render_pane(project, 0, t.id, false, true, cx),
                None => div().into_any_element(),
            },
            Some(l) if l.zoomed => self.render_pane(project, l.focus, l.focused_session(), false, true, cx),
            Some(l) => self.render_node(project, &l.root, l.focus, cx),
        }
    }

    fn render_node(&self, project: usize, node: &Node, focus: usize, cx: &mut Context<Self>) -> AnyElement {
        match node {
            Node::Leaf { pane, session } => self.render_pane(project, *pane, *session, true, *pane == focus, cx),
            Node::Split { id, axis, ratio, extent, a, b } => {
                let (id, axis) = (*id, *axis);
                let row = axis == Axis::Row;
                // The divider's room is measured while painting; the first frame guesses.
                let measured = if extent.get() > 1. { extent.get() } else { 1000. };
                let total = (measured - DIVIDER).max(1.);
                let min = if row { MIN_WIDTH } else { MIN_HEIGHT };
                let weak = cx.entity().downgrade();
                let resize_extent = extent.clone();
                let mut split = Resizable::new(("pane-split", id), if row { "Resize panes" } else { "Resize panes vertically" }, px(ratio * total))
                    .first_limits(PaneLimits::new(px(min), px(100_000.)))
                    .second_limits(PaneLimits::new(px(min), px(100_000.)))
                    .on_resize(move |first, _, cx| {
                        let total = (resize_extent.get().max(DIVIDER + 1.) - DIVIDER).max(1.);
                        let first = *first;
                        weak.update(cx, |t, cx| t.set_split_ratio(project, id, first, total, cx)).ok();
                    })
                    .first(self.render_node(project, a, focus, cx))
                    .second(self.render_node(project, b, focus, cx));
                if !row {
                    split = split.vertical();
                }
                let probe = extent.clone();
                div()
                    .relative()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .child(split)
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                let now = f32::from(if row { bounds.size.width } else { bounds.size.height });
                                if (probe.get() - now).abs() > 0.5 {
                                    probe.set(now);
                                    window.refresh();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .into_any_element()
            }
        }
    }

    /// One pane. Unfocused panes in a split are veiled slightly rather than framed, so the
    /// terminal keeps every pixel and the keyboard's destination is still obvious.
    fn render_pane(&self, project: usize, pane: usize, session: usize, multi: bool, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(t) = self.terminals.iter().find(|t| t.id == session) else { return div().into_any_element() };
        let view = t.view.clone();
        // A program that asked for mouse events keeps its right clicks.
        let owns_mouse = view.read(cx).reports_mouse();
        let theme = UiTheme::read(cx).clone();
        let veil = (multi && !focused)
            .then(|| div().absolute().top_0().left_0().size_full().bg(theme.colors.background.opacity(0.32)));
        let body = div()
            .id(("pane", pane))
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(view)
            .children(veil)
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, _, cx| this.pane_context(project, session, cx)));
        if owns_mouse {
            body.into_any_element()
        } else {
            Menu::new(&t.pane_menu, "Pane actions").size_full().context_area(body).into_any_element()
        }
    }

    // ---- tab menu --------------------------------------------------------

    /// "Split right ▸" / "Split down ▸": the user picks what goes in the new pane: a new shell,
    /// a new agent, or any other session of the project (moved there, process untouched).
    /// `anchor` is the session the pane menu / tab belongs to; it is never offered to itself.
    fn split_submenu(
        &self,
        id: &'static str,
        label: &'static str,
        axis: Axis,
        anchor: usize,
        shell_shortcut: &'static str,
        icon: HugeIcon,
        cx: &mut Context<Self>,
    ) -> MenuItem {
        let Some(project) = self.terminals.iter().find(|t| t.id == anchor).map(|t| t.project) else {
            return MenuItem::new(id, label).disabled(true);
        };
        let weak = cx.entity().downgrade();
        let launch = |kind: AgentKind| {
            let weak = weak.clone();
            move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                weak.update(cx, |t, cx| t.split_launch(axis, kind, window, cx)).ok();
            }
        };
        let has_path = self.project(project).is_some_and(|p| p.path.is_some());
        let mut shell = MenuItem::new((id, 0usize), "New shell").icon(HugeIcon::SquareTerminal);
        if !shell_shortcut.is_empty() {
            shell = shell.shortcut(shell_shortcut);
        }
        let mut items = vec![shell.on_click(launch(AgentKind::Shell))];
        for (n, kind) in [(1usize, AgentKind::Claude), (2, AgentKind::Codex)] {
            let mut item = MenuItem::new((id, n), format!("New {}", kind.label())).icon(kind_icon(kind));
            if !self.agents.available(kind) {
                item = item.disabled(true).description("Not found on this Mac");
            } else if !has_path {
                item = item.disabled(true).description("Add a folder to this project first");
            }
            items.push(item.on_click(launch(kind)));
        }
        let others: Vec<(usize, String, HugeIcon)> = self
            .project_sessions(project)
            .filter(|t| t.id != anchor)
            .map(|t| (t.id, self.session_label(t, cx).to_string(), kind_icon(t.kind)))
            .collect();
        if !others.is_empty() {
            items.push(MenuItem::separator());
            for (session, name, icon) in others {
                let weak = weak.clone();
                items.push(MenuItem::new((id, 100 + session), name).icon(icon).on_click(
                    move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                        weak.update(cx, |t, cx| t.split_with(project, axis, session, cx)).ok();
                    },
                ));
            }
        }
        MenuItem::submenu(id, label, items).icon(icon)
    }

    /// Items for a tab's menu that put sessions in a pane next to the focused one.
    pub(super) fn tab_split_items(&self, id: usize, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let Some(project) = self.terminals.iter().find(|t| t.id == id).map(|t| t.project) else { return Vec::new() };
        let is_current = self.active_session(project).is_some_and(|t| t.id == id);
        if is_current {
            // The session on screen can't be shown next to itself: choose what goes beside it.
            return vec![
                self.split_submenu("t-split-right", "Split right", Axis::Row, id, "", HugeIcon::PanelRight, cx),
                self.split_submenu("t-split-down", "Split down", Axis::Column, id, "", HugeIcon::Minus, cx),
            ];
        }
        // Another tab: put that very session next to the one on screen.
        let weak = cx.entity().downgrade();
        [("t-split-right", "Show to the right", Axis::Row, HugeIcon::PanelRight), ("t-split-down", "Show below", Axis::Column, HugeIcon::Minus)]
            .into_iter()
            .map(|(item, label, axis, icon)| {
                let weak = weak.clone();
                MenuItem::new(item, label).icon(icon).on_click(
                    move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                        weak.update(cx, |t, cx| t.split_with(project, axis, id, cx)).ok();
                    },
                )
            })
            .collect()
    }
}
