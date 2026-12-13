//! The split layout of one project's visible sessions. Pure data, no GPUI: a binary tree whose
//! leaves each show one session. A session is shown in at most one pane; sessions that are in
//! no pane keep running and stay reachable from the tab bar.
//!
//! A project without splits has no `Panes` at all, so everything before v0.4 behaves as it did.

use std::{cell::Cell, rc::Rc};

pub const MIN_RATIO: f32 = 0.1;
const STEP: f32 = 0.05;

/// `Row` places panes side by side, `Column` stacks them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    fn axis(self) -> Axis {
        match self {
            Dir::Left | Dir::Right => Axis::Row,
            Dir::Up | Dir::Down => Axis::Column,
        }
    }
}

pub enum Node {
    Leaf {
        pane: usize,
        session: usize,
    },
    Split {
        id: usize,
        axis: Axis,
        /// Share of the first child, between `MIN_RATIO` and `1 - MIN_RATIO`.
        ratio: f32,
        /// Measured by the view while painting; lets pixel resizing become a ratio.
        extent: Rc<Cell<f32>>,
        a: Box<Node>,
        b: Box<Node>,
    },
}

impl Node {
    fn leaves(&self, out: &mut Vec<(usize, usize)>) {
        match self {
            Node::Leaf { pane, session } => out.push((*pane, *session)),
            Node::Split { a, b, .. } => {
                a.leaves(out);
                b.leaves(out);
            }
        }
    }

    fn rects(&self, r: [f32; 4], out: &mut Vec<(usize, [f32; 4])>) {
        match self {
            Node::Leaf { pane, .. } => out.push((*pane, r)),
            Node::Split {
                axis, ratio, a, b, ..
            } => {
                let [x, y, w, h] = r;
                match axis {
                    Axis::Row => {
                        a.rects([x, y, w * ratio, h], out);
                        b.rects([x + w * ratio, y, w * (1. - ratio), h], out);
                    }
                    Axis::Column => {
                        a.rects([x, y, w, h * ratio], out);
                        b.rects([x, y + h * ratio, w, h * (1. - ratio)], out);
                    }
                }
            }
        }
    }

    fn contains_pane(&self, pane: usize) -> bool {
        match self {
            Node::Leaf { pane: p, .. } => *p == pane,
            Node::Split { a, b, .. } => a.contains_pane(pane) || b.contains_pane(pane),
        }
    }

    fn map_leaf(&mut self, pane: usize, f: &mut impl FnMut(&mut usize)) {
        match self {
            Node::Leaf { pane: p, session } if *p == pane => f(session),
            Node::Leaf { .. } => {}
            Node::Split { a, b, .. } => {
                a.map_leaf(pane, f);
                b.map_leaf(pane, f);
            }
        }
    }

    fn split_leaf(self, pane: usize, split: &mut impl FnMut(Node) -> Node) -> Node {
        match self {
            Node::Leaf { pane: p, .. } if p == pane => split(self),
            leaf @ Node::Leaf { .. } => leaf,
            Node::Split {
                id,
                axis,
                ratio,
                extent,
                a,
                b,
            } => Node::Split {
                id,
                axis,
                ratio,
                extent,
                a: Box::new(a.split_leaf(pane, split)),
                b: Box::new(b.split_leaf(pane, split)),
            },
        }
    }

    /// The node without `session`; a split that loses a child is replaced by the other one.
    fn without(self, session: usize) -> Option<Node> {
        match self {
            Node::Leaf { session: s, .. } if s == session => None,
            leaf @ Node::Leaf { .. } => Some(leaf),
            Node::Split {
                id,
                axis,
                ratio,
                extent,
                a,
                b,
            } => match (a.without(session), b.without(session)) {
                (Some(a), Some(b)) => Some(Node::Split {
                    id,
                    axis,
                    ratio,
                    extent,
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (one, other) => one.or(other),
            },
        }
    }

    fn set_ratio(&mut self, split: usize, value: f32) -> bool {
        match self {
            Node::Leaf { .. } => false,
            Node::Split {
                id, ratio, a, b, ..
            } => {
                if *id == split {
                    *ratio = value.clamp(MIN_RATIO, 1. - MIN_RATIO);
                    true
                } else {
                    a.set_ratio(split, value) || b.set_ratio(split, value)
                }
            }
        }
    }

    /// Nudges the deepest split on the path to `pane` that runs along `axis`.
    fn nudge(&mut self, pane: usize, axis: Axis, delta: f32) -> bool {
        let Node::Split {
            axis: own,
            ratio,
            a,
            b,
            ..
        } = self
        else {
            return false;
        };
        let inner = if a.contains_pane(pane) {
            a.nudge(pane, axis, delta)
        } else if b.contains_pane(pane) {
            b.nudge(pane, axis, delta)
        } else {
            return false;
        };
        if inner {
            return true;
        }
        if *own == axis {
            *ratio = (*ratio + delta).clamp(MIN_RATIO, 1. - MIN_RATIO);
            return true;
        }
        false
    }
}

pub struct Panes {
    pub root: Node,
    /// The pane that has the keyboard.
    pub focus: usize,
    /// Only the focused pane is shown, using all the room.
    pub zoomed: bool,
    next_pane: usize,
    next_split: usize,
}

impl Panes {
    pub fn single(session: usize) -> Self {
        Self {
            root: Node::Leaf { pane: 0, session },
            focus: 0,
            zoomed: false,
            next_pane: 1,
            next_split: 0,
        }
    }

    pub fn leaves(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        self.root.leaves(&mut out);
        out
    }

    pub fn len(&self) -> usize {
        self.leaves().len()
    }

    pub fn sessions(&self) -> Vec<usize> {
        self.leaves().into_iter().map(|(_, s)| s).collect()
    }

    pub fn pane_of(&self, session: usize) -> Option<usize> {
        self.leaves()
            .into_iter()
            .find(|(_, s)| *s == session)
            .map(|(p, _)| p)
    }

    pub fn session_of(&self, pane: usize) -> Option<usize> {
        self.leaves()
            .into_iter()
            .find(|(p, _)| *p == pane)
            .map(|(_, s)| s)
    }

    pub fn focused_session(&self) -> usize {
        self.session_of(self.focus)
            .expect("the focused pane always exists")
    }

    pub fn focus_pane(&mut self, pane: usize) -> bool {
        if self.root.contains_pane(pane) {
            self.focus = pane;
            true
        } else {
            false
        }
    }

    /// Splits the focused pane; the new pane (second, focused) shows `session`, which must not
    /// already be in the layout.
    pub fn split(&mut self, axis: Axis, session: usize) {
        debug_assert!(self.pane_of(session).is_none());
        let (new_pane, id) = (self.next_pane, self.next_split);
        self.next_pane += 1;
        self.next_split += 1;
        let root = std::mem::replace(
            &mut self.root,
            Node::Leaf {
                pane: 0,
                session: 0,
            },
        );
        self.root = root.split_leaf(self.focus, &mut |leaf| Node::Split {
            id,
            axis,
            ratio: 0.5,
            extent: Rc::new(Cell::new(0.)),
            a: Box::new(leaf),
            b: Box::new(Node::Leaf {
                pane: new_pane,
                session,
            }),
        });
        self.focus = new_pane;
        self.zoomed = false;
    }

    /// Takes `session` out of the layout (it keeps running elsewhere). Returns false, changing
    /// nothing, when it is the only pane or not shown. Focus moves to the neighbor in order.
    pub fn remove_session(&mut self, session: usize) -> bool {
        let before = self.leaves();
        let Some(at) = before.iter().position(|(_, s)| *s == session) else {
            return false;
        };
        if before.len() < 2 {
            return false;
        }
        let was_focused = before[at].0 == self.focus;
        let root = std::mem::replace(
            &mut self.root,
            Node::Leaf {
                pane: 0,
                session: 0,
            },
        );
        self.root = root.without(session).expect("another pane remains");
        if was_focused {
            let after = self.leaves();
            self.focus = after[at.saturating_sub(1).min(after.len() - 1)].0;
        }
        if self.len() == 1 {
            self.zoomed = false;
        }
        true
    }

    /// Shows `session` in `pane`, replacing what it showed (which keeps running, unseen).
    pub fn set_session(&mut self, pane: usize, session: usize) {
        self.root.map_leaf(pane, &mut |s| *s = session);
    }

    /// Exchanges what two panes show. Nothing is restarted: the sessions simply change place.
    pub fn swap(&mut self, a: usize, b: usize) {
        let (Some(sa), Some(sb)) = (self.session_of(a), self.session_of(b)) else {
            return;
        };
        self.set_session(a, sb);
        self.set_session(b, sa);
    }

    pub fn toggle_zoom(&mut self) {
        self.zoomed = !self.zoomed && self.len() > 1;
    }

    pub fn set_ratio(&mut self, split: usize, ratio: f32) {
        self.root.set_ratio(split, ratio);
    }

    /// Moves the nearest divider around the focused pane one step toward `dir`.
    pub fn resize(&mut self, dir: Dir) -> bool {
        let delta = if matches!(dir, Dir::Left | Dir::Up) {
            -STEP
        } else {
            STEP
        };
        self.root.nudge(self.focus, dir.axis(), delta)
    }

    /// The previous or next pane in reading order, wrapping.
    pub fn cycle(&self, step: isize) -> usize {
        let leaves = self.leaves();
        let at = leaves
            .iter()
            .position(|(p, _)| *p == self.focus)
            .unwrap_or(0);
        leaves[(at as isize + step).rem_euclid(leaves.len() as isize) as usize].0
    }

    /// The pane next to the focused one in `dir`: among panes that touch its edge and overlap it,
    /// the one that overlaps most.
    pub fn neighbor(&self, dir: Dir) -> Option<usize> {
        const EPS: f32 = 0.001;
        let mut rects = Vec::new();
        self.root.rects([0., 0., 1., 1.], &mut rects);
        let me = rects.iter().find(|(p, _)| *p == self.focus)?.1;
        let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| (a1.min(b1) - a0.max(b0)).max(0.);
        rects
            .iter()
            .filter(|(p, _)| *p != self.focus)
            .filter_map(|(p, r)| {
                let touching = match dir {
                    Dir::Left => (r[0] + r[2] - me[0]).abs() < EPS,
                    Dir::Right => (me[0] + me[2] - r[0]).abs() < EPS,
                    Dir::Up => (r[1] + r[3] - me[1]).abs() < EPS,
                    Dir::Down => (me[1] + me[3] - r[1]).abs() < EPS,
                };
                let shared = match dir.axis() {
                    Axis::Row => overlap(me[1], me[1] + me[3], r[1], r[1] + r[3]),
                    Axis::Column => overlap(me[0], me[0] + me[2], r[0], r[0] + r[2]),
                };
                (touching && shared > EPS).then_some((*p, shared))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(p, _)| p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three panes: session 1 on the left, 2 top right, 3 bottom right.
    fn three() -> Panes {
        let mut p = Panes::single(1);
        p.split(Axis::Row, 2);
        p.split(Axis::Column, 3);
        p
    }

    #[test]
    fn splitting_adds_a_focused_pane_after_the_current_one() {
        let p = three();
        assert_eq!(p.sessions(), [1, 2, 3]);
        assert_eq!(p.focused_session(), 3);
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn neighbors_follow_the_geometry_not_the_order() {
        let mut p = three();
        let pane = |p: &Panes, s| p.pane_of(s).unwrap();
        assert_eq!(p.neighbor(Dir::Up), Some(pane(&p, 2)));
        assert_eq!(p.neighbor(Dir::Left), Some(pane(&p, 1)));
        assert_eq!(p.neighbor(Dir::Down), None);
        assert_eq!(p.neighbor(Dir::Right), None);
        p.focus_pane(pane(&p, 1));
        // Both right-hand panes touch it; the one that overlaps more (equal here) wins stably.
        assert!(matches!(p.neighbor(Dir::Right), Some(x) if x == pane(&p, 2) || x == pane(&p, 3)));
        assert_eq!(p.neighbor(Dir::Left), None);
        // A narrower overlap loses.
        p.set_ratio(1, 0.8);
        assert_eq!(p.neighbor(Dir::Right), Some(pane(&p, 2)));
    }

    #[test]
    fn swapping_exchanges_sessions_and_keeps_every_one() {
        let mut p = three();
        let (a, b) = (p.pane_of(1).unwrap(), p.pane_of(3).unwrap());
        p.swap(a, b);
        assert_eq!(p.session_of(a), Some(3));
        assert_eq!(p.session_of(b), Some(1));
        let mut all = p.sessions();
        all.sort();
        assert_eq!(all, [1, 2, 3]);
    }

    #[test]
    fn removing_a_session_collapses_its_split_and_moves_focus() {
        let mut p = three();
        assert!(p.remove_session(3));
        assert_eq!(p.sessions(), [1, 2]);
        assert_eq!(p.focused_session(), 2);
        assert!(p.remove_session(2));
        assert_eq!(p.sessions(), [1]);
        assert!(!p.remove_session(1), "the last pane stays");
        assert!(!p.remove_session(9));
    }

    #[test]
    fn removing_an_unfocused_session_keeps_focus() {
        let mut p = three();
        assert!(p.remove_session(1));
        assert_eq!(p.focused_session(), 3);
    }

    #[test]
    fn resizing_moves_the_nearest_divider_along_the_axis() {
        let mut p = three();
        // Focus is bottom-right: Up/Down moves the horizontal divider (split 1), Left/Right the vertical one (split 0).
        assert!(p.resize(Dir::Up));
        let Node::Split { ratio, b, .. } = &p.root else {
            panic!()
        };
        assert_eq!(*ratio, 0.5, "the outer vertical divider is untouched");
        let Node::Split { ratio, .. } = &**b else {
            panic!()
        };
        assert!((*ratio - 0.45).abs() < 1e-6);
        assert!(p.resize(Dir::Left));
        let Node::Split { ratio, .. } = &p.root else {
            panic!()
        };
        assert!((*ratio - 0.45).abs() < 1e-6);
        for _ in 0..50 {
            p.resize(Dir::Left);
        }
        let Node::Split { ratio, .. } = &p.root else {
            panic!()
        };
        assert_eq!(*ratio, MIN_RATIO);
        let mut single = Panes::single(1);
        assert!(!single.resize(Dir::Left));
    }

    #[test]
    fn zoom_needs_a_split_and_ends_when_one_pane_is_left() {
        let mut p = Panes::single(1);
        p.toggle_zoom();
        assert!(!p.zoomed);
        p.split(Axis::Row, 2);
        p.toggle_zoom();
        assert!(p.zoomed);
        p.remove_session(1);
        assert!(!p.zoomed);
    }

    #[test]
    fn cycling_wraps_in_order() {
        let mut p = three();
        let first = p.pane_of(1).unwrap();
        assert_eq!(p.cycle(1), first);
        p.focus_pane(first);
        assert_eq!(p.cycle(-1), p.pane_of(3).unwrap());
    }

    #[test]
    fn a_background_session_can_replace_what_a_pane_shows() {
        let mut p = three();
        let pane = p.focus;
        p.set_session(pane, 9);
        assert_eq!(p.sessions(), [1, 2, 9]);
        assert_eq!(p.pane_of(3), None);
    }
}

impl Panes {
    /// Persist session indices, never runtime process identifiers or measured geometry.
    pub fn snapshot(&self, sessions: &[usize]) -> serde_json::Value {
        fn node(n: &Node, sessions: &[usize]) -> serde_json::Value {
            match n {
                Node::Leaf { session, .. } => {
                    serde_json::json!({"tab": sessions.iter().position(|s| s == session)})
                }
                Node::Split {
                    axis, ratio, a, b, ..
                } => serde_json::json!({
                    "axis": if *axis == Axis::Row { "row" } else { "column" },
                    "ratio": ratio, "a": node(a, sessions), "b": node(b, sessions),
                }),
            }
        }
        serde_json::json!({"root": node(&self.root, sessions),
            "focus": sessions.iter().position(|s| *s == self.focused_session()), "zoomed": self.zoomed})
    }

    pub fn restore(value: &serde_json::Value, sessions: &[Option<usize>]) -> Option<Self> {
        fn node(
            v: &serde_json::Value,
            sessions: &[Option<usize>],
            p: &mut usize,
            s: &mut usize,
            seen: &mut Vec<usize>,
            depth: usize,
        ) -> Option<Node> {
            if depth > 64 {
                return None;
            }
            if let Some(index) = v["tab"].as_u64() {
                let session = sessions
                    .get(usize::try_from(index).ok()?)
                    .copied()
                    .flatten()?;
                if seen.contains(&session) {
                    return None;
                }
                seen.push(session);
                let pane = *p;
                *p += 1;
                return Some(Node::Leaf { pane, session });
            }
            let axis = match v["axis"].as_str()? {
                "row" => Axis::Row,
                "column" => Axis::Column,
                _ => return None,
            };
            let a = node(&v["a"], sessions, p, s, seen, depth + 1);
            let b = node(&v["b"], sessions, p, s, seen, depth + 1);
            match (a, b) {
                (Some(a), Some(b)) => {
                    let id = *s;
                    *s += 1;
                    Some(Node::Split {
                        id,
                        axis,
                        ratio: (v["ratio"].as_f64().unwrap_or(0.5) as f32)
                            .clamp(MIN_RATIO, 1. - MIN_RATIO),
                        extent: Rc::new(Cell::new(0.)),
                        a: Box::new(a),
                        b: Box::new(b),
                    })
                }
                (a, b) => a.or(b),
            }
        }
        let (mut next_pane, mut next_split) = (0, 0);
        let root = node(
            &value["root"],
            sessions,
            &mut next_pane,
            &mut next_split,
            &mut Vec::new(),
            0,
        )?;
        let mut result = Self {
            root,
            focus: 0,
            zoomed: false,
            next_pane,
            next_split,
        };
        result.focus = value["focus"]
            .as_u64()
            .and_then(|i| sessions.get(i as usize))
            .copied()
            .flatten()
            .and_then(|s| result.pane_of(s))
            .unwrap_or_else(|| result.leaves()[0].0);
        result.zoomed = result.len() > 1 && value["zoomed"].as_bool().unwrap_or(false);
        Some(result)
    }
}

#[cfg(test)]
mod persistence_tests {
    use super::*;

    #[test]
    fn layout_round_trip_remaps_sessions_and_preserves_geometry_and_focus() {
        let mut original = Panes::single(10);
        original.split(Axis::Row, 20);
        original.set_ratio(0, 0.3);
        original.split(Axis::Column, 30);
        original.toggle_zoom();
        let saved = original.snapshot(&[10, 20, 30, 40]);
        let mut restored =
            Panes::restore(&saved, &[Some(101), Some(102), Some(103), Some(104)]).unwrap();
        assert_eq!(restored.sessions(), [101, 102, 103]);
        assert_eq!(restored.focused_session(), 103);
        assert!(restored.zoomed);
        assert_eq!(restored.snapshot(&[101, 102, 103, 104]), saved);
        restored.split(Axis::Row, 104);
        let mut panes: Vec<_> = restored.leaves().iter().map(|(p, _)| *p).collect();
        panes.sort();
        panes.dedup();
        assert_eq!(panes.len(), 4);
    }

    #[test]
    fn failed_sessions_collapse_splits_and_invalid_data_does_not_panic() {
        let mut original = Panes::single(10);
        original.split(Axis::Row, 20);
        let saved = original.snapshot(&[10, 20]);
        let restored = Panes::restore(&saved, &[Some(101), None]).unwrap();
        assert_eq!(restored.sessions(), [101]);
        assert_eq!(restored.focused_session(), 101);
        assert!(!restored.zoomed);
        assert!(Panes::restore(&saved, &[None, None]).is_none());
        assert!(Panes::restore(&serde_json::json!({"root": {"tab": 999}}), &[]).is_none());
        let duplicate =
            serde_json::json!({"root": {"axis": "row", "a": {"tab": 0}, "b": {"tab": 0}}});
        assert_eq!(
            Panes::restore(&duplicate, &[Some(1)]).unwrap().sessions(),
            [1]
        );
    }
}
