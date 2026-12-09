//! Incremental projection of a session's context across the requests of one turn.
//!
//! The turns before the current one are complete and never change, so what they project to
//! depends only on the budget, the fixed estimate and where the context starts. A
//! [`Projector`] derives each earlier turn's messages and sizes once and keeps the rendered
//! earlier messages while that stays put, which is for most requests of a turn. Each request
//! then pays only for the current turn, and sends the very same earlier bytes as the request
//! before it: the provider's prompt cache and the thinking blocks bound to that prefix stay
//! valid. The projection is a pure function of the recorded turns, so a restored session and a
//! live one produce identical messages (`context::messages` is this type used once). Nothing
//! is stored and the log is never touched.
//!
//! Where the context starts is decided in two steps. If the provider's own compaction is in
//! the log (Anthropic's `compaction` block, OpenAI's `compaction` item, recorded exactly as
//! received) and the model asked now is the one that wrote it, everything before that
//! response is covered by it: the turn's opening and the compaction's response onward are
//! sent, earlier turns are not, and a digest of Foyer's own records of what the covered part
//! did follows the compaction (`retention.rs`; the journal, not the summary, is the
//! authority). Otherwise, or if what remains still exceeds the budget, whole earlier turns are
//! left out by the window (`context_window.rs`), which is also the only mechanism for a
//! provider or model without native compaction.

use serde_json::Value;

mod fit;

use super::context::{Parts, notice_after, parts, push_user, text};
use super::context_window::{Sizes, Window};
use super::images::{Images, wire_len};
use super::replay::Origin;
use super::retention::{self, Fact};
use crate::work::turn::Turn;

/// Where a provider compaction covers the context up to: turn, and the request whose response
/// carries it.
type Cut = (usize, u32);

/// What a rendering depends on: turns left out, fixed estimate, budget, compaction.
type Key = (usize, u64, u64, Option<Cut>);

/// The earlier turns rendered for one starting point.
struct Rendered {
    key: Key,
    /// Who is asking: reasoning of anyone else is left out of the rendered turns.
    asked: Origin,
    messages: Vec<Value>,
    /// Serialized bytes of every message but the last. The next turn's opening may merge into
    /// the last one, so it is measured again with the new messages.
    head_bytes: usize,
}

pub struct Projector {
    parts: Vec<Parts>,
    /// The images a request sends, for the current turn's own opening.
    images: Images,
    /// What each earlier turn's journal says that must outlive its omission.
    facts: Vec<Vec<Fact>>,
    /// For an earlier turn with a provider compaction (its last one): the request, and the
    /// facts of the part of the turn that compaction covers.
    covered: Vec<Option<(u32, Vec<Fact>)>>,
    /// The earlier turns' sizes, then the current turn's while a request is being built.
    sizes: Vec<Sizes>,
    /// How the last earlier turn ended, said at the start of the current one.
    notice: Option<String>,
    rendered: Option<Rendered>,
    /// Whether a provider's compaction in the log is used. Always true except for
    /// [`Projector::window_only`].
    native: bool,
    /// How many times the earlier turns were rendered (not reused).
    #[cfg(test)]
    pub(super) renders: usize,
}

impl Projector {
    /// `earlier`: the turns before the current one, oldest first. No image is sent.
    pub fn new(earlier: &[&Turn]) -> Self {
        Self::with_images(earlier, Images::default())
    }

    /// Like [`Self::new`], sending the images `images` selected for the whole turn (see
    /// `images.rs`). They are fixed when the turn starts, so every request sends the same bytes.
    pub fn with_images(earlier: &[&Turn], images: Images) -> Self {
        let mut notice = None;
        let parts: Vec<Parts> = earlier
            .iter()
            .map(|turn| {
                let p = parts(turn, notice.take(), &images);
                notice = notice_after(turn);
                p
            })
            .collect();
        let covered = earlier
            .iter()
            .zip(&parts)
            .map(|(turn, p)| {
                let last = *p.compactions().last()?;
                Some((last, retention::facts(turn, Some(last))))
            })
            .collect();
        Self {
            facts: earlier.iter().map(|t| retention::facts(t, None)).collect(),
            covered,
            sizes: parts.iter().map(Parts::sizes).collect(),
            parts,
            images,
            notice,
            rendered: None,
            native: true,
            #[cfg(test)]
            renders: 0,
        }
    }

    /// The projection as it was before native compaction (cut 005.3.7) and evidence-aware
    /// retention (cut 005.3.8): earlier turns are only left out by the window, with the
    /// omission note and nothing else, and a provider compaction in the log is ignored. For the
    /// evaluator's pre-Phase II profile (`eval/efficiency`); the application never uses it.
    pub fn window_only(earlier: &[&Turn]) -> Self {
        let mut projector = Self::new(earlier);
        projector.facts = vec![Vec::new(); earlier.len()];
        projector.covered = vec![None; earlier.len()];
        projector.native = false;
        projector
    }

    /// The messages for the next request of `current` and their estimate (`fixed` plus the
    /// serialized messages, see `context::estimate`).
    pub fn messages(
        &mut self,
        current: &Turn,
        fixed: u64,
        budget: u64,
    ) -> Result<(Vec<Value>, u64), String> {
        let parts = parts(current, self.notice.clone(), &self.images);
        self.sizes.push(parts.sizes());
        let projected = self.project(current, &parts, fixed, budget);
        self.sizes.pop();
        projected
    }

    /// The latest compaction the asking model can read: the current turn's, else the last of
    /// an earlier turn written by the same provider and model.
    fn cut(&self, current: &Parts) -> Option<Cut> {
        let asked = current.origin();
        if !self.native || !asked.native_compaction() {
            return None;
        }
        let n = self.parts.len();
        let own = |p: &Parts| (p.origin() == asked).then(|| p.compactions().last().copied());
        if let Some(Some(request)) = own(current) {
            return Some((n, request));
        }
        (0..n).rev().find_map(|k| Some((k, own(&self.parts[k])??)))
    }

    fn project(
        &mut self,
        turn: &Turn,
        current: &Parts,
        fixed: u64,
        budget: u64,
    ) -> Result<(Vec<Value>, u64), String> {
        let n = self.parts.len();
        let cut = self.cut(current);
        // What a compaction covers is not sent, so it does not count; the digest that follows
        // it does, in its worst case.
        let mut sizes = self.sizes.clone();
        if let Some((c, request)) = cut {
            sizes[..c].iter_mut().for_each(|s| *s = Sizes::default());
            sizes[c].requests.retain(|(r, _)| *r >= request);
        }
        let digest_room = if cut.is_some() {
            retention::worst_case()
        } else {
            0
        };
        let window = Window::new(&sizes, fixed + digest_room, budget)
            .with_reserve(retention::reserve(&self.facts));
        let Some(skip) = window.skip(n, None) else {
            // Before stopping: the provider's reported size, then elision (`fit.rs`).
            if self.native
                && cut.is_none()
                && let Some(sent) = self.beyond_estimate(turn, current, fixed, budget)
            {
                return Ok(sent);
            }
            return Err(format!(
                "This turn needs about {} tokens of context, more than the budget of {budget}. \
                 Start a new session, or ask for a smaller step.",
                window.alone(n)
            ));
        };
        // A window that already left the compaction's turn out has left it out.
        let cut = cut.filter(|(c, _)| skip <= *c);
        let asked = current.origin();
        let same = |k: usize, request: u32| window.skip(k, Some(request)) == Some(skip);
        let (out, head_bytes) = match cut {
            Some((c, request)) if c == n => {
                // The compaction is in this turn: only this turn is sent.
                let partial = retention::facts(turn, Some(request));
                let kept = retention::compacted(&self.facts, n, &partial);
                let mut out = Vec::new();
                let from = Some((request, kept.as_deref()));
                current.append_from(&mut out, asked, |r| same(n, r), from);
                (out, 0)
            }
            _ => {
                let key = (skip, fixed, budget, cut);
                if self
                    .rendered
                    .as_ref()
                    .is_none_or(|r| r.key != key || r.asked != *asked)
                {
                    let kept = self.kept(skip, cut);
                    self.rendered = Some(render(&self.parts, &window, key, asked, kept));
                    #[cfg(test)]
                    {
                        self.renders += 1;
                    }
                }
                let Some(earlier) = self.rendered.as_ref() else {
                    unreachable!("rendered above")
                };
                let mut out = earlier.messages.clone();
                current.append(&mut out, asked, |r| same(n, r));
                (out, earlier.head_bytes)
            }
        };
        let reused = match cut {
            Some((c, _)) if c == n => 0,
            _ => self
                .rendered
                .as_ref()
                .map_or(0, |r| r.messages.len().saturating_sub(1)),
        };
        let tail: usize = out[reused..].iter().map(json_len).sum();
        // A JSON array: brackets, and a comma between messages.
        let bytes = 2 + head_bytes + tail + out.len().saturating_sub(1);
        Ok((out, fixed + super::context::estimate(bytes)))
    }

    /// The retained facts that go into the rendering: after a compaction in an earlier turn,
    /// those of what it covered; otherwise those of the turns the window left out.
    fn kept(&self, skip: usize, cut: Option<Cut>) -> Option<String> {
        match cut {
            Some((c, _)) => {
                let partial = self.covered[c]
                    .as_ref()
                    .map_or(&[][..], |(_, f)| f.as_slice());
                retention::compacted(&self.facts, c, partial)
            }
            None => retention::digest(&self.facts, skip),
        }
    }
}

fn json_len(message: &Value) -> usize {
    wire_len(message)
}

fn render(
    parts: &[Parts],
    window: &Window,
    key: Key,
    asked: &Origin,
    kept: Option<String>,
) -> Rendered {
    let (skip, cut) = (key.0, key.3);
    let mut messages = Vec::new();
    // After a compaction the omission note is not needed: the provider's summary stands for
    // everything before it, and the digest follows it.
    if cut.is_none() && skip > 0 {
        let mut note = vec![text(format!(
            "[Foyer: {skip} earlier turn(s) of this session are not included to stay within the context budget.]"
        ))];
        note.extend(kept.clone().map(text));
        push_user(&mut messages, note);
    }
    let first = cut.map_or(skip, |(c, _)| c);
    for (k, turn) in parts.iter().enumerate().skip(first) {
        let from = cut
            .filter(|(c, _)| *c == k)
            .map(|(_, request)| (request, kept.as_deref()));
        turn.append_from(
            &mut messages,
            asked,
            |request| window.skip(k, Some(request)) == Some(skip),
            from,
        );
    }
    let head_bytes = messages[..messages.len().saturating_sub(1)]
        .iter()
        .map(json_len)
        .sum();
    Rendered {
        key,
        asked: asked.clone(),
        messages,
        head_bytes,
    }
}
