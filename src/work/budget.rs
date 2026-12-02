//! How much of a step's output the event log keeps.
//!
//! The log keeps the first [`LOG_HEAD_BYTES`] of a step's output as it arrives, and the last
//! [`LOG_TAIL_BYTES`] once the step ends (errors are usually at the end). Anything between is
//! counted, not kept, and recorded as one `output.elided` event at the place it was left out.
//! While a command runs, the tail lives only in memory; if Foyer stops unexpectedly the log has
//! the beginning, and the step is restored as interrupted.
//!
//! The display buffer is separate (see [`super::output`]): while live it shows every line
//! within its own line limit; after a restart it shows exactly what the log kept.

use std::collections::VecDeque;

use super::event::Stream;

pub const LOG_HEAD_BYTES: u64 = 512 * 1024;
pub const LOG_TAIL_BYTES: u64 = 512 * 1024;

/// The most recent output past the head, waiting for the step to end.
#[derive(Default, Debug)]
pub struct Tail {
    chunks: VecDeque<(Stream, String)>,
    bytes: u64,
    dropped: u64,
}

impl Tail {
    pub fn push(&mut self, stream: Stream, text: &str) {
        self.chunks.push_back((stream, text.to_string()));
        self.bytes += text.len() as u64;
        while self.bytes > LOG_TAIL_BYTES {
            let excess = (self.bytes - LOG_TAIL_BYTES) as usize;
            let Some((_, front)) = self.chunks.front_mut() else {
                break;
            };
            if front.len() <= excess {
                let len = front.len() as u64;
                self.chunks.pop_front();
                self.bytes -= len;
                self.dropped += len;
            } else {
                let mut cut = excess;
                while !front.is_char_boundary(cut) {
                    cut += 1;
                }
                front.drain(..cut);
                self.bytes -= cut as u64;
                self.dropped += cut as u64;
            }
        }
    }

    /// Bytes left out between the head and what is kept here, then the kept chunks in order.
    pub fn finish(self) -> (u64, Vec<(Stream, String)>) {
        (self.dropped, self.chunks.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_bytes_and_counts_the_rest() {
        let mut tail = Tail::default();
        let chunk = "x".repeat(100 * 1024);
        for _ in 0..8 {
            tail.push(Stream::Stdout, &chunk);
        }
        let (dropped, kept) = tail.finish();
        let kept_bytes: usize = kept.iter().map(|(_, t)| t.len()).sum();
        assert_eq!(kept_bytes as u64, LOG_TAIL_BYTES);
        assert_eq!(dropped + kept_bytes as u64, 800 * 1024);
    }

    #[test]
    fn trims_inside_a_chunk_on_a_character_boundary() {
        let mut tail = Tail::default();
        tail.push(Stream::Stderr, &"é".repeat(LOG_TAIL_BYTES as usize));
        let (dropped, kept) = tail.finish();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].1.chars().all(|c| c == 'é'));
        assert_eq!(dropped + kept[0].1.len() as u64, 2 * LOG_TAIL_BYTES);
    }
}
