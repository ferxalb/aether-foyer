//! Which earlier turns a request carries, and which replayed thinking blocks stay valid.
//!
//! When a session no longer fits the context budget, whole oldest turns are left out, in
//! blocks of [`DROP_BLOCK`] turns. Leaving turns out changes the start of the conversation the
//! provider sees, which cools its prompt cache and invalidates every thinking block produced
//! before the change: the provider binds each thinking block to the exact conversation before
//! it (system prompt, tools and every earlier message, thinking excluded) and refuses a replay
//! whose conversation changed. Dropping in blocks makes that happen once per block instead of
//! on almost every turn.
//!
//! A thinking block is replayed only if the request that produced it used the same window as
//! the request being built; otherwise it is stripped (its message's text and tool calls stay).
//! The window of every past request is recomputed here from the recorded turns, so a restored
//! session projects exactly as the live one did and nothing new is stored. Windows only grow
//! as the conversation grows, so the stripped blocks are always the oldest ones (a leading
//! run), which the provider accepts.
//!
//! A block that would leave out more turns than there are falls back to leaving out only what
//! is needed: in that regime (turns as large as a quarter of the budget) the window still never
//! shrinks, but it can move on every turn.

/// Earlier turns are left out this many at a time.
pub const DROP_BLOCK: usize = 4;
/// Estimated tokens of the note saying how many turns are left out.
const NOTE: u64 = 64;

/// Estimated tokens of one turn's messages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sizes {
    /// The opening user message: notice, repository instructions and the user's text.
    pub opening: u64,
    /// Each answered request, in order: its number, and its assistant message plus results.
    pub requests: Vec<(u32, u64)>,
}

impl Sizes {
    /// The turn as sent with request `before` (`None`: everything recorded so far).
    fn upto(&self, before: Option<u32>) -> u64 {
        let answered = self
            .requests
            .iter()
            .filter(|(request, _)| before.is_none_or(|b| *request < b))
            .map(|(_, size)| size);
        self.opening + answered.sum::<u64>()
    }
}

/// The turns of a session (the last one is the current turn) under a budget.
pub struct Window<'a> {
    turns: &'a [Sizes],
    /// `prefix[i]`: the estimate of turns `..i` as fully answered.
    prefix: Vec<u64>,
    fixed: u64,
    budget: u64,
    /// Extra estimated tokens carried by the omission note when turns are left out (the
    /// retained facts of `retention.rs`).
    reserve: u64,
}

impl<'a> Window<'a> {
    /// `fixed`: the estimate of the system prompt and tool definitions.
    pub fn new(turns: &'a [Sizes], fixed: u64, budget: u64) -> Self {
        let mut prefix = Vec::with_capacity(turns.len() + 1);
        prefix.push(0);
        for t in turns {
            prefix.push(prefix[prefix.len() - 1] + t.upto(None));
        }
        Self {
            turns,
            prefix,
            fixed,
            budget,
            reserve: 0,
        }
    }

    /// The omission note also carries up to `tokens` estimated tokens of retained facts.
    pub fn with_reserve(mut self, tokens: u64) -> Self {
        self.reserve = tokens;
        self
    }

    /// How many earlier turns the request of turn `k` sent before request `before` left
    /// out (`None`: the request turn `k` sends next). `None` when turn `k` does not fit even
    /// alone. Never decreases from one request of a session to the next.
    pub fn skip(&self, k: usize, before: Option<u32>) -> Option<usize> {
        let current = self.turns[k].upto(before);
        // Leaving out `s` turns keeps `prefix[k] - prefix[s]`; the note is added once `s > 0`.
        let fits = |s: usize| {
            let note = if s > 0 { NOTE + self.reserve } else { 0 };
            self.fixed + (self.prefix[k] - self.prefix[s]) + current + note <= self.budget
        };
        // Beyond the note's step the estimate only shrinks as `s` grows, so search.
        let need = if fits(0) {
            Some(0)
        } else {
            // Smallest `s` in `1..=k` that fits (`k + 1`: none does).
            let (mut lo, mut hi) = (1, k + 1);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if fits(mid) {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            (lo <= k).then_some(lo)
        };
        need.map(|s| {
            let block = s.div_ceil(DROP_BLOCK) * DROP_BLOCK;
            if block <= k { block } else { s }
        })
    }

    /// The estimate of turn `k`'s next request with every earlier turn left out.
    pub fn alone(&self, k: usize) -> u64 {
        let note = if k > 0 { NOTE + self.reserve } else { 0 };
        self.fixed + self.turns[k].upto(None) + note
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(opening: u64, requests: &[u64]) -> Sizes {
        Sizes {
            opening,
            requests: (1..).zip(requests.iter().copied()).collect(),
        }
    }

    #[test]
    fn turns_are_left_out_in_blocks_and_only_when_needed() {
        let turns: Vec<Sizes> = (0..16).map(|_| turn(10, &[40, 50])).collect();
        // 100 fixed; each turn 100; at most 5 earlier turns fit beside the current one.
        let w = Window::new(&turns, 100, 800);
        assert_eq!(w.skip(0, None), Some(0));
        assert_eq!(w.skip(6, None), Some(0), "fits: nothing left out");
        assert_eq!(w.skip(7, None), Some(4), "2 needed: a block of 4");
        assert_eq!(w.skip(9, None), Some(4), "the same window for several turns");
        assert_eq!(w.skip(10, None), Some(8));
        assert_eq!(w.skip(13, None), Some(8));
        assert_eq!(w.skip(14, None), Some(12));
        assert_eq!(w.alone(5), 100 + 100 + NOTE);
    }

    #[test]
    fn a_block_larger_than_the_history_leaves_out_only_what_is_needed() {
        let turns: Vec<Sizes> = (0..6).map(|_| turn(10, &[40, 50])).collect();
        // Only one earlier turn fits beside the current one.
        let w = Window::new(&turns, 100, 450);
        assert_eq!(w.skip(2, None), Some(0));
        assert_eq!(w.skip(3, None), Some(2), "not all 3 earlier turns");
        assert_eq!(w.skip(4, None), Some(4));
        assert_eq!(w.skip(5, None), Some(4));
    }

    #[test]
    fn the_window_of_a_past_request_is_what_it_was_when_sent() {
        let turns = vec![turn(10, &[90]), turn(10, &[90]), turn(10, &[200, 200])];
        // Request 3 costs 610 with all history, or 574 after omitting one turn
        // and adding the omission note. Earlier requests still fit at 573.
        let w = Window::new(&turns, 0, 573);
        assert_eq!(w.skip(2, Some(1)), Some(0), "request 1: 200 + 10");
        assert_eq!(w.skip(2, Some(2)), Some(0), "request 2: 200 + 210");
        assert_eq!(
            w.skip(2, None),
            Some(2),
            "request 3 no longer fits with them"
        );
        for (budget, expected) in [
            (473, None),
            (474, Some(2)),
            (574, Some(1)),
            (609, Some(1)),
            (610, Some(0)),
            (700, Some(0)),
        ] {
            assert_eq!(
                Window::new(&turns, 0, budget).skip(2, None),
                expected,
                "budget {budget}"
            );
        }
    }

    #[test]
    fn windows_never_shrink_as_a_session_grows() {
        let sizes = [30, 5, 80, 12, 60, 1, 45, 90, 3, 20, 70, 8];
        let turns: Vec<Sizes> = sizes
            .iter()
            .map(|s| turn(5, &[*s, s / 2 + 1, 7]))
            .collect();
        let w = Window::new(&turns, 20, 260);
        let mut last = 0;
        for (k, t) in turns.iter().enumerate() {
            for before in t.requests.iter().map(|(r, _)| Some(*r)).chain([None]) {
                let s = w.skip(k, before).expect("every turn fits alone");
                assert!(s >= last, "turn {k} before {before:?}: {s} < {last}");
                last = s;
            }
        }
    }

    /// The selection as it was written before prefix sums: a linear scan.
    fn reference(turns: &[Sizes], fixed: u64, budget: u64, k: usize, before: Option<u32>) -> Option<usize> {
        let current = turns[k].upto(before);
        let mut kept: u64 = turns[..k].iter().map(|t| t.upto(None)).sum();
        let mut need = None;
        for s in 0..=k {
            let note = if s > 0 { NOTE } else { 0 };
            if fixed + kept + current + note <= budget {
                need = Some(s);
                break;
            }
            if s < k {
                kept -= turns[s].upto(None);
            }
        }
        need.map(|s| {
            let block = s.div_ceil(DROP_BLOCK) * DROP_BLOCK;
            if block <= k { block } else { s }
        })
    }

    #[test]
    fn the_search_selects_what_the_linear_scan_selected() {
        let sizes = [30, 5, 80, 12, 60, 1, 45, 90, 3, 20, 70, 8, 33, 2, 64, 17, 9];
        let turns: Vec<Sizes> = sizes.iter().map(|s| turn(5, &[*s, s / 2 + 1, 7])).collect();
        for budget in (0..1400).step_by(7) {
            for fixed in [0, 20, 300] {
                let w = Window::new(&turns, fixed, budget);
                for k in 0..turns.len() {
                    let requests = turns[k].requests.iter().map(|(r, _)| Some(*r));
                    for before in requests.chain([None]) {
                        assert_eq!(
                            w.skip(k, before),
                            reference(&turns, fixed, budget, k, before),
                            "budget {budget} fixed {fixed} turn {k} before {before:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_turn_that_does_not_fit_alone_has_no_window() {
        let turns = vec![turn(10, &[10]), turn(500, &[])];
        assert_eq!(Window::new(&turns, 0, 100).skip(1, None), None);
    }
}
