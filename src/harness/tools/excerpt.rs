//! How `search_text` shows one line: whole when it is short, otherwise a window of at most
//! [`LINE_CHARS`] characters that contains the match (cut 005.3.3). A cut side is marked with
//! `…`. Before this cut a long line kept only its first characters, so a match past them was
//! reported without the text that matched.
//!
//! No crate imports: the retrieval benchmark compiles this file by `#[path]`.

use std::ops::Range;

/// Characters shown of one line, not counting the `…` markers.
pub const LINE_CHARS: usize = 300;
/// Bytes looked at on each side of a match: [`LINE_CHARS`] characters never take more.
const SPAN: usize = LINE_CHARS * 4;
const CUT: char = '…';

/// `line` without its newline (a trailing `\r` is dropped), shown around `hit`, a byte range
/// within it. A context line passes an empty range at 0 and keeps its head.
pub fn show(line: &[u8], hit: Range<usize>) -> String {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let start = hit.start.min(line.len());
    let end = hit.end.clamp(start, line.len());
    if line.len() <= LINE_CHARS {
        return String::from_utf8_lossy(line).into_owned();
    }
    // Bounded pieces: a line can be up to the 1 MiB file limit. A match boundary in valid
    // UTF-8 is a character boundary; a piece cut at SPAN may end in one `\u{FFFD}`, which the
    // window below never reaches or marks as cut.
    let from = start.saturating_sub(SPAN);
    let to = end.saturating_add(SPAN).min(line.len());
    let chars = |bytes: &[u8]| -> Vec<char> { String::from_utf8_lossy(bytes).chars().collect() };
    let before = chars(&line[from..start]);
    let matched = chars(&line[start..end.min(start + SPAN)]);
    let after = chars(&line[end..to]);
    let cut_left = from > 0;
    let cut_right = to < line.len() || end > start + SPAN;
    if !cut_left && !cut_right && before.len() + matched.len() + after.len() <= LINE_CHARS {
        return String::from_utf8_lossy(line).into_owned();
    }
    let shown_match = matched.len().min(LINE_CHARS);
    let room = LINE_CHARS - shown_match;
    // Centre the match; room one side does not use goes to the other.
    let right = (room - (room / 2).min(before.len())).min(after.len());
    let left = (room - right).min(before.len());
    let mut text = String::with_capacity(LINE_CHARS * 4 + 8);
    if cut_left || left < before.len() {
        text.push(CUT);
    }
    text.extend(&before[before.len() - left..]);
    text.extend(&matched[..shown_match]);
    text.extend(&after[..right]);
    if cut_right || right < after.len() || shown_match < matched.len() {
        text.push(CUT);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_lines_are_whole_and_lose_only_a_carriage_return() {
        assert_eq!(show(b"fn main() {}\r", 3..7), "fn main() {}");
        assert_eq!(show(b"", 0..0), "");
        assert_eq!(show(b"a\xffb", 1..2), "a\u{FFFD}b");
    }

    #[test]
    fn a_long_line_keeps_the_match_wherever_it_is() {
        let line = format!("{}NEEDLE{}", "a".repeat(2000), "b".repeat(2000));
        let shown = show(line.as_bytes(), 2000..2006);
        assert!(shown.contains("NEEDLE"), "{shown}");
        assert!(shown.starts_with('…') && shown.ends_with('…'), "{shown}");
        assert_eq!(shown.chars().count(), LINE_CHARS + 2);
        // At the start: the head, cut only on the right, as before this cut.
        let head = format!("NEEDLE{}", "b".repeat(1000));
        let shown = show(head.as_bytes(), 0..6);
        assert!(shown.starts_with("NEEDLEbbb") && shown.ends_with('…'));
        assert_eq!(shown.chars().count(), LINE_CHARS + 1);
        // At the very end: cut only on the left.
        let tail = format!("{}NEEDLE", "a".repeat(1000));
        let shown = show(tail.as_bytes(), 1000..1006);
        assert!(
            shown.starts_with('…') && shown.ends_with("aaaNEEDLE"),
            "{shown}"
        );
    }

    #[test]
    fn a_match_longer_than_the_window_shows_its_start() {
        let line = format!("x{}", "m".repeat(5000));
        let shown = show(line.as_bytes(), 1..5001);
        assert!(shown.starts_with("…mmm") && shown.ends_with('…'), "{shown}");
        assert_eq!(shown.chars().count(), LINE_CHARS + 2);
    }

    #[test]
    fn multibyte_text_is_cut_on_characters() {
        let line = format!("{}é{}", "ü".repeat(900), "ö".repeat(900));
        let at = "ü".len() * 900;
        let shown = show(line.as_bytes(), at..at + "é".len());
        assert!(
            shown.contains('é') && !shown.contains('\u{FFFD}'),
            "{shown}"
        );
        assert_eq!(shown.chars().count(), LINE_CHARS + 2);
    }

    #[test]
    fn a_context_line_keeps_its_head() {
        let line = "c".repeat(400);
        let shown = show(line.as_bytes(), 0..0);
        assert_eq!(shown, format!("{}…", "c".repeat(LINE_CHARS)));
    }
}
