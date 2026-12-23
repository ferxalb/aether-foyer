//! Opt-in measurement of parsed output through the real GPUI canvas paint callback.
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Metrics {
    started: Option<Instant>,
    bytes: usize,
    painted_bytes: usize,
    paint_time: Duration,
    frames: usize,
}

impl Metrics {
    pub fn output(&mut self, bytes: usize) {
        self.started.get_or_insert_with(Instant::now);
        self.bytes += bytes;
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn painted(&mut self, bytes: usize, duration: Duration) {
        if bytes == self.painted_bytes {
            return;
        }
        self.painted_bytes = bytes;
        self.paint_time += duration;
        self.frames += 1;
        let Some(started) = self.started else {
            return;
        };
        let elapsed = started.elapsed().as_secs_f64();
        eprintln!(
            "terminal PTY→GPUI paint: {:.2} MB/s, {} bytes, {} frames, {:.2} ms paint CPU, {:.2} s elapsed",
            bytes as f64 / elapsed / 1e6,
            bytes,
            self.frames,
            self.paint_time.as_secs_f64() * 1e3,
            elapsed,
        );
    }
}

impl super::Core {
    /// Captures the byte count before painting, excluding output arriving during paint.
    pub fn begin_paint(&self) -> Option<(usize, Instant)> {
        self.metrics
            .as_ref()
            .map(|m| (super::lock(m).bytes(), Instant::now()))
    }

    /// Includes grid snapshot, shaping and GPUI scene construction; GPU presentation is separate.
    pub fn finish_paint(&self, sample: Option<(usize, Instant)>) {
        if let (Some(metrics), Some((bytes, start))) = (&self.metrics, sample) {
            super::lock(metrics).painted(bytes, start.elapsed());
        }
    }
}
