//! Incremental projection of a session's context across the requests of one turn.
//!
//! The turns before the current one are complete and never change, so what they project to
//! depends only on the budget, the fixed estimate and how many turns are left out. A
//! [`Projector`] derives each earlier turn's messages and sizes once and keeps the rendered
//! earlier messages while the window stays where it is, which is for most requests of a
//! turn. Each request then pays only for the current turn, and sends the very same earlier
//! bytes as the request before it: the provider's prompt cache and the thinking blocks bound
//! to that prefix stay valid. The projection is a pure function of the recorded turns, so a
//! restored session and a live one produce identical messages (`context::messages` is this
//! type used once). Nothing is stored and the log is never touched.

use serde_json::Value;

use super::context::{Parts, notice_after, parts, push_user, text};
use super::context_window::{Sizes, Window};
use super::replay::Origin;
use crate::work::turn::Turn;

/// The earlier turns rendered for one window position.
struct Rendered {
    /// What it depends on: turns left out, fixed estimate, budget.
    key: (usize, u64, u64),
    /// Who is asking: reasoning of anyone else is left out of the rendered turns.
    asked: Origin,
    messages: Vec<Value>,
    /// Serialized bytes of every message but the last. The next turn's opening may merge into
    /// the last one, so it is measured again with the new messages.
    head_bytes: usize,
}

pub struct Projector {
    parts: Vec<Parts>,
    /// The earlier turns' sizes, then the current turn's while a request is being built.
    sizes: Vec<Sizes>,
    /// How the last earlier turn ended, said at the start of the current one.
    notice: Option<String>,
    rendered: Option<Rendered>,
    /// How many times the earlier turns were rendered (not reused).
    #[cfg(test)]
    pub(super) renders: usize,
}

impl Projector {
    /// `earlier`: the turns before the current one, oldest first.
    pub fn new(earlier: &[&Turn]) -> Self {
        let mut notice = None;
        let parts: Vec<Parts> = earlier
            .iter()
            .map(|turn| {
                let p = parts(turn, notice.take());
                notice = notice_after(turn);
                p
            })
            .collect();
        Self {
            sizes: parts.iter().map(Parts::sizes).collect(),
            parts,
            notice,
            rendered: None,
            #[cfg(test)]
            renders: 0,
        }
    }

    /// The messages for the next request of `current` and their estimate (`fixed` plus the
    /// serialized messages, see `context::estimate`).
    pub fn messages(
        &mut self,
        current: &Turn,
        fixed: u64,
        budget: u64,
    ) -> Result<(Vec<Value>, u64), String> {
        let current = parts(current, self.notice.clone());
        self.sizes.push(current.sizes());
        let projected = self.project(&current, fixed, budget);
        self.sizes.pop();
        projected
    }

    fn project(
        &mut self,
        current: &Parts,
        fixed: u64,
        budget: u64,
    ) -> Result<(Vec<Value>, u64), String> {
        let n = self.parts.len();
        let window = Window::new(&self.sizes, fixed, budget);
        let Some(skip) = window.skip(n, None) else {
            return Err(format!(
                "This turn needs about {} tokens of context, more than the budget of {budget}. \
                 Start a new session, or ask for a smaller step.",
                window.alone(n)
            ));
        };
        let key = (skip, fixed, budget);
        let asked = current.origin();
        if self
            .rendered
            .as_ref()
            .is_none_or(|r| r.key != key || r.asked != *asked)
        {
            self.rendered = Some(render(&self.parts, &window, key, asked));
            #[cfg(test)]
            {
                self.renders += 1;
            }
        }
        let Some(earlier) = self.rendered.as_ref() else {
            unreachable!("rendered above")
        };
        let mut out = earlier.messages.clone();
        let reused = out.len().saturating_sub(1);
        current.append(&mut out, asked, |request| {
            window.skip(n, Some(request)) == Some(skip)
        });
        let tail: usize = out[reused..].iter().map(json_len).sum();
        // A JSON array: brackets, and a comma between messages.
        let bytes = 2 + earlier.head_bytes + tail + out.len().saturating_sub(1);
        Ok((out, fixed + super::context::estimate(bytes)))
    }
}

fn json_len(message: &Value) -> usize {
    serde_json::to_string(message).map_or(0, |s| s.len())
}

fn render(parts: &[Parts], window: &Window, key: (usize, u64, u64), asked: &Origin) -> Rendered {
    let skip = key.0;
    let mut messages = Vec::new();
    if skip > 0 {
        push_user(
            &mut messages,
            vec![text(format!(
                "[Foyer: {skip} earlier turn(s) of this session are not included to stay within the context budget.]"
            ))],
        );
    }
    for (k, turn) in parts.iter().enumerate().skip(skip) {
        turn.append(&mut messages, asked, |request| {
            window.skip(k, Some(request)) == Some(skip)
        });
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
