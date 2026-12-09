//! What happens when the current turn alone exceeds the budget by Foyer's estimate.
//!
//! The estimate (bytes / 3) is deliberately high: on code and JSON it is often about twice
//! what the provider counts. Stopping the turn on it alone ended turns whose real prompt was
//! far below the budget, and before the provider's own compaction threshold was ever reached.
//! So, before giving up, two steps run, each a pure function of the recorded turns (a
//! restored session projects the same way):
//!
//! 1. **Reported size.** Every earlier turn is left out (with the usual note and digest) and
//!    the estimate is scaled by the ratio the provider reported for this turn's last answered
//!    request (reported prompt over recorded estimate). If that fits the budget, the request
//!    is sent. That lets the provider's own compaction run when its threshold is reached.
//! 2. **Elision.** Otherwise the tool results of the turn's oldest requests are replaced by a
//!    short note, a block of [`ELIDE_BLOCK`] requests at a time (so the prefix changes once
//!    per block, not on every request), always keeping the last [`KEEP`] requests whole.
//!
//! In both steps the turn's reasoning is replayed as after a window move (`replay.rs`):
//! Anthropic thinking and prefix-bound OpenAI reasoning are stripped, since they were
//! produced against a different conversation. Applying that to every request keeps the
//! rule simple and the prefix stable from one request to the next. Calls and text are never
//! removed. If even the largest elision does not fit, the turn stops as before.

use serde_json::Value;

use super::super::accounting::{self, Family};
use super::super::context::{Parts, push_user, text};
use super::super::retention;
use super::{Projector, json_len};
use crate::work::turn::Turn;

/// Requests whose results are elided together.
pub(super) const ELIDE_BLOCK: u32 = 8;
/// The last answered requests whose results are never elided.
pub(super) const KEEP: usize = 2;

/// The reported over estimated ratio of the turn's last answered request, if the provider
/// reported its whole prompt. Bounded, so one odd report cannot make it absurd.
fn ratio(turn: &Turn) -> Option<f64> {
    let family = Family::of(&turn.provider)?;
    turn.requests
        .iter()
        .rev()
        .filter(|r| r.message.is_some() && r.estimate > 0)
        .find_map(|r| {
            let prompt = accounting::prompt(family, &r.usage).filter(|p| p.exact)?;
            Some(prompt.tokens() as f64 / r.estimate as f64)
        })
        .map(|r| r.clamp(0.2, 2.0))
}

impl Projector {
    /// The request when the current turn alone exceeds `budget` by the estimate; `None` when
    /// it does not fit by any of the steps above.
    pub(super) fn beyond_estimate(
        &self,
        turn: &Turn,
        current: &Parts,
        fixed: u64,
        budget: u64,
    ) -> Option<(Vec<Value>, u64)> {
        let ratio = ratio(turn);
        let fits = |estimate: u64| match ratio {
            Some(r) => (estimate as f64 * r).ceil() as u64 <= budget,
            None => estimate <= budget,
        };
        let sent = self.alone(current, fixed);
        if ratio.is_some() && fits(sent.1) {
            return Some(sent);
        }
        let requests: Vec<u32> = current.requests().collect();
        let elidable = requests.len().saturating_sub(KEEP);
        let mut block = 1;
        while (block - 1) * (ELIDE_BLOCK as usize) < elidable {
            let upto = requests[(block * ELIDE_BLOCK as usize).min(elidable) - 1];
            let sent = self.alone(&current.elided(upto), fixed);
            if fits(sent.1) {
                return Some(sent);
            }
            block += 1;
        }
        None
    }

    /// Only the current turn, after the note and digest for the earlier turns left out.
    fn alone(&self, current: &Parts, fixed: u64) -> (Vec<Value>, u64) {
        let n = self.parts.len();
        let mut out = Vec::new();
        if n > 0 {
            let mut note = vec![text(format!(
                "[Foyer: {n} earlier turn(s) of this session are not included to stay within the context budget.]"
            ))];
            note.extend(retention::digest(&self.facts, n).map(text));
            push_user(&mut out, note);
        }
        current.append(&mut out, current.origin(), |_| false);
        let bytes = 2 + out.iter().map(json_len).sum::<usize>() + out.len().saturating_sub(1);
        (out, fixed + super::super::context::estimate(bytes))
    }
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod tests;
