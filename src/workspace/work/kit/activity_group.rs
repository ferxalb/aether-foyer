//! Routine agent activity folded into one line: how many read-only calls ran and what they
//! were, with Show to see each call (and from there its inspector). Only successful reads Foyer
//! ran by policy are folded; anything the user authorized, anything that failed or is waiting
//! stays on its own line.

use gpui_kit::{Context, InteractiveElement as _, ParentElement as _, Styled as _, div, px};

use super::super::WorkSurface;
use super::super::turn_view::describe;
use super::super::view::mono;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::event::StepId;
use crate::work::session::SessionId;
use crate::work::turn::ToolCall;

/// Calls named in the summary before "and n more".
const NAMED: usize = 3;

pub(in super::super) fn activity_group(
    session: SessionId,
    step: StepId,
    calls: &[&ToolCall],
    open: bool,
    theme: &UiTheme,
    cx: &mut Context<WorkSurface>,
) -> gpui_kit::Div {
    let first = calls.first().map_or(0, |c| c.call);
    let mut names: Vec<String> = calls.iter().take(NAMED).map(|c| describe(c)).collect();
    if calls.len() > NAMED {
        names.push(format!("and {} more", calls.len() - NAMED));
    }
    let toggle = Button::new(("work-group", (step as usize) * 1000 + first as usize))
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Xs)
        .aria_label(if open { "Hide these calls" } else { "Show each call" })
        .label(if open { "Hide" } else { "Show" })
        .text_color(theme.colors.muted_foreground)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.timelines.get(session).toggle_group(step, first);
            cx.notify();
        }));
    div()
        .ml(px(24.))
        .flex()
        .items_center()
        .gap(theme.space(2.))
        .text_size(theme.text(12.))
        .child(
            div()
                .flex_none()
                .text_color(theme.colors.muted_foreground)
                .child(format!("{} reads", calls.len())),
        )
        .child(
            mono(div(), theme)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(theme.colors.foreground)
                .child(names.join(" · ")),
        )
        .child(div().flex_none().text_color(theme.colors.muted_foreground).child("Done"))
        .child(
            div()
                .debug_selector(move || format!("work-group-{step}-{first}"))
                .child(toggle),
        )
}
