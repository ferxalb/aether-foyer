//! A step's output as display lines: bounded, ANSI-stripped, stream-tagged.
//!
//! Commands in a work session run on pipes, not a terminal, so most programs print plain
//! text. Escape sequences that still arrive are removed rather than interpreted; programs that
//! need a real terminal belong in a terminal session. A bare carriage return rewinds the
//! current line, so progress counters keep their last value instead of piling up.

use super::event::Stream;

/// Lines kept per step; older lines are dropped and counted.
pub const MAX_LINES: usize = 10_000;
/// Characters kept per line; the rest of a longer line is dropped.
pub const MAX_LINE_CHARS: usize = 4_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub stream: Stream,
    pub text: String,
    /// Set on the marker line where this many bytes of output were not kept.
    pub elided: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Escape {
    #[default]
    None,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

#[derive(Default, Debug)]
struct Partial {
    text: String,
    /// `text.chars().count()`, kept to avoid rescanning long lines.
    chars: usize,
    escape: Escape,
    /// A `\r` arrived; it rewinds the line unless a `\n` follows.
    pending_cr: bool,
}

#[derive(Default, Debug)]
pub struct OutputBuffer {
    lines: std::collections::VecDeque<Line>,
    partial: [Partial; 2],
    dropped: usize,
    stderr_lines: usize,
}

fn slot(stream: Stream) -> usize {
    match stream {
        Stream::Stdout => 0,
        Stream::Stderr => 1,
    }
}

impl OutputBuffer {
    pub fn push(&mut self, stream: Stream, text: &str) {
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let partial = &mut self.partial[slot(stream)];
            if partial.escape == Escape::None && !partial.pending_cr {
                // Fast-path contiguous printable ASCII (0x20..0x7f): no escapes, CR/LF, or UTF-8.
                let run = bytes[i..]
                    .iter()
                    .take_while(|&&b| (0x20..0x7f).contains(&b))
                    .count();
                if run > 0 {
                    let take = run.min(MAX_LINE_CHARS.saturating_sub(partial.chars));
                    if take > 0 {
                        partial.text.push_str(&text[i..i + take]);
                        partial.chars += take;
                    }
                    i += run;
                    continue;
                }
            }
            let Some(ch) = text[i..].chars().next() else {
                break;
            };
            self.push_char(stream, ch);
            i += ch.len_utf8();
        }
    }

    fn push_char(&mut self, stream: Stream, ch: char) {
        let partial = &mut self.partial[slot(stream)];
        partial.escape = match (partial.escape, ch) {
            (Escape::None, '\u{1b}') => Escape::Esc,
            (Escape::None, _) => Escape::None,
            (Escape::Esc, '[') => Escape::Csi,
            (Escape::Esc, ']') => Escape::Osc,
            (Escape::Esc, _) => return partial.escape = Escape::None,
            (Escape::Csi, '\u{40}'..='\u{7e}') => return partial.escape = Escape::None,
            (Escape::Csi, _) => return,
            (Escape::Osc, '\u{7}') => return partial.escape = Escape::None,
            (Escape::Osc, '\u{1b}') => Escape::OscEsc,
            (Escape::Osc, _) => return,
            (Escape::OscEsc, _) => return partial.escape = Escape::None,
        };
        if partial.escape != Escape::None {
            return;
        }
        match ch {
            '\n' => {
                partial.pending_cr = false;
                self.finish_line(stream);
            }
            '\r' => partial.pending_cr = true,
            c if c.is_control() && c != '\t' => {}
            c => {
                if std::mem::take(&mut partial.pending_cr) {
                    partial.text.clear();
                    partial.chars = 0;
                }
                if partial.chars < MAX_LINE_CHARS {
                    partial.text.push(c);
                    partial.chars += 1;
                }
            }
        }
    }

    fn finish_line(&mut self, stream: Stream) {
        let partial = &mut self.partial[slot(stream)];
        partial.chars = 0;
        let text = std::mem::take(&mut partial.text);
        if stream == Stream::Stderr {
            self.stderr_lines += 1;
        }
        self.push_line(Line {
            stream,
            text,
            elided: None,
        });
    }

    /// Marks where output was left out (`output.elided`), after any unterminated lines.
    pub fn push_gap(&mut self, bytes: u64) {
        self.close();
        self.push_line(Line {
            stream: Stream::Stdout,
            text: String::new(),
            elided: Some(bytes),
        });
    }

    fn push_line(&mut self, line: Line) {
        self.lines.push_back(line);
        if self.lines.len() > MAX_LINES {
            // A gap marker at the front stays: it is the only sign that output was not kept.
            let oldest = usize::from(self.lines.front().is_some_and(|l| l.elided.is_some()));
            self.lines.remove(oldest);
            self.dropped += 1;
        }
    }

    /// Ends unterminated last lines (call when the process has exited).
    pub fn close(&mut self) {
        for stream in [Stream::Stdout, Stream::Stderr] {
            if !self.partial[slot(stream)].text.is_empty() {
                self.finish_line(stream);
            }
        }
    }

    /// Kept lines followed by any unterminated ones, in order.
    pub fn lines(&self) -> impl Iterator<Item = Line> + '_ {
        let partial = [Stream::Stdout, Stream::Stderr]
            .into_iter()
            .filter(|s| !self.partial[slot(*s)].text.is_empty())
            .map(|s| Line {
                stream: s,
                text: self.partial[slot(s)].text.clone(),
                elided: None,
            });
        self.lines.iter().cloned().chain(partial)
    }

    /// Unterminated lines (at most one per stream), counted without copying them.
    fn partial_count(&self) -> usize {
        self.partial.iter().filter(|p| !p.text.is_empty()).count()
    }

    pub fn len(&self) -> usize {
        self.lines.len() + self.partial_count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The last `n` lines, for a collapsed preview (where errors usually are). Copies only them.
    pub fn tail(&self, n: usize) -> Vec<Line> {
        self.range(self.len().saturating_sub(n), n)
    }

    /// Up to `count` lines from position `start` of [`Self::lines`], copying only those.
    pub fn range(&self, start: usize, count: usize) -> Vec<Line> {
        let kept = self.lines.len();
        let mut out: Vec<Line> = self.lines.range(start.min(kept)..(start + count).min(kept)).cloned().collect();
        if out.len() < count {
            let skip = start.saturating_sub(kept);
            out.extend(self.lines().skip(kept + skip).take(count - out.len()));
        }
        out
    }

    /// Lines dropped from the front because of [`MAX_LINES`].
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    pub fn stderr_lines(&self) -> usize {
        self.stderr_lines
    }

    pub fn text(&self) -> String {
        self.lines().map(|l| l.text).collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(buffer: &OutputBuffer) -> Vec<String> {
        buffer.lines().map(|l| l.text).collect()
    }

    #[test]
    fn splits_lines_across_chunks_and_keeps_streams_apart() {
        let mut b = OutputBuffer::default();
        b.push(Stream::Stdout, "hel");
        b.push(Stream::Stderr, "warn\n");
        b.push(Stream::Stdout, "lo\nwor");
        assert_eq!(texts(&b), ["warn", "hello", "wor"]);
        assert_eq!(b.stderr_lines(), 1);
        b.close();
        assert_eq!(b.len(), 3);
    }

    #[test]
    fn strips_csi_and_osc_sequences_even_when_split() {
        let mut b = OutputBuffer::default();
        b.push(Stream::Stdout, "\u{1b}[1;3");
        b.push(
            Stream::Stdout,
            "1mred\u{1b}[0m \u{1b}]0;title\u{7}ok\u{1b}]8;;x\u{1b}\\!\n",
        );
        assert_eq!(texts(&b), ["red ok!"]);
    }

    #[test]
    fn carriage_return_rewinds_but_crlf_ends_the_line() {
        let mut b = OutputBuffer::default();
        b.push(Stream::Stdout, "10%\r50%\r");
        b.push(Stream::Stdout, "100%\r\ndone\n");
        assert_eq!(texts(&b), ["100%", "done"]);
    }

    #[test]
    fn keeps_the_last_lines_and_counts_the_dropped() {
        let mut b = OutputBuffer::default();
        for i in 0..MAX_LINES + 5 {
            b.push(Stream::Stdout, &format!("{i}\n"));
        }
        assert_eq!(b.len(), MAX_LINES);
        assert_eq!(b.dropped(), 5);
        assert_eq!(b.tail(1)[0].text, (MAX_LINES + 4).to_string());
    }

    #[test]
    fn a_gap_ends_open_lines_and_is_marked() {
        let mut b = OutputBuffer::default();
        b.push(Stream::Stdout, "head");
        b.push_gap(9);
        b.push(Stream::Stdout, "tail\n");
        let lines: Vec<_> = b.lines().map(|l| (l.text, l.elided)).collect();
        assert_eq!(
            lines,
            [
                ("head".into(), None),
                (String::new(), Some(9)),
                ("tail".into(), None)
            ]
        );
    }

    #[test]
    fn a_gap_marker_survives_the_line_limit() {
        let mut b = OutputBuffer::default();
        b.push(Stream::Stdout, "head\n");
        b.push_gap(9);
        for i in 0..MAX_LINES + 5 {
            b.push(Stream::Stdout, &format!("{i}\n"));
        }
        assert_eq!(b.len(), MAX_LINES);
        let first = b.range(0, 1);
        assert_eq!(first[0].elided, Some(9), "the marker is still the first line");
        assert_eq!(b.tail(1)[0].text, (MAX_LINES + 4).to_string());
    }

    #[test]
    fn caps_line_length() {
        let mut b = OutputBuffer::default();
        b.push(Stream::Stdout, &"x".repeat(MAX_LINE_CHARS + 50));
        assert_eq!(b.tail(1)[0].text.len(), MAX_LINE_CHARS);
    }

    #[test]
    fn range_and_tail_match_the_full_line_list() {
        let mut b = OutputBuffer::default();
        b.push(Stream::Stdout, "a\nb\nc\npartial");
        b.push(Stream::Stderr, "err-partial");
        let all: Vec<Line> = b.lines().collect();
        assert_eq!(b.len(), all.len());
        for start in 0..=all.len() + 1 {
            for count in 0..=all.len() + 1 {
                let end = (start + count).min(all.len());
                let want = all.get(start.min(all.len())..end).unwrap_or(&[]).to_vec();
                assert_eq!(b.range(start, count), want, "range({start}, {count})");
            }
        }
        assert_eq!(b.tail(2), all[all.len() - 2..].to_vec());
    }

}
