use super::*;

// ---- painting ---------------------------------------------------------------

pub(super) struct PaintCell {
    col: usize,
    line: usize,
    ch: char,
    /// Combining marks stored with the base character (rare, so boxed).
    marks: Option<Box<[char]>>,
    fg: Hsla,
    bg: Option<Hsla>,
    flags: Flags,
}

pub(super) struct Snapshot {
    cells: Vec<PaintCell>,
    cursor: Option<(usize, usize, CursorShape, bool)>,
}

/// Search matches to paint, and which one is current.
#[derive(Clone, Default)]
pub(super) struct Highlights {
    pub(super) matches: Rc<Vec<Match>>,
    pub(super) current: Option<usize>,
}

pub(super) fn snapshot(core: &Core, pal: &Palette, focused: bool, hl: &Highlights) -> Snapshot {
    core.with_term(|term| {
        let content = term.renderable_content();
        let colors = content.colors;
        let offset = content.display_offset as i32;
        let selection = content.selection;
        let mut cells = Vec::with_capacity(term.columns() * term.screen_lines());
        for indexed in content.display_iter {
            let cell = indexed.cell;
            let line = indexed.point.line.0 + offset;
            if line < 0 {
                continue;
            }
            let bold = cell.flags.contains(Flags::BOLD);
            let mut fg = pal.resolve(cell.fg, colors, bold);
            let mut bg = match cell.bg {
                AnsiColor::Named(NamedColor::Background) => None,
                other => Some(pal.resolve(other, colors, false)),
            };
            if cell.flags.contains(Flags::INVERSE) {
                let old_bg = bg.unwrap_or(pal.bg);
                bg = Some(fg);
                fg = old_bg;
            }
            if cell.flags.contains(Flags::DIM) {
                fg = fg.opacity(0.7);
            }
            if cell.flags.contains(Flags::HIDDEN) {
                fg = bg.unwrap_or(pal.bg);
            }
            if selection.is_some_and(|s| s.contains(indexed.point)) {
                bg = Some(match bg {
                    Some(b) => b.blend(pal.selection),
                    None => pal.bg.blend(pal.selection),
                });
            }
            cells.push(PaintCell {
                col: indexed.point.column.0,
                line: line as usize,
                ch: cell.c,
                marks: cell.zerowidth().map(Box::from),
                fg,
                bg,
                flags: cell.flags,
            });
        }
        let (columns, rows) = (term.columns(), term.screen_lines() as i32);
        // `hl.matches` is sorted by `line` ascending; binary-search to the first visible row.
        let start = hl.matches.partition_point(|m| m.line + offset < 0);
        for (i, m) in hl.matches.iter().enumerate().skip(start) {
            let line = m.line + offset;
            if line >= rows {
                break;
            }
            let current = hl.current == Some(i);
            for col in m.col..(m.col + m.cells).min(columns) {
                if let Some(c) = cells
                    .get_mut(line as usize * columns + col)
                    .filter(|c| c.line == line as usize && c.col == col)
                {
                    c.bg = Some(if current {
                        pal.find_current
                    } else {
                        c.bg.unwrap_or(pal.bg).blend(pal.find)
                    });
                    if current {
                        c.fg = pal.bg;
                    }
                }
            }
        }
        let mut cursor = None;
        if content.mode.contains(TermMode::SHOW_CURSOR) {
            let p = content.cursor.point;
            let line = p.line.0 + offset;
            if line >= 0
                && (line as usize) < term.screen_lines()
                && content.cursor.shape != CursorShape::Hidden
            {
                let wide = cells
                    .get(line as usize * columns + p.column.0)
                    .is_some_and(|c| {
                        c.line == line as usize
                            && c.col == p.column.0
                            && c.flags.contains(Flags::WIDE_CHAR)
                    });
                cursor = Some((p.column.0, line as usize, content.cursor.shape, wide));
            }
        }
        // A block cursor repaints its glyph in the background color for contrast.
        if let (Some((col, line, CursorShape::Block, _)), true) = (cursor, focused) {
            if let Some(c) = cells
                .get_mut(line * columns + col)
                .filter(|c| c.line == line && c.col == col)
            {
                c.fg = pal.bg;
            }
        }
        Snapshot { cells, cursor }
    })
}

pub(super) fn paint_grid(
    core: &Core,
    pal: &Palette,
    focused: bool,
    hl: &Highlights,
    l: Layout,
    family: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let snap = snapshot(core, pal, focused, hl);
    let (cw, ch) = (px(l.cell_w), px(l.cell_h));
    let at = |col: usize, line: usize| {
        point(l.origin.x + cw * col as f32, l.origin.y + ch * line as f32)
    };
    let font_size = px(FONT_SIZE);

    // Backgrounds, merged per row into spans of one color.
    let mut span: Option<(usize, usize, usize, Hsla)> = None; // line, start col, end col (exclusive), color
    let flush = |span: &mut Option<(usize, usize, usize, Hsla)>, window: &mut Window| {
        if let Some((line, a, b, color)) = span.take() {
            let o = at(a, line);
            window.paint_quad(fill(
                gpui_kit::Bounds {
                    origin: o,
                    size: size(cw * (b - a) as f32, ch),
                },
                color,
            ));
        }
    };
    for c in &snap.cells {
        match (c.bg, span) {
            (Some(color), Some((line, a, b, sc)))
                if line == c.line && b == c.col && sc == color =>
            {
                span = Some((line, a, c.col + 1, sc));
            }
            (Some(color), _) => {
                flush(&mut span, window);
                span = Some((c.line, c.col, c.col + 1, color));
            }
            (None, _) => flush(&mut span, window),
        }
    }
    flush(&mut span, window);

    // Cursor body goes under the text so a block cursor reads as an inverted cell.
    if let Some((col, line, shape, wide)) = snap.cursor {
        let w = if wide { cw * 2. } else { cw };
        let o = at(col, line);
        let color = pal.cursor;
        let bounds = |x: Pixels, y: Pixels, w: Pixels, h: Pixels| gpui_kit::Bounds {
            origin: point(x, y),
            size: size(w, h),
        };
        let t = px(1.5);
        match (shape, focused) {
            (CursorShape::Block, true) => window.paint_quad(fill(bounds(o.x, o.y, w, ch), color)),
            (CursorShape::Underline, _) => {
                window.paint_quad(fill(bounds(o.x, o.y + ch - t * 1.5, w, t * 1.5), color))
            }
            (CursorShape::Beam, _) => window.paint_quad(fill(bounds(o.x, o.y, t * 1.5, ch), color)),
            // Unfocused (or hollow) block: outline only, so it is clear where input will not go.
            _ => {
                window.paint_quad(fill(bounds(o.x, o.y, w, t), color));
                window.paint_quad(fill(bounds(o.x, o.y + ch - t, w, t), color));
                window.paint_quad(fill(bounds(o.x, o.y, t, ch), color));
                window.paint_quad(fill(bounds(o.x + w - t, o.y, t, ch), color));
            }
        }
    }

    // Text: contiguous cells with one style become one shaped run, pinned to the cell grid.
    struct Run {
        line: usize,
        col: usize,
        cells: usize,
        text: String,
        fg: Hsla,
        flags: Flags,
        width_cells: usize,
    }
    let style_mask = Flags::BOLD | Flags::ITALIC | Flags::ALL_UNDERLINES | Flags::STRIKEOUT;
    let mut runs: Vec<Run> = Vec::new();
    for c in &snap.cells {
        if c.flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        let wide = c.flags.contains(Flags::WIDE_CHAR);
        let blank = c.ch == ' ' || c.ch == '\0';
        let ch = if blank { ' ' } else { c.ch };
        let flags = c.flags & style_mask;
        if let Some(r) = runs.last_mut() {
            if !wide
                && r.width_cells == 1
                && r.line == c.line
                && r.col + r.cells == c.col
                && r.fg == c.fg
                && r.flags == flags
            {
                r.text.push(ch);
                r.text.extend(c.marks.iter().flat_map(|m| m.iter()));
                r.cells += 1;
                continue;
            }
        }
        let mut text = String::with_capacity(if wide { 4 } else { 16 });
        text.push(ch);
        if let Some(marks) = &c.marks {
            text.extend(marks.iter().copied());
        }
        runs.push(Run {
            line: c.line,
            col: c.col,
            cells: if wide { 2 } else { 1 },
            text,
            fg: c.fg,
            flags,
            width_cells: if wide { 2 } else { 1 },
        });
    }
    let mono_features = super::literal_mono_features();
    for mut r in runs {
        let decorated = r.flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
        if !decorated {
            // Trailing spaces are invisible without underline/strikethrough; trimming them avoids
            // shaping and caching blank cell tails across wide terminals.
            let trimmed_len = r.text.trim_end_matches(' ').len();
            if trimmed_len == 0 {
                continue;
            }
            r.text.truncate(trimmed_len);
        }
        let mut f = font(family.clone());
        f.features = mono_features.clone();
        if r.flags.contains(Flags::BOLD) {
            f.weight = gpui_kit::FontWeight::BOLD;
        }
        if r.flags.contains(Flags::ITALIC) {
            f.style = gpui_kit::FontStyle::Italic;
        }
        let run = TextRun {
            len: r.text.len(),
            font: f,
            color: r.fg,
            background_color: None,
            underline: r
                .flags
                .intersects(Flags::ALL_UNDERLINES)
                .then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(r.fg),
                    wavy: r.flags.contains(Flags::UNDERCURL),
                }),
            strikethrough: r
                .flags
                .contains(Flags::STRIKEOUT)
                .then(|| StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(r.fg),
                }),
        };
        let force = cw * r.width_cells as f32;
        let shaped = window
            .text_system()
            .shape_line(r.text.into(), font_size, &[run], Some(force));
        shaped
            .paint(at(r.col, r.line), ch, TextAlign::Left, None, window, cx)
            .ok();
    }
}

#[cfg(test)]
#[path = "paint/marks_tests.rs"]
mod marks_tests;
