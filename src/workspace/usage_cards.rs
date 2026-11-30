//! Building blocks of the Usage view: a quota card with its bar, and small text helpers.
//! Monochrome on purpose; only the provider icons carry brand color.

use super::*;
use crate::usage::{QuotaState, present::QuotaRow};

pub(super) fn quota_card(row: &QuotaRow, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .px(px(16.))
        .py(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(theme.colors.border)
        .child(quota_figure(row, theme))
        .child(quota_bar(row, theme))
}

fn quota_figure(row: &QuotaRow, theme: &UiTheme) -> gpui_kit::Div {
    let value_color = match row.state {
        QuotaState::Current => theme.colors.foreground,
        _ => theme.colors.muted_foreground,
    };
    div()
        .w(px(148.))
        .flex_none()
        .flex()
        .flex_col()
        .child(
            div()
                .text_size(theme.text(13.))
                .text_color(theme.colors.muted_foreground)
                .child(row.title.clone()),
        )
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(theme.text(26.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(value_color)
                        .child(row.value.clone()),
                )
                .child(
                    div()
                        .text_size(theme.text(12.))
                        .text_color(theme.colors.muted_foreground)
                        .child(row.caption),
                ),
        )
        .when_some(row.detail.clone(), |el, detail| {
            el.child(
                div()
                    .truncate()
                    .text_size(theme.text(11.))
                    .text_color(theme.colors.muted_foreground)
                    .child(detail),
            )
        })
}

/// The share still left is filled; the rest stays an empty track. The chip sits inside the bar.
fn quota_bar(row: &QuotaRow, theme: &UiTheme) -> gpui_kit::Div {
    let fill = match row.state {
        QuotaState::Current => theme.colors.foreground.opacity(0.26),
        _ => theme.colors.foreground.opacity(0.1),
    };
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(32.))
        .rounded(px(8.))
        .overflow_hidden()
        .bg(theme.colors.muted.opacity(0.55))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(gpui_kit::relative(row.fill.clamp(0., 1.)))
                .bg(fill),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(6.))
                .flex()
                .items_center()
                .child(
                    div()
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .bg(theme.colors.background.opacity(0.7))
                        .text_size(theme.text(11.))
                        .text_color(theme.colors.muted_foreground)
                        .child(row.chip.clone()),
                ),
        )
}

pub(super) fn note_card(text: impl Into<SharedString>, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .px(px(16.))
        .py(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(theme.colors.border)
        .text_size(theme.text(13.))
        .text_color(theme.colors.muted_foreground)
        .child(text.into())
}

pub(super) fn caption(text: impl Into<SharedString>, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .px(px(2.))
        .text_size(theme.text(11.))
        .text_color(theme.colors.muted_foreground)
        .child(text.into())
}

pub(super) fn bucket_label(text: impl Into<SharedString>, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .px(px(2.))
        .pt(px(4.))
        .text_size(theme.text(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.colors.muted_foreground)
        .child(text.into())
}
