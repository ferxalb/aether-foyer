//! An approval request, inline under its call: exactly what will run or change (the command
//! with its folder and time limit, or the diff), the authority it runs with, and two buttons.
//! Allow once approves this call only, bound to what is shown; Decline tells the model it was
//! not run. Enter in the composer never answers it: only these buttons (by pointer or keyboard
//! focus) do.

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _, div, px,
};

use super::WorkSurface;
use super::kit::diff_view::diff_view;
use super::view::mono;
use crate::harness::turn_loop::Decision;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::session::SessionId;
use crate::work::turn::{CallState, ToolCall};

/// Diff and command previews longer than this are cut here (the inspector shows all of it).
const PREVIEW_LINES: usize = 40;

pub(super) fn render_approval(
    session: SessionId,
    call: &ToolCall,
    theme: &UiTheme,
    cx: &mut Context<WorkSurface>,
) -> gpui_kit::AnyElement {
    let CallState::AwaitingApproval { binding } = &call.state else {
        return div().into_any_element();
    };
    let id = call.call;
    let allow_binding = binding.clone();
    let preview = call.preview.clone().unwrap_or_default();
    // An edit's preview is the exact unified diff the binding covers; a command's is its line,
    // folder and limits. Both are drawn as given.
    let shown = if call.name == "edit_file" {
        diff_view(&preview, PREVIEW_LINES, theme)
    } else {
        command_preview(&preview, theme)
    };
    let outside = call.input.get("sandbox") == Some(&serde_json::Value::Bool(false));
    let what = match call.name.as_str() {
        "run_command" if outside && crate::work::sandbox::enabled() => {
            "The agent asked to run this outside the sandbox: it runs once with your permissions on this machine."
        }
        "run_command" if crate::work::sandbox::enabled() => {
            "Runs once in the sandbox. Writes are limited to the project, temporary folders and package caches. Selected credential stores are hidden."
        }
        "run_command" => "Runs once with your permissions on this machine. The sandbox is off.",
        _ => "Writes this change once, only if the file is still exactly as shown.",
    };
    let allow = Button::new(("work-allow", id as usize))
        .variant(ButtonVariant::Default)
        .size(ButtonSize::Sm)
        .aria_label("Allow once")
        .label("Allow once")
        .on_click(cx.listener(move |this, _, _, cx| {
            this.decide(session, id, Decision::Allow(allow_binding.clone()), cx)
        }));
    let decline = Button::new(("work-decline", id as usize))
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .aria_label("Decline")
        .label("Decline")
        .on_click(
            cx.listener(move |this, _, _, cx| this.decide(session, id, Decision::Decline, cx)),
        );
    div()
        .id(("work-approval", id as usize))
        .debug_selector(move || format!("work-approval-{id}"))
        .flex()
        .flex_col()
        .gap(theme.space(2.))
        .pl(theme.space(3.))
        .border_l_2()
        .border_color(theme.colors.warning)
        .child(div().max_h(px(420.)).overflow_hidden().child(shown))
        .child(
            div()
                .text_size(theme.text(12.))
                .text_color(theme.colors.muted_foreground)
                .child(what),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.space(2.))
                .child(
                    div()
                        .debug_selector(move || format!("work-allow-{id}"))
                        .child(allow),
                )
                .child(
                    div()
                        .debug_selector(move || format!("work-decline-{id}"))
                        .child(decline),
                )
                .child(
                    div()
                        .text_size(theme.text(11.))
                        .text_color(theme.colors.muted_foreground)
                        .child(format!(
                            "{} allow · {} decline",
                            super::keys::APPROVE,
                            super::keys::DECLINE
                        )),
                ),
        )
        .into_any_element()
}

/// A command approval's text: what runs, where, and with which limits.
fn command_preview(preview: &str, theme: &UiTheme) -> gpui_kit::Div {
    let total = preview.lines().count();
    let shown: Vec<&str> = preview.lines().take(PREVIEW_LINES).collect();
    mono(div(), theme)
        .text_size(theme.text(12.))
        .text_color(theme.colors.foreground)
        .child(shown.join("\n"))
        .children((total > PREVIEW_LINES).then(|| {
            div()
                .text_color(theme.colors.muted_foreground)
                .child(format!("{} more lines: Inspect shows all of it.", total - PREVIEW_LINES))
        }))
}
