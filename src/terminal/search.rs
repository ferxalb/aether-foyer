use super::*;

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
        let fold = |c: char| {
            if exact {
                c
            } else {
                c.to_lowercase().next().unwrap_or(c)
            }
        };
        let needle: Vec<char> = query.chars().map(fold).collect();
        self.with_term(|t| {
            let mut out = Vec::new();
            let columns = t.columns();
            let (mut chars, mut at): (Vec<char>, Vec<(usize, usize)>) = (Vec::new(), Vec::new());
            for line in t.topmost_line().0..=t.bottommost_line().0 {
                chars.clear();
                at.clear();
                let row = &t.grid()[Line(line)];
                // Blank tails cannot start a match; keep `needle.len()` of them for queries
                // that end in spaces. Most history rows are mostly blank.
                let used = (0..columns)
                    .rev()
                    .find(|&c| !matches!(row[Column(c)].c, ' ' | '\0'))
                    .map_or(0, |c| c + 1);
                for col in 0..(used + needle.len()).min(columns) {
                    let cell = &row[Column(col)];
                    if cell
                        .flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                    {
                        continue;
                    }
                    let c = if cell.c == '\0' { ' ' } else { cell.c };
                    chars.push(fold(c));
                    at.push((
                        col,
                        if cell.flags.contains(Flags::WIDE_CHAR) {
                            2
                        } else {
                            1
                        },
                    ));
                }
                if chars.len() < needle.len() {
                    continue;
                }
                let mut i = 0;
                while i + needle.len() <= chars.len() {
                    if chars[i..i + needle.len()] == needle[..] {
                        let (start, _) = at[i];
                        let (last, width) = at[i + needle.len() - 1];
                        out.push(Match {
                            line,
                            col: start,
                            cells: last + width - start,
                        });
                        if out.len() >= MAX_MATCHES {
                            return out;
                        }
                        i += needle.len();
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
