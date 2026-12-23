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

#[derive(Default)]
pub(super) struct Snapshot {
    cells: Vec<PaintCell>,
    cursor: Option<(usize, usize, CursorShape, bool)>,
}

/// Reusable per-view scratch buffers so painting allocates almost nothing per frame.
#[derive(Default)]
pub(super) struct PaintScratch {
    snap: Snapshot,
    run_text: String,
}

/// Search matches to paint, and which one is current.
#[derive(Clone, Default)]
pub(super) struct Highlights {
    pub(super) matches: Rc<Vec<Match>>,
    pub(super) current: Option<usize>,
}

#[cfg(test)]
pub(super) fn snapshot(core: &Core, pal: &Palette, focused: bool, hl: &Highlights) -> Snapshot {
    let mut snap = Snapshot::default();
    snapshot_into(core, pal, focused, hl, &mut snap);
    snap
}

fn snapshot_into(
    core: &Core,
    pal: &Palette,
    focused: bool,
    hl: &Highlights,
    snap: &mut Snapshot,
) {
    core.with_term(|term| {
        let content = term.renderable_content();
        let colors = content.colors;
        let offset = content.display_offset as i32;
        let selection = content.selection;
        let (columns, rows) = (term.columns(), term.screen_lines() as i32);
        let cells = &mut snap.cells;
        cells.clear();
        let needed = columns * term.screen_lines();
        if cells.capacity() < needed {
            cells.reserve(needed - cells.capacity());
        }
        // Most adjacent cells share the exact same fg/bg/bold triple; cache the last resolved pair.
        let mut last_fg: Option<(AnsiColor, bool, Hsla)> = None;
        let mut last_bg: Option<(AnsiColor, Option<Hsla>)> = None;
        for indexed in content.display_iter {
            let cell = indexed.cell;
            let line = indexed.point.line.0 + offset;
            if line < 0 {
                continue;
            }
            let bold = cell.flags.contains(Flags::BOLD);
            let mut fg = match last_fg {
                Some((c, b, resolved)) if c == cell.fg && b == bold => resolved,
                _ => {
                    let resolved = pal.resolve(cell.fg, colors, bold);
                    last_fg = Some((cell.fg, bold, resolved));
                    resolved
                }
            };
            let mut bg = match last_bg {
                Some((c, resolved)) if c == cell.bg => resolved,
                _ => {
                    let resolved = match cell.bg {
                        AnsiColor::Named(NamedColor::Background) => None,
                        other => Some(pal.resolve(other, colors, false)),
                    };
                    last_bg = Some((cell.bg, resolved));
                    resolved
                }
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
        snap.cursor = cursor;
    });
}

pub(super) struct PaintTarget {
    pub(super) core: Arc<Core>,
    pub(super) pal: Palette,
    pub(super) focused: bool,
    pub(super) hl: Highlights,
    pub(super) family: SharedString,
    pub(super) scratch: Rc<std::cell::RefCell<PaintScratch>>,
}

pub(super) fn paint_grid(target: &PaintTarget, l: Layout, window: &mut Window, cx: &mut App) {
    let mut scratch = target.scratch.borrow_mut();
    let scratch = &mut *scratch;
    snapshot_into(
        &target.core,
        &target.pal,
        target.focused,
        &target.hl,
        &mut scratch.snap,
    );
    let snap = &scratch.snap;
    let (cw, ch) = (px(l.cell_w), px(l.cell_h));
    let at = |col: usize, line: usize| {
        point(l.origin.x + cw * col as f32, l.origin.y + ch * line as f32)
    };
    let font_size = px(FONT_SIZE);

    // Backgrounds, merged per row into spans of one color.
    let mut span: Option<(usize, usize, usize, Hsla)> = None; // line, start col, end col (exclusive), color
    let flush_bg = |span: &mut Option<(usize, usize, usize, Hsla)>, window: &mut Window| {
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
                flush_bg(&mut span, window);
                span = Some((c.line, c.col, c.col + 1, color));
            }
            (None, _) => flush_bg(&mut span, window),
        }
    }
    flush_bg(&mut span, window);

    // Cursor body goes under the text so a block cursor reads as an inverted cell.
    if let Some((col, line, shape, wide)) = snap.cursor {
        let w = if wide { cw * 2. } else { cw };
        let o = at(col, line);
        let color = target.pal.cursor;
        let bounds = |x: Pixels, y: Pixels, w: Pixels, h: Pixels| gpui_kit::Bounds {
            origin: point(x, y),
            size: size(w, h),
        };
        let t = px(1.5);
        match (shape, target.focused) {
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

    // Text: stream contiguous cells with one style directly into a reusable buffer and paint
    // without allocating a `Vec<Run>` or per-run `Font`/`FontFeatures` from scratch.
    let style_mask = Flags::BOLD | Flags::ITALIC | Flags::ALL_UNDERLINES | Flags::STRIKEOUT;
    let mut base_font = font(target.family.clone());
    base_font.features = super::literal_mono_features();

    let run_text = &mut scratch.run_text;
    run_text.clear();
    let mut active: Option<(usize, usize, usize, Hsla, Flags, usize)> = None; // line, col, cells, fg, flags, width_cells

    let flush_run = |active: &mut Option<(usize, usize, usize, Hsla, Flags, usize)>,
                     run_text: &mut String,
                     window: &mut Window,
                     cx: &mut App| {
        let Some((line, col, _cells, fg, flags, width_cells)) = active.take() else {
            return;
        };
        let decorated = flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
        if !decorated {
            // Trailing spaces are invisible without underline/strikethrough; trimming them avoids
            // shaping and caching blank cell tails across wide terminals.
            let trimmed_len = run_text.trim_end_matches(' ').len();
            if trimmed_len == 0 {
                run_text.clear();
                return;
            }
            run_text.truncate(trimmed_len);
        }
        let mut f = base_font.clone();
        if flags.contains(Flags::BOLD) {
            f.weight = gpui_kit::FontWeight::BOLD;
        }
        if flags.contains(Flags::ITALIC) {
            f.style = gpui_kit::FontStyle::Italic;
        }
        let len = run_text.len();
        let text: SharedString = run_text.as_str().to_owned().into();
        let run = TextRun {
            len,
            font: f,
            color: fg,
            background_color: None,
            underline: flags
                .intersects(Flags::ALL_UNDERLINES)
                .then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(fg),
                    wavy: flags.contains(Flags::UNDERCURL),
                }),
            strikethrough: flags
                .contains(Flags::STRIKEOUT)
                .then(|| StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(fg),
                }),
        };
        let force = cw * width_cells as f32;
        let shaped = window
            .text_system()
            .shape_line(text, font_size, &[run], Some(force));
        shaped
            .paint(at(col, line), ch, TextAlign::Left, None, window, cx)
            .ok();
        run_text.clear();
    };

    for c in &snap.cells {
        if c.flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        let wide = c.flags.contains(Flags::WIDE_CHAR);
        let ch = if c.ch == ' ' || c.ch == '\0' { ' ' } else { c.ch };
        let flags = c.flags & style_mask;
        if let Some((r_line, r_col, r_cells, r_fg, r_flags, r_w)) = active.as_mut()
            && !wide
            && *r_w == 1
            && *r_line == c.line
            && *r_col + *r_cells == c.col
            && *r_fg == c.fg
            && *r_flags == flags
        {
            run_text.push(ch);
            if let Some(marks) = &c.marks {
                run_text.extend(marks.iter().copied());
            }
            *r_cells += 1;
            continue;
        }
        flush_run(&mut active, run_text, window, cx);
        run_text.push(ch);
        if let Some(marks) = &c.marks {
            run_text.extend(marks.iter().copied());
        }
        let width_cells = if wide { 2 } else { 1 };
        active = Some((c.line, c.col, width_cells, c.fg, flags, width_cells));
    }
    flush_run(&mut active, run_text, window, cx);
}

#[cfg(test)]
#[path = "paint/marks_tests.rs"]
mod marks_tests;
