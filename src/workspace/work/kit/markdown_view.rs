//! One Markdown block of a model response as native GPUI text. Every block is plain styled
//! text: nothing in model output becomes a link, a button or anything that acts.

use gpui_kit::{
    FontStyle, FontWeight, IntoElement, ParentElement as _, SharedString, Styled as _, StyledText,
    TextRun, div, font, px,
};

use super::code_block::code_block;
use crate::ui::theme::UiTheme;
use crate::work::markdown::{Block, Marker, Span, spans};

/// Inline text: strong, emphasis and code spans as runs of one shaped line set.
pub(in super::super) fn rich_text(text: &str, theme: &UiTheme) -> StyledText {
    let mut shown = String::new();
    let mut runs = Vec::new();
    let base = font(theme.fonts.body.clone());
    for span in spans(text) {
        let (piece, mut f, background) = match span {
            Span::Text(t) => (t, base.clone(), None),
            Span::Strong(t) => (t, gpui_kit::Font { weight: FontWeight::SEMIBOLD, ..base.clone() }, None),
            Span::Emph(t) => (t, gpui_kit::Font { style: FontStyle::Italic, ..base.clone() }, None),
            Span::Code(t) => {
                let mut mono = font(theme.fonts.mono.clone());
                mono.features = crate::terminal_view::literal_mono_features();
                (t, mono, Some(theme.colors.muted.into()))
            }
        };
        if piece.is_empty() {
            continue;
        }
        f.fallbacks = None;
        runs.push(TextRun {
            len: piece.len(),
            font: f,
            color: theme.colors.foreground.into(),
            background_color: background,
            underline: None,
            strikethrough: None,
        });
        shown.push_str(&piece);
    }
    StyledText::new(SharedString::from(shown)).with_runs(runs)
}

/// A block; `part` selects the code lines of a long code block drawn as several rows.
pub(in super::super) fn markdown_block(block: &Block, part: usize, theme: &UiTheme) -> gpui_kit::AnyElement {
    let body = || div().text_size(theme.text(13.)).line_height(theme.text(20.)).text_color(theme.colors.foreground);
    match block {
        Block::Heading { level, text } => {
            let size = match level {
                1 => 17.,
                2 => 15.,
                _ => 13.,
            };
            body()
                .pt(theme.space(1.))
                .text_size(theme.text(size))
                .font_weight(FontWeight::SEMIBOLD)
                .child(rich_text(text, theme))
                .into_any_element()
        }
        Block::Paragraph(text) => body().child(rich_text(text, theme)).into_any_element(),
        Block::Quote(text) => body()
            .pl(theme.space(3.))
            .border_l_2()
            .border_color(theme.colors.border)
            .text_color(theme.colors.muted_foreground)
            .child(rich_text(text, theme))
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
                .child(div().flex_none().min_w(px(14.)).text_color(theme.colors.muted_foreground).child(mark))
                .child(div().flex_1().min_w_0().child(rich_text(text, theme)))
                .into_any_element()
        }
        Block::Code { lang, lines, closed } => code_block(lang, lines, part, *closed, theme).into_any_element(),
        Block::Rule => div().py(theme.space(2.)).child(div().h(px(1.)).bg(theme.colors.border)).into_any_element(),
    }
}
