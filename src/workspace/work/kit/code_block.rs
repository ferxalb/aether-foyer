//! Code as literal mono text on the muted surface. A long block is drawn as several timeline
//! rows (`part`); the first carries the language and a Copy button, which copies the whole block.

use gpui_kit::{
    ClipboardItem, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _,
};

use super::super::timeline::rows::CODE_CHUNK;
use super::super::view::mono;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};

pub(in super::super) fn code_block(
    lang: &str,
    lines: &[String],
    part: usize,
    closed: bool,
    theme: &UiTheme,
) -> gpui_kit::Div {
    let start = part * CODE_CHUNK;
    let end = (start + CODE_CHUNK).min(lines.len());
    let first = part == 0;
    let last = end >= lines.len();
    let radius = theme.radius.md;
    let header = first.then(|| {
        let text = lines.join("\n");
        let id = gpui_kit::ElementId::Name(format!("code-copy-{:x}", fingerprint(&text)).into());
        div()
            .flex()
            .items_center()
            .justify_between()
            .text_size(theme.text(11.))
            .text_color(theme.colors.muted_foreground)
            .child(if lang.is_empty() { "code".to_string() } else { lang.to_string() })
            .child(
                Button::new(id)
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .aria_label("Copy code")
                    .label("Copy")
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))),
            )
    });
    let mut body = mono(div(), theme).flex().flex_col().text_size(theme.text(12.)).line_height(theme.text(18.));
    for line in lines.get(start..end).unwrap_or(&[]) {
        body = body.child(div().whitespace_nowrap().overflow_hidden().child(if line.is_empty() {
            " ".to_string()
        } else {
            line.clone()
        }));
    }
    div()
        .bg(theme.colors.muted)
        .px(theme.space(3.))
        .when(first, |el| el.rounded_t(radius).pt(theme.space(1.)))
        .when(last, |el| el.rounded_b(radius).pb(theme.space(2.)))
        .children(header)
        .child(body)
        .when(last && !closed, |el| {
            el.child(div().text_size(theme.text(11.)).text_color(theme.colors.muted_foreground).child("…"))
        })
}

fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}
