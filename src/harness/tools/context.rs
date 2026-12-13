//! Context lines around `search_text` matches (cut 005.3.3).
//!
//! A result is built from *units*: one matching line together with the context lines it adds.
//! A unit's leading context starts after the last line already shown from the same file, and
//! its trailing context stops before the next match, so overlapping or adjacent excerpts merge
//! and no line is shown twice. Units are what the result keeps or drops whole at its size
//! limit, the way single matching lines were before.
//!
//! Every line keeps its reference: a match is `path:N: text` (the format without context), a
//! context line is `path-N- text`, and `--` separates excerpts that are not contiguous, as
//! ripgrep prints them. Line boundaries are found by scanning only around each match.
//!
//! No crate imports: the retrieval benchmark compiles this file by `#[path]`.

use std::ops::Range;

use super::excerpt;

/// Separates two excerpts that are not contiguous.
pub const GAP: &str = "--\n";

/// A line the matcher matched on its own.
pub struct Hit {
    /// 1-based line number.
    pub number: usize,
    /// Byte range of the line in the file, without its newline.
    pub line: Range<usize>,
    /// The match, relative to the line's start.
    pub at: Range<usize>,
}

/// What one match adds to the result.
pub struct Unit {
    pub text: String,
    /// First and last line numbers shown.
    pub first: usize,
    pub last: usize,
    /// Context lines in `text`.
    pub context: usize,
}

/// The unit of `hits[i]`, with up to `context` lines on each side. Lines up to `shown_to` were
/// already shown; `hits[i + 1]`, when present, is the next match (shown or not), so trailing
/// context never repeats a matching line.
pub fn unit(
    shown: &str,
    bytes: &[u8],
    hits: &[Hit],
    i: usize,
    context: usize,
    shown_to: usize,
) -> Unit {
    let hit = &hits[i];
    let first = hit.number.saturating_sub(context).max(shown_to + 1).max(1);
    let mut before = Vec::with_capacity(hit.number - first);
    let mut start = hit.line.start;
    // Line n has n - 1 lines before it and `first` is at least 1, so `start` stays above 0.
    for _ in first..hit.number {
        let end = start - 1;
        start = memchr::memrchr(b'\n', &bytes[..end]).map_or(0, |p| p + 1);
        before.push(start..end);
    }
    let limit = match hits.get(i + 1) {
        Some(next) => (hit.number + context).min(next.number - 1),
        None => hit.number + context,
    };
    let mut after = Vec::new();
    let mut end = hit.line.end;
    while hit.number + after.len() < limit && end + 1 < bytes.len() {
        let start = end + 1;
        end = memchr::memchr(b'\n', &bytes[start..]).map_or(bytes.len(), |p| start + p);
        after.push(start..end);
    }
    let mut text = String::new();
    let mut push = |number: usize, mark: char, range: &Range<usize>, at: Range<usize>| {
        let line = excerpt::show(&bytes[range.clone()], at);
        text.push_str(&format!("{shown}{mark}{number}{mark} {line}\n"));
    };
    for (k, range) in before.iter().rev().enumerate() {
        push(first + k, '-', range, 0..0);
    }
    push(hit.number, ':', &hit.line, hit.at.clone());
    for (k, range) in after.iter().enumerate() {
        push(hit.number + 1 + k, '-', range, 0..0);
    }
    Unit {
        text,
        first,
        last: hit.number + after.len(),
        context: before.len() + after.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hits of `needle` in `text`, as the search finds them.
    fn hits(text: &str, needle: &str) -> Vec<Hit> {
        let mut at = 0;
        text.split('\n')
            .enumerate()
            .filter_map(|(n, line)| {
                let start = at;
                at += line.len() + 1;
                let found = line.find(needle)?;
                Some(Hit {
                    number: n + 1,
                    line: start..start + line.len(),
                    at: found..found + needle.len(),
                })
            })
            .collect()
    }

    fn render(text: &str, needle: &str, context: usize) -> String {
        let hits = hits(text, needle);
        let mut out = String::new();
        let mut shown_to = 0;
        for i in 0..hits.len() {
            let unit = unit("f", text.as_bytes(), &hits, i, context, shown_to);
            if shown_to > 0 && unit.first > shown_to + 1 {
                out.push_str(GAP);
            }
            out.push_str(&unit.text);
            shown_to = unit.last;
        }
        out
    }

    #[test]
    fn overlapping_excerpts_merge_and_distant_ones_are_separated() {
        let text = "1\n2 x\n3\n4 x\n5\n6\n7\n8\n9 x\n10\n";
        assert_eq!(
            render(text, "x", 1),
            "f-1- 1\nf:2: 2 x\nf-3- 3\nf:4: 4 x\nf-5- 5\n--\nf-8- 8\nf:9: 9 x\nf-10- 10\n"
        );
        // Adjacent excerpts (5..7 and 8..10) are contiguous: no separator.
        assert_eq!(
            render(text, "x", 2),
            "f-1- 1\nf:2: 2 x\nf-3- 3\nf:4: 4 x\nf-5- 5\nf-6- 6\nf-7- 7\nf-8- 8\nf:9: 9 x\nf-10- 10\n"
        );
    }

    #[test]
    fn context_stops_at_the_file_edges() {
        assert_eq!(render("x\nb", "x", 3), "f:1: x\nf-2- b\n");
        assert_eq!(render("a\nx\n", "x", 3), "f-1- a\nf:2: x\n");
        assert_eq!(
            render("a\r\nx\r\nb\r\n", "x", 1),
            "f-1- a\nf:2: x\nf-3- b\n"
        );
        assert_eq!(render("a\nx\nb\n", "x", 0), "f:2: x\n");
    }

    #[test]
    fn trailing_context_never_shows_the_next_match_as_context() {
        let text = "x\ny\nx\n";
        let all = hits(text, "x");
        // As when the second match is past `max_matches`: it is not shown at all.
        let unit = unit("f", text.as_bytes(), &all, 0, 5, 0);
        assert_eq!(unit.text, "f:1: x\nf-2- y\n");
        assert_eq!((unit.first, unit.last, unit.context), (1, 2, 1));
    }
}
