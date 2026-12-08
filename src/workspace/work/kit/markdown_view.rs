//! One Markdown block of a model response as native, selectable GPUI text.
//!
//! Supports headings, paragraphs, lists, quotes, rules, GFM tables, syntax-highlighted code
//! blocks, inline code, strong, emphasis, strikethrough and safe clickable links.

use gpui_kit::{
    ElementId, FontStyle, FontWeight, IntoElement, ParentElement as _, SharedString,
    StrikethroughStyle, Styled as _, TextRun, UnderlineStyle, div, font,
    prelude::FluentBuilder as _, px,
};

use super::code_block::code_block;
use super::selectable_rich_text::{LinkRange, SelectableRichText};
use crate::ui::theme::UiTheme;
use crate::work::markdown::{Align, Block, Marker, Span, spans};

/// Selectable inline text with rich runs (strong, emphasis, strikethrough, inline code) and
/// clickable external links.
fn rich_text(
    id: impl Into<ElementId>,
    text: &str,
    order: u64,
    base_color: gpui_kit::Rgba,
    theme: &UiTheme,
) -> SelectableRichText {
    let mut shown = String::new();
    let mut runs = Vec::new();
    let mut links = Vec::new();
    let base = font(theme.fonts.body.clone());
    let link_color = theme.colors.link.unwrap_or(theme.colors.info);

    for span in spans(text) {
        let (piece, mut f, color, background, underline, strikethrough, url) = match span {
            Span::Text(t) => (t, base.clone(), base_color, None, None, None, None),
            Span::Strong(t) => (
                t,
                gpui_kit::Font {
                    weight: FontWeight::SEMIBOLD,
                    ..base.clone()
                },
                base_color,
                None,
                None,
                None,
                None,
            ),
            Span::Emph(t) => (
                t,
                gpui_kit::Font {
                    style: FontStyle::Italic,
                    ..base.clone()
                },
                base_color,
                None,
                None,
                None,
                None,
            ),
            Span::Strike(t) => (
                t,
                base.clone(),
                theme.colors.muted_foreground,
                None,
                None,
                Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(theme.colors.muted_foreground.into()),
                }),
                None,
            ),
            Span::Code(t) => {
                let mut mono = font(theme.fonts.mono.clone());
                mono.features = crate::terminal_view::literal_mono_features();
                (
                    t,
                    mono,
                    theme.colors.foreground,
                    Some(theme.colors.muted.into()),
                    None,
                    None,
                    None,
                )
            }
            Span::Link { text, url } => (
                text,
                base.clone(),
                link_color,
                None,
                Some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(link_color.opacity(0.7).into()),
                    wavy: false,
                }),
                None,
                Some(url),
            ),
        };
        if piece.is_empty() {
            continue;
        }
        let start = shown.len();
        f.fallbacks = None;
        runs.push(TextRun {
            len: piece.len(),
            font: f,
            color: color.into(),
            background_color: background,
            underline,
            strikethrough,
        });
        shown.push_str(&piece);
        if let Some(url) = url {
            links.push(LinkRange {
                range: start..shown.len(),
                url: SharedString::from(url),
            });
        }
    }
    SelectableRichText::new(id, SharedString::from(shown), runs)
        .links(links)
        .document_order(order)
}

/// A block; `part` selects the code lines of a long code block drawn as several rows, and
/// `row_ix` provides a stable element identity and reading order for text selection.
pub(in super::super) fn markdown_block(
    block: &Block,
    part: usize,
    row_ix: usize,
    theme: &UiTheme,
) -> gpui_kit::AnyElement {
    let base_order = (row_ix as u64) * 1000;
    let body = || {
        div()
            .text_size(theme.text(13.))
            .line_height(theme.text(20.))
            .text_color(theme.colors.foreground)
    };
    match block {
        Block::Heading { level, text } => {
            let size = match level {
                1 => 17.,
                2 => 15.,
                _ => 13.,
            };
            body()
                .pt(theme.space(1.5))
                .text_size(theme.text(size))
                .font_weight(FontWeight::SEMIBOLD)
                .child(rich_text(
                    ("md-heading", row_ix),
                    text,
                    base_order,
                    theme.colors.foreground,
                    theme,
                ))
                .into_any_element()
        }
        Block::Paragraph(text) => body()
            .child(rich_text(
                ("md-para", row_ix),
                text,
                base_order,
                theme.colors.foreground,
                theme,
            ))
            .into_any_element(),
        Block::Quote(text) => body()
            .pl(theme.space(3.))
            .border_l_2()
            .border_color(theme.colors.border)
            .text_color(theme.colors.muted_foreground)
            .child(rich_text(
                ("md-quote", row_ix),
                text,
                base_order,
                theme.colors.muted_foreground,
                theme,
            ))
            .into_any_element(),
        Block::Item { marker, depth, text } => {
            let mark: SharedString = match marker {
                Marker::Bullet => "•".into(),
                Marker::Number(n) => format!("{n}.").into(),
            };
            body()
                .flex()
                .gap(theme.space(2.))
                .pl(px(16. * *depth as f32))
                .child(
                    div()
                        .flex_none()
                        .min_w(px(14.))
                        .text_color(theme.colors.muted_foreground)
                        .child(mark),
                )
                .child(div().flex_1().min_w_0().child(rich_text(
                    ("md-item", row_ix),
                    text,
                    base_order,
                    theme.colors.foreground,
                    theme,
                )))
                .into_any_element()
        }
        Block::Table {
            headers,
            alignments,
            rows,
        } => render_table(headers, alignments, rows, row_ix, base_order, theme).into_any_element(),
        Block::Code {
            lang,
            lines,
            closed,
        } => code_block(lang, lines, part, *closed, row_ix, theme).into_any_element(),
        Block::Rule => div()
            .py(theme.space(2.))
            .child(div().h(px(1.)).bg(theme.colors.border))
            .into_any_element(),
    }
}

fn render_table(
    headers: &[String],
    alignments: &[Align],
    rows: &[Vec<String>],
    row_ix: usize,
    base_order: u64,
    theme: &UiTheme,
) -> gpui_kit::Div {
    let cols = headers.len().max(1);
    let align_cell = |el: gpui_kit::Div, col: usize| match alignments.get(col).copied().unwrap_or_default() {
        Align::Left => el.justify_start(),
        Align::Center => el.justify_center(),
        Align::Right => el.justify_end(),
    };

    let mut header_row = div()
        .w_full()
        .flex()
        .bg(theme.colors.muted.opacity(0.65))
        .border_b_1()
        .border_color(theme.colors.border)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(theme.text(12.))
        .line_height(theme.text(18.));
    for (c, cell) in headers.iter().enumerate() {
        let cell_id = row_ix * 10_000 + c;
        let inner = div()
            .flex_1()
            .min_w_0()
            .flex()
            .px(theme.space(2.5))
            .py(theme.space(1.5))
            .when(c > 0, |el| el.border_l_1().border_color(theme.colors.border.opacity(0.5)))
            .child(rich_text(
                ("md-th", cell_id),
                cell,
                base_order + c as u64,
                theme.colors.foreground,
                theme,
            ));
        header_row = header_row.child(align_cell(inner, c));
    }

    let mut table = div()
        .w_full()
        .my(theme.space(1.))
        .flex()
        .flex_col()
        .rounded(theme.radius.md)
        .border_1()
        .border_color(theme.colors.border)
        .overflow_hidden()
        .child(header_row);

    for (r, row) in rows.iter().enumerate() {
        let mut tr = div()
            .w_full()
            .flex()
            .text_size(theme.text(12.5))
            .line_height(theme.text(19.))
            .when(r > 0, |el| el.border_t_1().border_color(theme.colors.border.opacity(0.5)))
            .when(r % 2 == 1, |el| el.bg(theme.colors.muted.opacity(0.22)));
        for c in 0..cols {
            let cell = row.get(c).map(String::as_str).unwrap_or("");
            let cell_id = row_ix * 10_000 + (r + 1) * 64 + c;
            let order = base_order + ((r + 1) * cols + c) as u64;
            let inner = div()
                .flex_1()
                .min_w_0()
                .flex()
                .px(theme.space(2.5))
                .py(theme.space(1.5))
                .when(c > 0, |el| el.border_l_1().border_color(theme.colors.border.opacity(0.4)))
                .child(rich_text(
                    ("md-td", cell_id),
                    cell,
                    order,
                    theme.colors.foreground,
                    theme,
                ));
            tr = tr.child(align_cell(inner, c));
        }
        table = table.child(tr);
    }
    table
}
