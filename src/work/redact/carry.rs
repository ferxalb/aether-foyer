//! Masking across output chunks of one stream.
//!
//! [`super::text`] sees one chunk at a time, so a secret cut in two by a read boundary
//! (`API_KEY=` | `value`, or a private key block spread over several reads) used to be saved
//! whole. A [`Carry`] remembers the unfinished last line of the previous chunk (and whether a
//! private key block is still open) and masks the next chunk with that context. What was
//! already written is never rewritten: only the part that completes the secret is masked, so
//! the characters before the cut (at most the last line's tail) can still be saved.

use std::borrow::Cow;

use super::{KEY_BLOCK, text};

/// Most of the unfinished line that is kept as context.
const TAIL: usize = 256;
const BEGIN: &str = "-----BEGIN ";
const END: &str = "-----END ";

#[derive(Default)]
pub struct Carry {
    /// Raw text after the last line break of the chunks seen so far (bounded).
    tail: String,
    /// A private key block began and has not ended yet.
    key_open: bool,
}

impl Carry {
    /// `chunk` with secrets masked, given the chunks that came before it.
    pub fn next<'a>(&mut self, chunk: &'a str) -> Cow<'a, str> {
        let was_open = self.key_open;
        self.key_open = key_open(chunk, was_open);
        let body: Cow<'a, str> = if was_open {
            let rest = key_end(chunk).map_or("", |end| &chunk[end..]);
            Cow::Owned(format!("{KEY_BLOCK}{rest}"))
        } else {
            Cow::Borrowed(chunk)
        };
        let out = self.join(body);
        self.remember(chunk);
        out
    }

    fn join<'a>(&self, body: Cow<'a, str>) -> Cow<'a, str> {
        if self.tail.is_empty() {
            return match body {
                Cow::Borrowed(s) => text(s),
                Cow::Owned(s) => Cow::Owned(text(&s).into_owned()),
            };
        }
        let seen = text(&self.tail).into_owned();
        let joined = format!("{seen}{body}");
        let masked = text(&joined);
        if matches!(masked, Cow::Borrowed(_)) {
            return body;
        }
        // Everything up to the first difference is what the earlier chunks already said.
        let same: usize = seen
            .chars()
            .zip(masked.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        Cow::Owned(masked[same..].to_string())
    }

    fn remember(&mut self, chunk: &str) {
        match chunk.rfind(['\n', '\r']) {
            Some(i) => self.tail = chunk[i + 1..].to_string(),
            None => self.tail.push_str(chunk),
        }
        if self.tail.len() > TAIL {
            let mut cut = self.tail.len() - TAIL;
            while !self.tail.is_char_boundary(cut) {
                cut += 1;
            }
            self.tail.drain(..cut);
        }
    }
}

/// End (exclusive) of the first `-----END …-----` line in `text`.
fn key_end(text: &str) -> Option<usize> {
    let i = text.find(END)?;
    let j = text[i + END.len()..].find("-----")?;
    Some(i + END.len() + j + 5)
}

/// Whether a private key block is open after `text`, given whether one was open before it.
fn key_open(text: &str, mut open: bool) -> bool {
    let mut rest = text;
    loop {
        if open {
            match key_end(rest) {
                Some(end) => {
                    rest = &rest[end..];
                    open = false;
                }
                None => return true,
            }
        } else {
            let Some(i) = rest.find(BEGIN) else {
                return false;
            };
            let after = &rest[i..];
            let Some(h) = after[BEGIN.len()..].find("-----") else {
                return false;
            };
            let label = &after[BEGIN.len()..BEGIN.len() + h];
            if label.contains(['\n', '\r']) {
                rest = &after[BEGIN.len() + h + 5..];
                continue;
            }
            open = label.ends_with("PRIVATE KEY");
            rest = &after[BEGIN.len() + h + 5..];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_chunks_pass_through_unchanged() {
        let mut c = Carry::default();
        assert_eq!(c.next("hello "), "hello ");
        assert_eq!(c.next("world\n"), "world\n");
    }

    #[test]
    fn a_value_cut_from_its_name_is_masked() {
        let mut c = Carry::default();
        c.next("export API_KEY=");
        let second = c.next("hunter2-and-more\nnext line\n");
        assert!(!second.contains("hunter2"), "{second}");
        assert!(second.contains("[redacted]"), "{second}");
        assert!(second.ends_with("next line\n"), "{second}");
    }

    #[test]
    fn the_next_line_starts_clean() {
        let mut c = Carry::default();
        c.next("API_KEY=");
        c.next("x\n");
        assert_eq!(c.next("plain\n"), "plain\n");
    }

    #[test]
    fn a_private_key_block_spread_over_chunks_is_masked() {
        let mut c = Carry::default();
        c.next("-----BEGIN PRIVATE KEY-----\nMIIabc\n");
        let middle = c.next("MIIdef\nMIIghi\n");
        assert!(!middle.contains("MII"), "{middle}");
        let last = c.next("MIIjkl\n-----END PRIVATE KEY-----\nafter\n");
        assert!(!last.contains("MIIjkl"), "{last}");
        assert!(last.ends_with("\nafter\n"), "{last}");
        assert_eq!(c.next("tail\n"), "tail\n");
    }

    #[test]
    fn malformed_multiline_begin_header_does_not_open_private_key() {
        let mut c = Carry::default();
        c.next("-----BEGIN NOT A KEY\nSTILL PRIVATE KEY-----");
        assert_eq!(c.next("normal output\n"), "normal output\n");
    }
}
