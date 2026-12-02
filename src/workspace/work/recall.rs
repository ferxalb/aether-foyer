//! Recalling earlier input with Up and Down, as in a shell. Shell mode recalls commands and
//! Instruct mode recalls instructions, from all of the project's sessions (restored ones
//! included), newest first, without repeats. Up starts browsing only from an empty composer,
//! so it never replaces text being written; Down past the newest entry restores what was there.
//! A recalled line is only placed in the composer: nothing runs until Enter.

use gpui_kit::{Context, Window};

use super::WorkSurface;
use crate::work::composer::Mode;
use crate::work::session::StepKind;

pub(super) struct Recall {
    entries: Vec<String>,
    index: usize,
    /// What the composer held before browsing started.
    draft: String,
    /// The entry on screen; any other text means the user edited it and browsing ends.
    shown: String,
}

impl WorkSurface {
    /// Earlier inputs of the current project for the current mode, newest first.
    pub(super) fn recall_entries(&self) -> Vec<String> {
        let Some(project) = self.context.as_ref().map(|c| c.id) else {
            return Vec::new();
        };
        let mut steps: Vec<(u64, &str)> = self
            .sessions
            .iter()
            .filter(|s| self.owner(s) == Some(project))
            .flat_map(|s| s.steps())
            .filter(|step| step.agent_origin().is_none())
            .filter(|step| {
                matches!(
                    (&step.kind, self.mode),
                    (StepKind::Command { .. }, Mode::Shell)
                        | (
                            StepKind::Instruction { .. } | StepKind::Turn(_),
                            Mode::Instruct
                        )
                )
            })
            .map(|step| (step.started_ms, step.text()))
            .collect();
        steps.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let mut seen = std::collections::HashSet::new();
        steps
            .into_iter()
            .filter(|(_, text)| seen.insert(*text))
            .map(|(_, text)| text.to_string())
            .collect()
    }

    /// Up: the next older entry. Returns false when the key should do its usual job.
    pub(super) fn recall_older(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.composer.read(cx).value().to_string();
        let next = match &self.recall {
            Some(r) if r.shown == text => r.index + 1,
            _ if text.is_empty() => {
                let entries = self.recall_entries();
                if entries.is_empty() {
                    return false;
                }
                self.recall = Some(Recall {
                    entries,
                    index: 0,
                    draft: text,
                    shown: String::new(),
                });
                0
            }
            _ => return false,
        };
        let Some(entry) = self
            .recall
            .as_ref()
            .and_then(|r| r.entries.get(next))
            .cloned()
        else {
            return true; // At the oldest entry: stay there.
        };
        self.show_recalled(next, entry, window, cx);
        true
    }

    /// Down: the next newer entry, then back to the draft.
    pub(super) fn recall_newer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.composer.read(cx).value().to_string();
        let Some(recall) = self.recall.as_ref().filter(|r| r.shown == text) else {
            return false;
        };
        if recall.index == 0 {
            let draft = recall.draft.clone();
            self.recall = None;
            self.composer
                .update(cx, |input, cx| input.set_value(draft, window, cx));
            return true;
        }
        let index = recall.index - 1;
        let entry = recall.entries[index].clone();
        self.show_recalled(index, entry, window, cx);
        true
    }

    fn show_recalled(
        &mut self,
        index: usize,
        entry: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(recall) = &mut self.recall {
            recall.index = index;
            recall.shown = entry.clone();
        }
        self.composer
            .update(cx, |input, cx| input.set_value(entry, window, cx));
        cx.notify();
    }

    /// Typing over a recalled line makes it the user's own text again.
    pub(super) fn composer_edited(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value();
        if self
            .recall
            .as_ref()
            .is_some_and(|r| r.shown != text.as_ref())
        {
            self.recall = None;
        }
    }
}
