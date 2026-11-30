use super::*;
use std::{
    io,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant},
};

/// A child's input: records bytes, can be stalled by closing the gate, and reports its drop
/// (which is when the writer thread has exited).
#[derive(Clone, Default)]
struct Sink {
    got: Arc<Mutex<Vec<u8>>>,
    open: Arc<(Mutex<bool>, Condvar)>,
    calls: Arc<AtomicUsize>,
    fail: Arc<AtomicBool>,
    dropped: Arc<AtomicBool>,
}

struct Handle(Sink);

impl Sink {
    fn stalled() -> Sink {
        let s = Sink::default();
        s.set_gate(false);
        s
    }
    fn open() -> Sink {
        let s = Sink::default();
        s.set_gate(true);
        s
    }
    fn set_gate(&self, open: bool) {
        *self.open.0.lock().unwrap() = open;
        self.open.1.notify_all();
    }
    fn writer(&self, limit: usize) -> Writer {
        Writer::with_limit(Box::new(Handle(self.clone())), limit).unwrap()
    }
    fn bytes(&self) -> Vec<u8> {
        self.got.lock().unwrap().clone()
    }
}

impl Write for Handle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let (gate, cv) = &*self.0.open;
        let mut open = gate.lock().unwrap();
        while !*open {
            open = cv.wait(open).unwrap();
        }
        if self.0.fail.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        self.0.got.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.0.dropped.store(true, Ordering::SeqCst);
    }
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn queued_bytes_are_bounded_and_a_rejected_write_is_all_or_nothing() {
    let sink = Sink::stalled();
    let w = sink.writer(100);
    assert!(w.send(&[1; 60]));
    assert!(w.send(&[2; 40]), "exactly at the limit still fits");
    assert!(!w.send(&[3; 1]), "one byte over is rejected");
    assert_eq!(w.pending(), 100);
    sink.set_gate(true);
    until("drain", || w.pending() == 0);
    // Rejected bytes never appear, not even a prefix of them.
    assert_eq!(sink.bytes(), [vec![1; 60], vec![2; 40]].concat());
    assert!(w.send(&[4; 100]), "space returns once the child reads");
}

#[test]
fn an_empty_queue_accepts_one_oversized_write_then_pushes_back() {
    let sink = Sink::stalled();
    let w = sink.writer(100);
    assert!(w.send(&vec![7; 5 * SLICE]), "a big paste into an idle queue is delivered");
    assert!(!w.send(b"x"), "but nothing else queues behind it while the child is stalled");
    sink.set_gate(true);
    until("drain", || sink.bytes().len() == 5 * SLICE);
    until("accounting", || w.pending() == 0);
    assert!(w.send(b"x"));
}

#[test]
fn writes_arrive_complete_and_in_order_across_slices() {
    let sink = Sink::open();
    let w = sink.writer(usize::MAX);
    let mut expected = Vec::new();
    for i in 0..400usize {
        let chunk: Vec<u8> = (0..(i * 97 % 40_000)).map(|j| (i + j) as u8).collect();
        assert!(w.send(&chunk));
        expected.extend_from_slice(&chunk);
    }
    until("all written", || sink.bytes().len() == expected.len());
    assert!(sink.bytes() == expected, "bytes were reordered or corrupted");
    assert_eq!(w.pending(), 0);
}

#[test]
fn send_never_blocks_while_the_child_is_stalled() {
    let sink = Sink::stalled();
    let w = sink.writer(QUEUE_LIMIT);
    let start = Instant::now();
    for _ in 0..1000 {
        w.send(&[0; 1024]);
    }
    w.send(&vec![0; 4 << 20]);
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "send waited for the stalled child: {:?}",
        start.elapsed()
    );
    sink.set_gate(true);
    w.close();
}

#[test]
fn close_discards_the_queue_rejects_more_and_stops_the_thread() {
    let sink = Sink::stalled();
    let w = sink.writer(1 << 20);
    assert!(w.send(&[1; 10]));
    until("first chunk taken", || w.shared.lock().queue.is_empty());
    assert!(w.send(&[2; 10]));
    w.close();
    assert_eq!(w.pending(), 0, "queued bytes are released immediately");
    assert!(!w.send(b"late"));
    assert!(!sink.dropped.load(Ordering::SeqCst), "still blocked inside the write");
    sink.set_gate(true);
    until("thread exit", || sink.dropped.load(Ordering::SeqCst));
    // Only the slice that was already in flight reached the child.
    assert_eq!(sink.bytes(), vec![1; 10]);
}

#[test]
fn close_between_slices_stops_a_large_write_early() {
    let sink = Sink::open();
    let w = sink.writer(usize::MAX);
    sink.set_gate(false);
    assert!(w.send(&vec![9; 64 * SLICE]));
    until("in flight", || w.shared.lock().queue.is_empty());
    w.close();
    sink.set_gate(true);
    until("thread exit", || sink.dropped.load(Ordering::SeqCst));
    assert!(sink.bytes().len() < 64 * SLICE, "cancellation did not take effect");
}

#[test]
fn a_dead_child_closes_the_writer_and_frees_memory() {
    let sink = Sink::open();
    let w = sink.writer(1 << 20);
    sink.fail.store(true, Ordering::SeqCst);
    assert!(w.send(b"into the void"));
    until("closed", || !w.send(b"x"));
    assert_eq!(w.pending(), 0);
    until("thread exit", || sink.dropped.load(Ordering::SeqCst));
}
