//! One monotonic execution budget, shared with workers and independent of journal timestamps.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(50);
pub const EXPIRED: &str = "The turn reached its execution time limit.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    User,
    Deadline,
}

impl Stop {
    pub fn reason(self) -> &'static str {
        match self {
            Self::User => "Stopped.",
            Self::Deadline => EXPIRED,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cancel {
    user: Arc<Mutex<Option<Instant>>>,
    deadline: Option<Instant>,
    /// The cancellation this one descends from (a sub-agent's, cut 005.4.1): a stop of the
    /// parent, by the user or its deadline, is a stop here too. Never the other way round.
    parent: Option<Arc<Cancel>>,
    #[cfg(test)]
    clock: Option<Arc<Mutex<Instant>>>,
}

impl Cancel {
    pub fn request(&self) {
        self.user.lock().unwrap().get_or_insert_with(|| self.now());
    }

    /// Whether the user explicitly requested cancellation, here or in an ancestor.
    pub fn requested(&self) -> bool {
        self.user.lock().unwrap().is_some() || self.parent.as_ref().is_some_and(|p| p.requested())
    }

    /// A cancellation for a descendant: it stops when this one stops, and stopping it leaves
    /// this one running. Its deadline is this one's, or `budget` from now if that is sooner.
    pub(crate) fn child(&self, budget: Option<Duration>) -> Self {
        let mut child = Self {
            user: Arc::default(),
            deadline: self.deadline,
            parent: Some(Arc::new(self.clone())),
            #[cfg(test)]
            clock: self.clock.clone(),
        };
        if let Some(budget) = budget {
            child = child.with_budget(budget);
        }
        child
    }

    pub(crate) fn with_budget(&self, budget: Duration) -> Self {
        let mut scoped = self.clone();
        if let Some(deadline) = self.now().checked_add(budget) {
            scoped.deadline = Some(
                self.deadline
                    .map_or(deadline, |existing| existing.min(deadline)),
            );
        }
        scoped
    }

    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(clock) = &self.clock {
            return *clock.lock().unwrap();
        }
        Instant::now()
    }

    pub fn stop(&self) -> Option<Stop> {
        self.own_stop()
            .or_else(|| self.parent.as_ref().and_then(|p| p.stop()))
    }

    fn own_stop(&self) -> Option<Stop> {
        // A late Stop must not overwrite an already expired turn.
        let user = self.user.lock().unwrap();
        if let Some(deadline) = self.deadline
            && self.now() >= deadline
            && user.is_none_or(|at| at >= deadline)
        {
            return Some(Stop::Deadline);
        }
        user.map(|_| Stop::User)
    }

    pub fn check(&self) -> Result<(), String> {
        self.stop().map_or(Ok(()), |stop| Err(stop.reason().into()))
    }

    pub(crate) fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|deadline| deadline.saturating_duration_since(self.now()))
    }

    pub fn wait_at_most(&self, interval: Duration) -> Duration {
        self.remaining()
            .map_or(interval, |remaining| interval.min(remaining))
    }

    pub fn sleep(&self, total: Duration) -> bool {
        let start = Instant::now();
        while self.stop().is_none() {
            let remaining = total.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return false;
            }
            std::thread::sleep(self.wait_at_most(remaining.min(POLL)));
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn manual() -> Self {
        Self {
            clock: Some(Arc::new(Mutex::new(Instant::now()))),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn advance(&self, duration: Duration) {
        *self.clock.as_ref().unwrap().lock().unwrap() += duration;
    }
}
