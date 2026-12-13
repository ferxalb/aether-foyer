//! Split panes: the pane context menu and the "Split …" submenus.

use gpui_kit::{Context, Window};

use super::super::Workspace;
use super::super::terminals::kind_icon;
use crate::agent::AgentKind;
use crate::icons::HugeIcon;
use crate::panes::{Axis, Dir};
use crate::ui::menu::MenuItem;

impl Workspace {
    /// A right click: that pane takes focus, and the menu is filled for it.
    pub(super) fn pane_context(&mut self, project: usize, session: usize, cx: &mut Context<Self>) {
        if let Some(l) = self.layouts.get_mut(&project) {
            if let Some(pane) = l.pane_of(session) {
                l.focus_pane(pane);
                self.active.insert(project, session);
            }
        }
        self.load_pane_menu(project, session, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn load_pane_menu_for_demo(
        &mut self,
        project: usize,
        session: usize,
        cx: &mut Context<Self>,
    ) {
        self.load_pane_menu(project, session, cx);
    }

    fn load_pane_menu(&mut self, project: usize, session: usize, cx: &mut Context<Self>) {
        let Some(view) = self
            .terminals
            .iter()
            .find(|t| t.id == session)
            .map(|t| t.view.clone())
        else {
            return;
        };
        let layout = self.layouts.get(&project);
        let (count, zoomed) = layout.map_or((1, false), |l| (l.len(), l.zoomed));
        let neighbor = |d: Dir| layout.is_some_and(|l| !l.zoomed && l.neighbor(d).is_some());
        let (has_selection, exited) = (
            view.read(cx).has_selection(),
            view.read(cx).exited().is_some(),
        );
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
            MenuItem::new("p-copy", "Copy")
                .icon(HugeIcon::Copy)
                .disabled(!has_selection)
                .on_click({
                    let view = view.clone();
                    move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                        view.update(cx, |v, cx| {
                            v.copy_selection(cx);
                        })
                    }
                }),
            MenuItem::new("p-paste", "Paste")
                .disabled(exited)
                .on_click({
                    let view = view.clone();
                    move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                        view.update(cx, |v, cx| v.paste(cx))
                    }
                }),
            MenuItem::separator(),
            MenuItem::new("p-find", "Find…")
                .icon(HugeIcon::Search)
                .shortcut(key("secondary-f", "ctrl-shift-f"))
                .on_click(act(|t, w, cx| t.find_in_terminal(w, cx))),
            MenuItem::separator(),
            self.split_submenu(
                "p-right",
                "Split right",
                Axis::Row,
                session,
                key("secondary-d", "ctrl-shift-d"),
                HugeIcon::PanelRight,
                cx,
            ),
            self.split_submenu(
                "p-down",
                "Split down",
                Axis::Column,
                session,
                key("secondary-shift-d", "ctrl-alt-d"),
                HugeIcon::Minus,
                cx,
            ),
        ];
        if count > 1 {
            items.push(MenuItem::separator());
            items.push(
                MenuItem::new(
                    "p-zoom",
                    if zoomed {
                        "Restore panes"
                    } else {
                        "Maximize pane"
                    },
                )
                .shortcut(key("secondary-shift-enter", "ctrl-shift-enter"))
                .on_click(act(|t, _, cx| t.toggle_zoom(cx))),
            );
            for (id, label, icon, dir) in [
                (
                    "p-mleft",
                    "Move session left",
                    HugeIcon::ArrowLeft,
                    Dir::Left,
                ),
                (
                    "p-mright",
                    "Move session right",
                    HugeIcon::ArrowRight,
                    Dir::Right,
                ),
                ("p-mup", "Move session up", HugeIcon::ArrowUp, Dir::Up),
                (
                    "p-mdown",
                    "Move session down",
                    HugeIcon::ArrowDown,
                    Dir::Down,
                ),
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
                MenuItem::new(
                    "p-close",
                    if exited {
                        "Close session"
                    } else {
                        "Terminate session…"
                    },
                )
                .icon(HugeIcon::X)
                .on_click(
                    move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                        weak.update(cx, |t, cx| t.request_close_session(session, window, cx))
                            .ok();
                    },
                ),
            );
        }
        if let Some(t) = self.terminals.iter().find(|t| t.id == session) {
            t.pane_menu
                .clone()
                .update(cx, |m, cx| m.set_items(items, cx));
        }
    }

    /// "Split right ▸" / "Split down ▸": the user picks what goes in the new pane: a new shell,
    /// a new agent, or any other session of the project (moved there, process untouched).
    /// `anchor` is the session the pane menu / tab belongs to; it is never offered to itself.
    pub(super) fn split_submenu(
        &self,
        id: &'static str,
        label: &'static str,
        axis: Axis,
        anchor: usize,
        shell_shortcut: &'static str,
        icon: HugeIcon,
        cx: &mut Context<Self>,
    ) -> MenuItem {
        let Some(project) = self
            .terminals
            .iter()
            .find(|t| t.id == anchor)
            .map(|t| t.project)
        else {
            return MenuItem::new(id, label).disabled(true);
        };
        let weak = cx.entity().downgrade();
        let launch = |kind: AgentKind| {
            let weak = weak.clone();
            move |_: &_, window: &mut Window, cx: &mut gpui_kit::App| {
                weak.update(cx, |t, cx| t.split_launch(axis, kind, window, cx))
                    .ok();
            }
        };
        let has_path = self.project(project).is_some_and(|p| p.path.is_some());
        let mut shell = MenuItem::new((id, 0usize), "New shell").icon(HugeIcon::SquareTerminal);
        if !shell_shortcut.is_empty() {
            shell = shell.shortcut(shell_shortcut);
        }
        let mut items = vec![shell.on_click(launch(AgentKind::Shell))];
        for (n, kind) in [
            (1usize, AgentKind::Claude),
            (2, AgentKind::Codex),
            (3, AgentKind::Antigravity),
        ] {
            let mut item =
                MenuItem::new((id, n), format!("New {}", kind.label())).icon(kind_icon(kind));
            if !self.agents.available(kind) {
                item = item
                    .disabled(true)
                    .description(crate::onboarding::not_found(self.welcome.scan.running()));
            } else if !has_path {
                item = item
                    .disabled(true)
                    .description("Add a folder to this project first");
            }
            items.push(item.on_click(launch(kind)));
        }
        let others: Vec<(usize, String, HugeIcon)> = self
            .project_sessions(project)
            .filter(|t| t.id != anchor)
            .map(|t| {
                (
                    t.id,
                    self.session_label(t, cx).to_string(),
                    kind_icon(t.kind),
                )
            })
            .collect();
        if !others.is_empty() {
            items.push(MenuItem::separator());
            for (session, name, icon) in others {
                let weak = weak.clone();
                items.push(
                    MenuItem::new((id, 100 + session), name)
                        .icon(icon)
                        .on_click(move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                            weak.update(cx, |t, cx| t.split_with(project, axis, session, cx))
                                .ok();
                        }),
                );
            }
        }
        MenuItem::submenu(id, label, items).icon(icon)
    }

    /// Items for a tab's menu that put sessions in a pane next to the focused one.
    pub(in crate::workspace) fn tab_split_items(
        &self,
        id: usize,
        cx: &mut Context<Self>,
    ) -> Vec<MenuItem> {
        let Some(project) = self
            .terminals
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.project)
        else {
            return Vec::new();
        };
        let is_current = self.active_session(project).is_some_and(|t| t.id == id);
        if is_current {
            // The session on screen can't be shown next to itself: choose what goes beside it.
            return vec![
                self.split_submenu(
                    "t-split-right",
                    "Split right",
                    Axis::Row,
                    id,
                    "",
                    HugeIcon::PanelRight,
                    cx,
                ),
                self.split_submenu(
                    "t-split-down",
                    "Split down",
                    Axis::Column,
                    id,
                    "",
                    HugeIcon::Minus,
                    cx,
                ),
            ];
        }
        // Another tab: put that very session next to the one on screen.
        let weak = cx.entity().downgrade();
        [
            (
                "t-split-right",
                "Show to the right",
                Axis::Row,
                HugeIcon::PanelRight,
            ),
            ("t-split-down", "Show below", Axis::Column, HugeIcon::Minus),
        ]
        .into_iter()
        .map(|(item, label, axis, icon)| {
            let weak = weak.clone();
            MenuItem::new(item, label).icon(icon).on_click(
                move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                    weak.update(cx, |t, cx| t.split_with(project, axis, id, cx))
                        .ok();
                },
            )
        })
        .collect()
    }
}
