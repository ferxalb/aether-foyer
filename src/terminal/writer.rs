//! The input path to the child: a byte-bounded queue drained by one dedicated thread.
//!
//! Guarantees:
//! * **Never blocks the caller.** [`Writer::send`] takes a short lock and returns; it is safe on
//!   the UI thread and on the reader thread that answers terminal queries under the VT lock.
//! * **Bounded memory.** At most [`QUEUE_LIMIT`] bytes wait in the queue. A write that would
//!   exceed it is rejected as a whole (never split, so a paste is delivered entirely or not at
//!   all). The limit includes the chunk currently being written.
//! * **Ordering.** One consumer, FIFO; accepted writes reach the child in the order accepted.
//! * **Cancellation.** [`Writer::close`] discards what is still queued and stops the thread
//!   after the slice in flight. A stalled child cannot be interrupted inside `write(2)`; that
//!   returns when the child drains its input or exits (closing the session hangs it up).

use std::{
    collections::VecDeque,
    io::Write,
    sync::{Arc, Condvar, Mutex, MutexGuard},
};

/// Bytes allowed to wait for a child that is not reading its input.
pub const QUEUE_LIMIT: usize = 8 << 20;

/// Largest piece handed to one `write` call, so cancellation and accounting stay fine-grained.
const SLICE: usize = 16 << 10;

#[derive(Default)]
struct State {
    queue: VecDeque<Vec<u8>>,
    /// Bytes accepted and not yet written: the queue plus the chunk being written.
    bytes: usize,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    limit: usize,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Cloneable handle to the queue. Dropping every handle does not stop the thread by itself;
/// call [`Writer::close`] (the owning `Core` does).
#[derive(Clone)]
pub struct Writer {
    shared: Arc<Shared>,
}

impl Writer {
    pub fn spawn(sink: Box<dyn Write + Send>) -> Result<Writer, String> {
        Self::with_limit(sink, QUEUE_LIMIT)
    }

    pub(super) fn with_limit(sink: Box<dyn Write + Send>, limit: usize) -> Result<Writer, String> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            ready: Condvar::new(),
            limit,
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("foyer-pty-write".into())
            .spawn(move || drain(&worker, sink))
            .map_err(|e| e.to_string())?;
        Ok(Writer { shared })
    }

    /// Queues `bytes` for the child. `false` means they were dropped: the queue is full (the
    /// child is not reading) or the writer is closed.
    pub fn send(&self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return true;
        }
        let mut st = self.shared.lock();
        if st.closed || bytes.len() > self.shared.limit.saturating_sub(st.bytes) {
            return false;
        }
        st.bytes += bytes.len();
        // Coalesce small keystrokes/replies so queue metadata is bounded too.
        if let Some(tail) = st
            .queue
            .back_mut()
            .filter(|tail| tail.len() + bytes.len() <= SLICE)
        {
            tail.extend_from_slice(bytes);
        } else {
            st.queue.push_back(bytes.to_vec());
        }
        drop(st);
        self.shared.ready.notify_one();
        true
    }

    /// Discards queued input and lets the thread exit. Idempotent.
    pub fn close(&self) {
        close(&self.shared);
    }

    /// Bytes accepted but not yet written to the child.
    #[cfg(test)]
    pub fn pending(&self) -> usize {
        self.shared.lock().bytes
    }
}

fn close(shared: &Shared) {
    let mut st = shared.lock();
    st.closed = true;
    st.queue.clear();
    st.bytes = 0;
    drop(st);
    shared.ready.notify_all();
}

fn drain(shared: &Shared, mut sink: Box<dyn Write + Send>) {
    loop {
        let chunk = {
            let mut st = shared.lock();
            loop {
                if st.closed {
                    return;
                }
                if let Some(chunk) = st.queue.pop_front() {
                    break chunk;
                }
                st = shared.ready.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        for slice in chunk.chunks(SLICE) {
            if shared.lock().closed {
                return;
            }
            if sink.write_all(slice).is_err() {
                // The child side is gone; nothing queued can be delivered.
                close(shared);
                return;
            }
            let mut st = shared.lock();
            st.bytes = st.bytes.saturating_sub(slice.len());
        }
        if sink.flush().is_err() {
            close(shared);
            return;
        }
    }
}

#[cfg(test)]
#[path = "writer_tests.rs"]
mod tests;
