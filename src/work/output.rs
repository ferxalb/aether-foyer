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
        for ch in text.chars() {
            self.push_char(stream, ch);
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
            self.lines.pop_front();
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

    pub fn len(&self) -> usize {
        self.lines().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The last `n` lines, for a collapsed preview (where errors usually are).
    pub fn tail(&self, n: usize) -> Vec<Line> {
        let all: Vec<Line> = self.lines().collect();
        all[all.len().saturating_sub(n)..].to_vec()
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
    fn caps_line_length() {
        let mut b = OutputBuffer::default();
        b.push(Stream::Stdout, &"x".repeat(MAX_LINE_CHARS + 50));
        assert_eq!(b.tail(1)[0].text.len(), MAX_LINE_CHARS);
    }
}
