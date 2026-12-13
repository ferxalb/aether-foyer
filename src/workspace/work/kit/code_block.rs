//! Syntax-highlighted, selectable code blocks on the muted surface. A long block is drawn as
//! several timeline rows (`part`); the first carries the language badge and a Copy button, which
//! copies the whole block.

use gpui_kit::{
    ClipboardItem, Font, FontStyle, ParentElement as _, Rgba, Styled as _, TextRun, div, font,
    prelude::FluentBuilder as _, rgb,
};

use super::super::timeline::rows::CODE_CHUNK;
use super::super::view::mono;
use super::selectable_rich_text::SelectableRichText;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::{ThemeMode, UiTheme},
};
use crate::work::highlight::{Language, TokenKind, highlight_line};

pub(in super::super) fn code_block(
    lang: &str,
    lines: &[String],
    part: usize,
    closed: bool,
    row_ix: usize,
    theme: &UiTheme,
) -> gpui_kit::Div {
    let start = part * CODE_CHUNK;
    let end = (start + CODE_CHUNK).min(lines.len());
    let first = part == 0;
    let last = end >= lines.len();
    let radius = theme.radius.md;
    let language = Language::from_fence(lang);

    let header = first.then(|| {
        let text = lines.join("\n");
        let id = gpui_kit::ElementId::Name(format!("code-copy-{:x}", fingerprint(&text)).into());
        div()
            .flex()
            .items_center()
            .justify_between()
            .pb(theme.space(1.5))
            .mb(theme.space(1.5))
            .border_b_1()
            .border_color(theme.colors.border.opacity(0.6))
            .text_size(theme.text(11.))
            .text_color(theme.colors.muted_foreground)
            .child(Language::display_label(lang))
            .child(
                Button::new(id)
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .aria_label("Copy code")
                    .label("Copy")
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                    }),
            )
    });

    let slice = lines.get(start..end).unwrap_or(&[]);
    let (chunk_text, runs) = build_highlighted_chunk(slice, language, theme);
    let body = mono(div(), theme)
        .w_full()
        .min_w_0()
        .text_size(theme.text(12.))
        .line_height(theme.text(18.))
        .child(
            SelectableRichText::new(("code-chunk", row_ix * 1024 + part), chunk_text, runs)
                .document_order((row_ix as u64) * 1000),
        );

    div()
        .bg(theme.colors.muted.opacity(0.55))
        .border_x_1()
        .border_color(theme.colors.border)
        .px(theme.space(3.))
        .when(first, |el| el.border_t_1().rounded_t(radius).pt(theme.space(2.)))
        .when(last, |el| el.border_b_1().rounded_b(radius).pb(theme.space(2.5)))
        .children(header)
        .child(body)
        .when(last && !closed, |el| {
            el.child(
                div()
                    .pt(theme.space(1.))
                    .text_size(theme.text(11.))
                    .text_color(theme.colors.muted_foreground)
                    .child("…"),
            )
        })
}

fn build_highlighted_chunk(
    lines: &[String],
    language: Language,
    theme: &UiTheme,
) -> (String, Vec<TextRun>) {
    let mut base_font = font(theme.fonts.mono.clone());
    base_font.features = crate::terminal_view::literal_mono_features();
    base_font.fallbacks = None;

    let mut text = String::new();
    let mut runs = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            text.push('\n');
            runs.push(TextRun {
                len: 1,
                font: base_font.clone(),
                color: theme.colors.foreground.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            });
        }
        if line.is_empty() {
            text.push(' ');
            runs.push(TextRun {
                len: 1,
                font: base_font.clone(),
                color: theme.colors.foreground.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            continue;
        }
        for tok in highlight_line(line, language) {
            let slice = &line[tok.range];
            if slice.is_empty() {
                continue;
            }
            let (color, style, bg) = token_style(tok.kind, theme);
            let mut f: Font = base_font.clone();
            f.style = style;
            runs.push(TextRun {
                len: slice.len(),
                font: f,
                color: color.into(),
                background_color: bg.map(Into::into),
                underline: None,
                strikethrough: None,
            });
            text.push_str(slice);
        }
    }
    if text.is_empty() {
        text.push(' ');
        runs.push(TextRun {
            len: 1,
            font: base_font,
            color: theme.colors.foreground.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    (text, runs)
}

fn token_style(kind: TokenKind, theme: &UiTheme) -> (Rgba, FontStyle, Option<Rgba>) {
    let dark = theme.mode == ThemeMode::Dark;
    match kind {
        TokenKind::Plain => (theme.colors.foreground, FontStyle::Normal, None),
        TokenKind::Keyword => (
            if dark { rgb(0xc084fc) } else { rgb(0x7c3aed) },
            FontStyle::Normal,
            None,
        ),
        TokenKind::Type => (
            if dark { rgb(0x67e8f9) } else { rgb(0x0369a1) },
            FontStyle::Normal,
            None,
        ),
        TokenKind::String => (
            if dark { rgb(0x86efac) } else { rgb(0x15803d) },
            FontStyle::Normal,
            None,
        ),
        TokenKind::Number => (
            if dark { rgb(0xfdba74) } else { rgb(0xc2410c) },
            FontStyle::Normal,
            None,
        ),
        TokenKind::Comment => (theme.colors.muted_foreground, FontStyle::Italic, None),
        TokenKind::Function => (
            if dark { rgb(0x93c5fd) } else { rgb(0x1d4ed8) },
            FontStyle::Normal,
            None,
        ),
        TokenKind::Macro => (
            if dark { rgb(0xf9a8d4) } else { rgb(0xbe185d) },
            FontStyle::Normal,
            None,
        ),
        TokenKind::Property => (
            if dark { rgb(0x7dd3fc) } else { rgb(0x0f766e) },
            FontStyle::Normal,
            None,
        ),
        TokenKind::Operator => (
            if dark { rgb(0xa1a1aa) } else { rgb(0x52525b) },
            FontStyle::Normal,
            None,
        ),
        TokenKind::DiffAdd => (
            theme.colors.success,
            FontStyle::Normal,
            Some(theme.colors.success.opacity(0.12)),
        ),
        TokenKind::DiffDel => (
            theme.colors.destructive,
            FontStyle::Normal,
            Some(theme.colors.destructive.opacity(0.12)),
        ),
        TokenKind::DiffHunk => (
            theme.colors.info,
            FontStyle::Normal,
            Some(theme.colors.info.opacity(0.10)),
        ),
    }
}

fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}
