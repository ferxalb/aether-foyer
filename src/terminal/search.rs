use super::*;

#[inline]
fn fold_char(c: char, exact: bool) -> char {
    if exact {
        c
    } else if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

impl Core {
    /// Finds `query` in scrollback and on screen, oldest first. Lower-case queries ignore case;
    /// a query with a capital letter is exact. Matches never span a wrapped line.
    pub fn search(&self, query: &str) -> Vec<Match> {
        use alacritty_terminal::{
            index::{Column, Line},
            term::cell::Flags,
        };
        if query.is_empty() {
            return Vec::new();
        }
        let exact = query.chars().any(char::is_uppercase);
        let needle: Vec<char> = query.chars().map(|c| fold_char(c, exact)).collect();
        let needle_len = needle.len();
        let first = needle[0];
        let query_has_space = needle.contains(&' ');
        self.with_term(|t| {
            let mut out = Vec::new();
            let columns = t.columns();
            if columns < needle_len {
                return out;
            }
            let mut chars: Vec<char> = Vec::with_capacity(columns);
            let mut at: Vec<(usize, u8)> = Vec::with_capacity(columns);
            for line in t.topmost_line().0..=t.bottommost_line().0 {
                let row = &t.grid()[Line(line)];
                // Blank tails cannot start a match; keep `needle_len` of them for queries
                // that end in spaces. Most history rows are mostly blank.
                let used = (0..columns)
                    .rev()
                    .find(|&c| !matches!(row[Column(c)].c, ' ' | '\0'))
                    .map_or(0, |c| c + 1);
                if used == 0 && !query_has_space {
                    continue;
                }
                let end_col = (used + needle_len).min(columns);
                if end_col < needle_len {
                    continue;
                }
                chars.clear();
                at.clear();
                let mut saw_first = false;
                for col in 0..end_col {
                    let cell = &row[Column(col)];
                    if cell
                        .flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                    {
                        continue;
                    }
                    let c = if cell.c == '\0' { ' ' } else { cell.c };
                    let fc = fold_char(c, exact);
                    if fc == first {
                        saw_first = true;
                    }
                    chars.push(fc);
                    at.push((
                        col,
                        if cell.flags.contains(Flags::WIDE_CHAR) {
                            2
                        } else {
                            1
                        },
                    ));
                }
                if !saw_first || chars.len() < needle_len {
                    continue;
                }
                let mut i = 0;
                let last_start = chars.len() - needle_len;
                while i <= last_start {
                    if chars[i] == first && chars[i + 1..i + needle_len] == needle[1..] {
                        let (start, _) = at[i];
                        let (last, width) = at[i + needle_len - 1];
                        out.push(Match {
                            line,
                            col: start,
                            cells: last + usize::from(width) - start,
                        });
                        if out.len() >= MAX_MATCHES {
                            return out;
                        }
                        i += needle_len;
                    } else {
                        i += 1;
                    }
                }
            }
            out
        })
    }

    /// Scrolls the view so grid `line` is visible, centered when it has to move.
    pub fn reveal(&self, line: i32) {
        use alacritty_terminal::grid::Scroll;
        self.with_term(|t| {
            let rows = t.screen_lines() as i32;
            let offset = t.grid().display_offset() as i32;
            let shown = line + offset;
            if (0..rows).contains(&shown) {
                return;
            }
            let history = t.history_size() as i32;
            let want = (rows / 2 - line).clamp(0, history);
            t.scroll_display(Scroll::Delta(want - offset));
        });
    }
}
