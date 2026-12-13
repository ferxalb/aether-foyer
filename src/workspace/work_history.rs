//! Work history in the command palette: every session of the selected project (the sidebar
//! lists only the most recent), and starting a temporary session.

use super::*;
use crate::work::SessionStatus;
use crate::work::session::SessionId;

impl Workspace {
    pub(super) fn palette_history_items(&self, cx: &App) -> Vec<CommandItem> {
        let Some(project) = self.selected else {
            return Vec::new();
        };
        let mut items = vec![
            CommandItem::new("work:temporary", "New temporary work session")
                .group("Sessions")
                .icon(HugeIcon::Plus)
                .keywords(["work", "private", "unsaved", "incognito"]),
        ];
        let work = self.work.read(cx);
        let active = work
            .listed(project)
            .into_iter()
            .map(|entry| (entry, "Work history"));
        let archived = work
            .listed_archived(project)
            .into_iter()
            .map(|entry| (entry, "Archived sessions"));
        for ((id, title, status), group) in active.chain(archived) {
            let label = match status {
                SessionStatus::Running => format!("{title}  ·  running"),
                SessionStatus::Failed => format!("{title}  ·  failed"),
                SessionStatus::Interrupted => format!("{title}  ·  interrupted"),
                _ => title,
            };
            items.push(
                CommandItem::new(format!("work:open:{}", id.hex()), label)
                    .group(group)
                    .icon(HugeIcon::SquareTerminal)
                    .keywords(["work", "session", "history", group]),
            );
        }
        items
    }

    /// Handles palette values from [`Self::palette_history_items`]; false if not one of them.
    pub(super) fn run_history_command(&mut self, value: &str, cx: &mut Context<Self>) -> bool {
        let Some(project) = self.selected else {
            return false;
        };
        if value == "work:temporary" {
            self.settings = None;
            self.work
                .update(cx, |work, cx| work.new_session(project, true, cx));
        } else if let Some(id) = value.strip_prefix("work:open:").and_then(SessionId::parse) {
            self.settings = None;
            self.usage.open = false;
            self.work
                .update(cx, |work, cx| work.select(project, id, cx));
        } else {
            return false;
        }
        self.focus_terminal = true;
        cx.notify();
        true
    }
}
