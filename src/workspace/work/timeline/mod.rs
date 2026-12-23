//! The virtualized work timeline: derived presentation state for one session, kept beside the
//! session (which stays the only authority). It reads each session record once, re-derives the
//! rows of only the steps those records touched, and tells GPUI's `list` exactly which items were
//! inserted, removed or changed height. The list materializes only visible rows plus overdraw,
//! keeps its scroll anchor when rows above or inside the viewport change, and follows the end
//! only while the reader is already there.

use std::collections::{BTreeSet, HashMap, HashSet};

use gpui_kit::{FollowMode, ListAlignment, ListState, SharedString, px};

use super::frame_stats::{self, Counter};
use crate::work::WorkSession;
use crate::work::event::StepId;
use crate::work::session::SessionId;

pub(super) mod render;
pub(super) mod rows;
#[cfg(test)]
mod tests;

pub(super) use rows::{Row, RowKey};

/// Pixels materialized beyond the viewport, above and below.
const OVERDRAW: f32 = 600.;
/// Sessions whose presentation is kept while not on screen (scroll position included).
const KEPT: usize = 8;

/// A step's place in the session and in the row list.
#[derive(Clone, Copy)]
struct Span {
    step: StepId,
    /// Index in `WorkSession::steps` (steps are only ever appended).
    ix: usize,
    rows: usize,
}

pub(super) struct Timeline {
    pub list: ListState,
    pub rows: Vec<Row>,
    spans: Vec<Span>,
    /// Step id → index in `spans`.
    index: HashMap<StepId, usize>,
    docs: HashMap<StepId, rows::Docs>,
    /// Records already read.
    seen: usize,
    /// Steps to derive again although no record touched them (expanded or collapsed).
    pending: BTreeSet<StepId>,
    /// Activity groups the reader opened: (turn step, first call).
    open_groups: HashSet<(StepId, u32)>,
    /// Text scale and font families the rows were measured with.
    measured_with: Option<(u32, SharedString, SharedString)>,
    used: u64,
}

impl Timeline {
    fn new() -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(OVERDRAW));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            list,
            rows: Vec::new(),
            spans: Vec::new(),
            index: HashMap::new(),
            docs: HashMap::new(),
            seen: 0,
            pending: BTreeSet::new(),
            open_groups: HashSet::new(),
            measured_with: None,
            used: 0,
        }
    }

    /// The step's index in the session, for O(1) lookups while drawing rows.
    pub fn step_ix(&self, step: StepId) -> Option<usize> {
        self.index.get(&step).map(|&i| self.spans[i].ix)
    }

    pub fn doc(&self, step: StepId, request: u32, item: u32) -> Option<&crate::work::markdown::Doc> {
        self.docs.get(&step)?.get(&(request, item))
    }

    /// Rows changed height for a reason outside the rows (text scale, fonts): measure again,
    /// keeping the reader's place.
    pub fn measured_with(&mut self, key: (u32, SharedString, SharedString)) {
        if self.measured_with.as_ref().is_some_and(|k| *k != key) {
            self.list.remeasure();
        }
        self.measured_with = Some(key);
    }

    /// Brings the rows up to the session's records.
    pub fn sync(&mut self, session: &WorkSession, expanded: &HashSet<(SessionId, StepId)>) {
        let records = session.records();
        if self.seen > records.len() {
            *self = Self::new();
        }
        let mut dirty = std::mem::take(&mut self.pending);
        frame_stats::add(Counter::RecordsRead, (records.len() - self.seen) as u64);
        dirty.extend(records[self.seen..].iter().map(|r| r.event.step()));
        if self.seen == 0 && self.spans.is_empty() {
            // First look (also a restored session): every step once.
            dirty.extend(session.steps().iter().map(|s| s.id));
        }
        self.seen = records.len();
        // Steps in session order; an agent's command is drawn inside its turn's call row.
        let mut order: Vec<(usize, StepId)> = Vec::new();
        for id in dirty {
            let Some(ix) = self.locate(session, id) else { continue };
            let target = match session.steps()[ix].agent_origin() {
                Some((turn, _)) => match self.locate(session, turn) {
                    Some(t) => (t, turn),
                    None => continue,
                },
                None => (ix, id),
            };
            order.push(target);
        }
        order.sort_unstable();
        order.dedup();
        for (ix, id) in order {
            self.derive(session, ix, id, expanded.contains(&(session.id, id)));
        }
    }

    pub fn invalidate(&mut self, step: StepId) {
        self.pending.insert(step);
    }

    pub fn group_open(&self, step: StepId, first: u32) -> bool {
        self.open_groups.contains(&(step, first))
    }

    /// Opens or folds an activity group; only its turn is derived again.
    pub fn toggle_group(&mut self, step: StepId, first: u32) {
        if !self.open_groups.remove(&(step, first)) {
            self.open_groups.insert((step, first));
        }
        self.invalidate(step);
    }

    fn locate(&self, session: &WorkSession, step: StepId) -> Option<usize> {
        self.step_ix(step).or_else(|| session.steps().iter().rposition(|s| s.id == step))
    }

    fn derive(&mut self, session: &WorkSession, ix: usize, id: StepId, expanded: bool) {
        let step = &session.steps()[ix];
        let new = match step.turn() {
            Some(turn) => {
                let docs = self.docs.entry(id).or_default();
                let open = self.open_groups.iter().filter(|(s, _)| *s == id).map(|(_, c)| *c).collect();
                rows::turn_rows(id, turn, docs, &open, |command| {
                    session.step(command).map_or(0, |c| (c.output.len() + c.output.dropped()) as u64)
                })
            }
            None => rows::command_rows(step, expanded),
        };
        frame_stats::add(Counter::RowsDerived, new.len() as u64);
        match self.index.get(&id).copied() {
            Some(p) => {
                let start = self.rows.len() - self.spans[p..].iter().map(|s| s.rows).sum::<usize>();
                let old = self.spans[p].rows;
                self.spans[p].rows = new.len();
                self.replace(start, old, new);
            }
            None => {
                let p = self.spans.partition_point(|s| s.ix < ix);
                let start = self.spans[..p].iter().map(|s| s.rows).sum::<usize>();
                self.spans.insert(p, Span { step: id, ix, rows: new.len() });
                if p + 1 < self.spans.len() {
                    self.index = self.spans.iter().enumerate().map(|(i, s)| (s.step, i)).collect();
                } else {
                    self.index.insert(id, p);
                }
                self.list.splice(start..start, new.len());
                self.rows.splice(start..start, new);
            }
        }
    }

    /// Replaces `old` rows at `start` with `new`, telling the list only what really changed.
    fn replace(&mut self, start: usize, old: usize, new: Vec<Row>) {
        let before = &self.rows[start..start + old];
        let prefix = before.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let room = old.min(new.len()) - prefix;
        let suffix = before.iter().rev().zip(new.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
        let (old_mid, new_mid) = (old - prefix - suffix, new.len() - prefix - suffix);
        let at = start + prefix;
        let same_keys = old_mid == new_mid
            && before[prefix..prefix + old_mid].iter().zip(&new[prefix..prefix + new_mid]).all(|(a, b)| a.key == b.key);
        if same_keys {
            if old_mid > 0 {
                self.list.remeasure_items(at..at + old_mid);
            }
        } else {
            self.list.splice(at..at + old_mid, new_mid);
        }
        self.rows.splice(start..start + old, new);
    }
}

/// The presentation of the sessions recently on screen.
#[derive(Default)]
pub(super) struct Timelines {
    kept: HashMap<SessionId, Timeline>,
    clock: u64,
}

impl Timelines {
    /// The session's timeline, created on first use. The least recently shown is dropped once
    /// more than [`KEPT`] are kept.
    pub fn get(&mut self, session: SessionId) -> &mut Timeline {
        self.clock += 1;
        if !self.kept.contains_key(&session) && self.kept.len() >= KEPT {
            let oldest = self.kept.iter().min_by_key(|(_, t)| t.used).map(|(id, _)| *id);
            oldest.map(|id| self.kept.remove(&id));
        }
        let timeline = self.kept.entry(session).or_insert_with(Timeline::new);
        timeline.used = self.clock;
        timeline
    }

    pub fn peek(&self, session: SessionId) -> Option<&Timeline> {
        self.kept.get(&session)
    }

    pub fn invalidate(&mut self, session: SessionId, step: StepId) {
        if let Some(t) = self.kept.get_mut(&session) {
            t.invalidate(step);
        }
    }

    pub fn forget(&mut self, session: SessionId) {
        self.kept.remove(&session);
    }

    /// Scrolls to the newest row and follows new output again.
    pub fn follow(&mut self, session: SessionId) {
        if let Some(t) = self.kept.get(&session) {
            t.list.set_follow_mode(FollowMode::Tail);
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.kept.len()
    }
}
