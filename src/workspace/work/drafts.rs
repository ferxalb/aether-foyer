//! Unsent composer text, per project. The composer is one input for the whole window; without
//! this, text typed for one project would still be there after switching to another, where
//! Enter would run it in a different folder. Switching projects keeps each project's draft and
//! shows the new project's own; nothing is ever submitted by switching. Drafts live in memory
//! only (they are not saved, so temporary work leaves nothing on disk).

use std::collections::HashMap;

use gpui_kit::{Context, Window};

use super::WorkSurface;

#[derive(Default)]
pub(super) struct Drafts {
    /// The project whose text the composer holds.
    owner: Option<usize>,
    saved: HashMap<usize, String>,
}

impl WorkSurface {
    /// Called while rendering: if the project on screen changed, swap the composer's text.
    pub(super) fn sync_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.context.as_ref().map(|c| c.id) else {
            return;
        };
        if self.drafts.owner == Some(project) {
            return;
        }
        let text = self.composer.read(cx).value().to_string();
        if let Some(previous) = self.drafts.owner {
            if text.is_empty() {
                self.drafts.saved.remove(&previous);
            } else {
                self.drafts.saved.insert(previous, text);
            }
        }
        self.drafts.owner = Some(project);
        let next = self.drafts.saved.remove(&project).unwrap_or_default();
        self.composer
            .update(cx, |input, cx| input.set_value(next, window, cx));
    }

    /// A removed project's draft goes with it.
    pub(super) fn forget_draft(&mut self, project: usize) {
        self.drafts.saved.remove(&project);
    }
}
