//! Usage over a whole tree, counted once. Every agent keeps the usage of its own requests only
//! (a parent's total never includes what an agent it started used), so the tree's total is the
//! sum over agents, each counted once, however deep the tree is.

use crate::work::turn_event::Usage;

/// What one agent, or a whole tree, used. Reported counts stay `None` until a provider reports
/// one: the sum of unreported values is unreported, never zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub requests: u32,
    pub calls: u32,
    /// Output tokens charged to the budget: reported, or the reservation when nothing was.
    pub charged_output: u64,
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
}

fn sum(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0).saturating_add(b.unwrap_or(0))),
    }
}

impl Totals {
    pub fn add_usage(&mut self, u: &Usage) {
        self.input = sum(self.input, u.input);
        self.output = sum(self.output, u.output);
        self.cache_read = sum(self.cache_read, u.cache_read);
        self.cache_write = sum(self.cache_write, u.cache_write);
    }

    pub fn add(&mut self, other: &Totals) {
        self.requests += other.requests;
        self.calls += other.calls;
        self.charged_output += other.charged_output;
        self.input = sum(self.input, other.input);
        self.output = sum(self.output, other.output);
        self.cache_read = sum(self.cache_read, other.cache_read);
        self.cache_write = sum(self.cache_write, other.cache_write);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreported_stays_unreported_and_reported_adds_up() {
        let mut t = Totals::default();
        t.add_usage(&Usage::default());
        assert_eq!(t.input, None);
        t.add_usage(&Usage {
            input: Some(10),
            output: Some(5),
            ..Usage::default()
        });
        t.add_usage(&Usage {
            input: Some(1),
            ..Usage::default()
        });
        assert_eq!((t.input, t.output, t.cache_read), (Some(11), Some(5), None));
        let mut all = Totals::default();
        all.add(&t);
        all.add(&t);
        assert_eq!((all.input, all.output), (Some(22), Some(10)));
    }
}
