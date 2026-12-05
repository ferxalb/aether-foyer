//! A bounded, ordered window of jobs (cut 005.3.2). At most `width` jobs run at once, each on
//! its own scoped thread. A slot frees as soon as any job finishes, so one slow job does not
//! hold back the others, but results are handed out strictly in submission order: a result
//! that finished early waits until every older one has been taken. With a width of 1 a job
//! runs on the caller's thread when submitted, so the serial path is unchanged.
//!
//! Waiting results are bounded too: a job starts only while fewer than [`PENDING`] times the
//! width are submitted and not yet taken, so a slow oldest job cannot let finished results (or
//! the jobs behind them) pile up without limit. Each result is bounded by the caller.
//!
//! The window only runs jobs. It never decides what may run in parallel and never records
//! anything; the caller owns both (see `harness::parallel`). No crate imports, so the
//! retrieval benchmark compiles this file as is.

use std::collections::BTreeMap;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, Scope};

/// Submitted-and-not-taken jobs allowed per slot of width.
pub const PENDING: usize = 2;

type Done<R> = (usize, thread::Result<R>);

pub struct Window<'scope, 'env, R> {
    scope: &'scope Scope<'scope, 'env>,
    width: usize,
    /// Jobs submitted so far; the next job's index.
    submitted: usize,
    /// The index of the next result to hand out.
    taken: usize,
    /// Jobs started and not finished.
    running: usize,
    finished: BTreeMap<usize, R>,
    sender: Sender<Done<R>>,
    receiver: Receiver<Done<R>>,
}

impl<'scope, 'env, R: Send + 'scope> Window<'scope, 'env, R> {
    /// A window inside `scope`; a width of 0 is treated as 1.
    pub fn new(scope: &'scope Scope<'scope, 'env>, width: usize) -> Self {
        let (sender, receiver) = channel();
        Self {
            scope,
            width: width.max(1),
            submitted: 0,
            taken: 0,
            running: 0,
            finished: BTreeMap::new(),
            sender,
            receiver,
        }
    }

    /// Whether another job may start now: fewer than `width` run and fewer than
    /// `PENDING * width` are submitted and not yet taken.
    pub fn has_room(&self) -> bool {
        self.running < self.width && self.submitted - self.taken < PENDING * self.width
    }

    /// Whether every submitted result was taken.
    pub fn is_empty(&self) -> bool {
        self.taken == self.submitted
    }

    /// Makes room for one more job. Every result that is next in order and finished is handed
    /// to `take` (which frees pending room); then it returns if there is room, else waits for
    /// one running job to finish and repeats. It cannot hang: no room with nothing to take
    /// means the oldest job is still running.
    pub fn make_room<E>(&mut self, mut take: impl FnMut(R) -> Result<(), E>) -> Result<(), E> {
        loop {
            while let Some(result) = self.try_next() {
                take(result)?;
            }
            if self.has_room() {
                return Ok(());
            }
            self.receive();
        }
    }

    /// Starts `job`. The caller must [`Window::make_room`] first when there is no room.
    pub fn submit(&mut self, job: impl FnOnce() -> R + Send + 'scope) {
        assert!(self.has_room(), "the window is full");
        let index = self.submitted;
        self.submitted += 1;
        if self.width == 1 {
            self.finished.insert(index, job());
            return;
        }
        self.running += 1;
        let sender = self.sender.clone();
        self.scope.spawn(move || {
            // Fails only if the caller already returned; the result is then not wanted.
            let _ = sender.send((index, panic::catch_unwind(AssertUnwindSafe(job))));
        });
    }

    /// The oldest result if it already finished, without waiting.
    pub fn try_next(&mut self) -> Option<R> {
        while let Ok(done) = self.receiver.try_recv() {
            self.store(done);
        }
        self.take()
    }

    /// The oldest result, waiting for it if needed; `None` when every result was taken.
    /// A job that panicked panics here, as it would have on the caller's thread.
    pub fn next(&mut self) -> Option<R> {
        if self.is_empty() {
            return None;
        }
        while !self.finished.contains_key(&self.taken) {
            self.receive();
        }
        self.take()
    }

    fn take(&mut self) -> Option<R> {
        let result = self.finished.remove(&self.taken)?;
        self.taken += 1;
        Some(result)
    }

    fn receive(&mut self) {
        let done = self.receiver.recv().expect("the window holds a sender");
        self.store(done);
    }

    fn store(&mut self, (index, result): Done<R>) {
        self.running -= 1;
        let result = result.unwrap_or_else(|payload| panic::resume_unwind(payload));
        self.finished.insert(index, result);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::Window;

    #[test]
    fn results_come_back_in_submission_order_and_width_bounds_concurrency() {
        for width in [1, 2, 4, 8] {
            let running = AtomicUsize::new(0);
            let peak = AtomicUsize::new(0);
            let mut out = Vec::new();
            std::thread::scope(|s| {
                let mut window = Window::new(s, width);
                for i in 0..20u64 {
                    window
                        .make_room(|r| {
                            out.push(r);
                            Ok::<(), ()>(())
                        })
                        .unwrap();
                    let (running, peak) = (&running, &peak);
                    window.submit(move || {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        // Later jobs finish first, so order comes from the window, not timing.
                        std::thread::sleep(Duration::from_millis(20 - i));
                        running.fetch_sub(1, Ordering::SeqCst);
                        i
                    });
                }
                while let Some(r) = window.next() {
                    out.push(r);
                }
            });
            assert_eq!(out, (0..20).collect::<Vec<_>>(), "width {width}");
            assert!(peak.load(Ordering::SeqCst) <= width, "width {width}");
            if width > 1 {
                assert!(
                    peak.load(Ordering::SeqCst) > 1,
                    "width {width} ran in parallel"
                );
            }
        }
    }

    #[test]
    fn a_slow_oldest_job_does_not_hold_back_the_next_slot() {
        let (gate, open) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|s| {
            let mut window = Window::new(s, 2);
            window.submit(move || open.recv().map(|_| 0).unwrap_or(0));
            window.submit(|| 1);
            // The second job finishes while the first still waits: its slot frees.
            window.make_room(|_| Ok::<(), ()>(())).unwrap();
            assert!(window.has_room());
            window.submit(|| 2);
            assert_eq!(window.try_next(), None, "the oldest result comes first");
            gate.send(()).unwrap();
            assert_eq!(window.next(), Some(0));
            assert_eq!(window.next(), Some(1));
            assert_eq!(window.next(), Some(2));
            assert_eq!(window.next(), None);
        });
    }

    #[test]
    fn finished_results_behind_a_slow_job_are_bounded() {
        let (gate, open) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|s| {
            let mut window = Window::new(s, 2);
            window.submit(move || open.recv().map(|_| 0).unwrap_or(0));
            for i in 1..=3 {
                window.make_room(|_| Ok::<(), ()>(())).unwrap();
                window.submit(move || i);
            }
            // Jobs 1..=3 finish; none can be taken before job 0.
            while window.running > 1 {
                window.receive();
            }
            assert!(!window.has_room(), "4 submitted and none taken");
            assert_eq!(window.try_next(), None);
            gate.send(()).unwrap();
            let mut out = Vec::new();
            while let Some(r) = window.next() {
                out.push(r);
            }
            assert_eq!(out, vec![0, 1, 2, 3]);
        });
    }

    #[test]
    fn width_one_runs_on_the_callers_thread() {
        let caller = std::thread::current().id();
        std::thread::scope(|s| {
            let mut window = Window::new(s, 1);
            window.submit(|| std::thread::current().id());
            assert_eq!(window.next(), Some(caller));
            assert_eq!(window.next(), None);
        });
    }
}
