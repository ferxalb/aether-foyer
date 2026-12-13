//! The session header's overflow menu: copy the event log, and delete (saved) or close
//! (temporary) the session. Rarely used actions live here so the header keeps only the
//! session's name, its history state and New session. The menu is rebuilt only when what
//! it offers changes.

use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _, ParentElement as _,
    Styled as _, WeakEntity, div, px,
};

use super::WorkSurface;
use crate::ui::{
    button::{ButtonSize, ButtonVariant, style_button},
    menu::{Menu, MenuItem, MenuState},
    theme::UiTheme,
};
use crate::work::session::SessionId;

/// What the menu offers: the session, whether it is saved, and whether something runs in it.
type Key = Option<(SessionId, bool, bool, bool)>;

pub(super) struct SessionMenu {
    pub state: Entity<MenuState>,
    key: Key,
}

impl SessionMenu {
    pub fn new(cx: &mut Context<WorkSurface>) -> Self {
        Self {
            state: cx.new(|cx| MenuState::new([], cx).width(px(232.))),
            key: None,
        }
    }
}

impl WorkSurface {
    /// Called from `render`: refreshes the items when the shown session or its state changed.
    pub(super) fn sync_session_menu(&mut self, cx: &mut Context<Self>) {
        let key: Key = self
            .context
            .as_ref()
            .and_then(|c| self.current(c.id))
            .filter(|s| !s.steps().is_empty())
            .map(|s| {
                (
                    s.id,
                    s.persistent && self.storage.enabled(),
                    self.has_running(s.id),
                    self.is_archived(s.id),
                )
            });
        if key == self.session_menu.key {
            return;
        }
        self.session_menu.key = key;
        let items = key
            .map(|k| self.session_menu_items(k, cx))
            .unwrap_or_default();
        self.session_menu
            .state
            .update(cx, |menu, cx| menu.set_items(items, cx));
    }

    fn session_menu_items(
        &self,
        (id, saved, running, archived): (SessionId, bool, bool, bool),
        cx: &mut Context<Self>,
    ) -> Vec<MenuItem> {
        let weak = cx.entity().downgrade();
        let copy = {
            let weak = weak.clone();
            MenuItem::new("work-menu-copy-log", "Copy log")
                .description("Event log as JSON Lines")
                .on_click(move |_, _, cx| {
                    if let Some(text) = weak.upgrade().and_then(|w| w.read(cx).export(id)) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                })
        };
        let archive = Self::archive_menu_item(weak.clone(), id, archived, running);
        let remove = MenuItem::new(
            "work-menu-remove",
            if saved {
                "Delete session…"
            } else {
                "Close session"
            },
        )
        .description(match (running, saved) {
            (true, _) => "Stop what is running first",
            (false, true) => "Removes its saved history",
            (false, false) => "It was never saved",
        })
        .disabled(running)
        .on_click(move |_, _, cx| {
            weak.update(cx, |this, cx| {
                if saved {
                    this.request_delete_session(id, cx);
                } else {
                    this.delete_session(id, cx);
                }
            })
            .ok();
        });
        vec![copy, MenuItem::separator(), remove, archive]
    }

    pub(in crate::workspace::root) fn archive_menu_item(
        work: WeakEntity<Self>,
        id: SessionId,
        archived: bool,
        running: bool,
    ) -> MenuItem {
        MenuItem::new(
            "work-menu-archive",
            if archived {
                "Restore from archive"
            } else {
                "Archive session"
            },
        )
        .disabled(running)
        .on_click(move |_, _, cx| {
            work.update(cx, |this, cx| this.toggle_archive(id, cx)).ok();
        })
    }

    /// The "More" trigger; nothing when the session has no steps yet.
    pub(super) fn session_menu_trigger(&self, theme: &UiTheme) -> Option<gpui_kit::Div> {
        self.session_menu.key?;
        let style = theme.clone();
        let menu = Menu::new(&self.session_menu.state, "Session actions")
            .trigger("More")
            .trigger_style_with(move |b| {
                style_button(b, false, ButtonVariant::Ghost, ButtonSize::Sm, &style)
            });
        Some(
            div()
                .debug_selector(|| "work-session-menu".into())
                .flex_none()
                .child(menu),
        )
    }
}
