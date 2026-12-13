//! Building blocks of the Usage view: a quota card with its bar, and small text helpers.
//! Bars follow the provider: neutral for Codex, Claude's brand tint for Claude Code.

use super::*;
use crate::usage::{QuotaState, present::QuotaRow};

pub(super) fn quota_card(row: &QuotaRow, tint: gpui_kit::Rgba, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .px(px(16.))
        .py(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(theme.colors.border)
        .child(quota_figure(row, theme))
        .child(quota_bar(row, tint, theme))
}

fn quota_figure(row: &QuotaRow, theme: &UiTheme) -> gpui_kit::Div {
    let value_color = match row.state {
        QuotaState::Current => theme.colors.foreground,
        _ => theme.colors.muted_foreground,
    };
    div()
        .w(px(184.))
        .flex_none()
        .flex()
        .flex_col()
        .child(div().text_size(theme.text(14.)).child(row.title.clone()))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(theme.text(30.))
                        .line_height(px(36.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(value_color)
                        .child(row.value.clone()),
                )
                .child(
                    div()
                        .text_size(theme.text(13.))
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

/// The share still left is solid; the share used is hatched. A white tick marks where an even
/// burn of the window would stand. The reset chip sits inside the bar, on the right.
fn quota_bar(row: &QuotaRow, tint: gpui_kit::Rgba, theme: &UiTheme) -> gpui_kit::Div {
    let current = row.state == QuotaState::Current;
    let fill = tint.opacity(if current { 1.0 } else { 0.45 });
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(32.))
        .rounded(px(8.))
        .overflow_hidden()
        .bg(gpui_kit::pattern_slash(
            theme.colors.foreground.opacity(0.1),
            1.,
            6.,
        ))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(gpui_kit::relative(row.fill.clamp(0., 1.)))
                .bg(theme.colors.background)
                .child(div().size_full().bg(fill)),
        )
        .children(row.pace.map(|pace| {
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(px(2.))
                .left(gpui_kit::relative(pace.clamp(0., 1.)))
                .bg(theme.colors.foreground)
        }))
        .child(reset_chip(&row.chip, theme))
}

fn reset_chip(text: &str, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .right(px(6.))
        .flex()
        .items_center()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(6.))
                .py(px(2.))
                .rounded(px(5.))
                .bg(theme.colors.background.opacity(0.8))
                .text_size(theme.text(11.))
                .child(
                    hugeicon(HugeIcon::RefreshCw)
                        .size(px(10.))
                        .text_color(theme.colors.muted_foreground),
                )
                .child(text.to_string()),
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
