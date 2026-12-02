//! One step of the log: what was submitted, its real state, a tail of its output and the
//! actions that apply to it. Output is collapsed to its last lines, where errors usually are.

use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, prelude::FluentBuilder as _, px,
};

use super::view::{icon, mono};
use super::{Inspect, WorkEvent, WorkSurface};
use crate::icons::HugeIcon;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::Interruption;
use crate::work::Stream;
use crate::work::output::Line;
use crate::work::session::{SessionId, Step, StepKind, StepState};

/// Lines shown while a step is collapsed, and at most while expanded (the rest: Inspect).
pub(super) const PREVIEW_LINES: usize = 10;
pub(super) const EXPANDED_LINES: usize = 400;

impl WorkSurface {
    pub(super) fn render_step(
        &self,
        session: SessionId,
        step: &Step,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(turn) = step.turn() {
            return self.render_turn(session, step, turn, theme, cx);
        }
        let command = matches!(step.kind, StepKind::Command { .. });
        let glyph = if command { "$" } else { "›" };
        let text = div()
            .flex_1()
            .min_w_0()
            .text_size(theme.text(13.))
            .when(command, |el| mono(el, theme))
            .font_weight(FontWeight::MEDIUM)
            .child(step.text().to_string());
        let head = div()
            .flex()
            .items_start()
            .gap(theme.space(3.))
            .child(
                mono(div(), theme)
                    .w(px(12.))
                    .flex_none()
                    .text_size(theme.text(13.))
                    .text_color(theme.colors.muted_foreground)
                    .child(glyph),
            )
            .child(text)
            .child(status(step, theme));
        div()
            .id(("work-step", step.id as usize))
            .flex()
            .flex_col()
            .gap(theme.space(2.))
            .child(head)
            .children(detail(step, theme))
            .children(truncation_note(step, theme))
            .children(self.render_output(session, step, theme, cx))
            .child(self.step_actions(session, step, theme, cx))
            .into_any_element()
    }

    fn render_output(
        &self,
        session: SessionId,
        step: &Step,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let total = step.output.len();
        if total == 0 {
            return None;
        }
        let expanded = self.expanded.contains(&(session, step.id));
        let shown = if expanded {
            EXPANDED_LINES
        } else {
            PREVIEW_LINES
        };
        let lines = step.output.tail(shown);
        let hidden = total - lines.len() + step.output.dropped();
        let id = step.id;
        let more = (hidden > 0 && !expanded).then(|| {
            quiet_button(
                ("work-more", id as usize),
                format!("{hidden} earlier lines").into(),
                theme,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.expanded.insert((session, id));
                cx.notify();
            }))
        });
        Some(
            div()
                .ml(px(24.))
                .flex()
                .flex_col()
                .children(more.map(|more| div().flex().ml(px(-8.)).child(more)))
                .child(output_block(&lines, theme)),
        )
    }

    fn step_actions(
        &self,
        session: SessionId,
        step: &Step,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let id = step.id;
        let key = id as usize;
        // Ghost buttons carry their own padding; pull them back so labels align with the text.
        let mut row = div().ml(px(16.)).flex().items_center().gap(theme.space(1.));
        if step.state.is_running() && !step.cancel_requested {
            let cancel = Button::new(("work-cancel", key))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Xs)
                .label("Cancel")
                .on_click(cx.listener(move |this, _, _, cx| this.cancel(session, id, cx)));
            row = row.child(tagged("work-cancel", key, cancel));
        }
        if self.expanded.contains(&(session, id)) {
            row = row.child(
                quiet_button(("work-less", key), "Show less".into(), theme).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.expanded.remove(&(session, id));
                        cx.notify();
                    },
                )),
            );
        }
        if !step.output.is_empty() {
            let open = self.inspecting == Some(Inspect::Output(session, id));
            let label = if open {
                "Close output"
            } else {
                "Inspect output"
            };
            let inspect = quiet_button(("work-inspect", key), label.into(), theme).on_click(
                cx.listener(move |this, _, _, cx| {
                    let target = Inspect::Output(session, id);
                    this.inspecting = (this.inspecting != Some(target)).then_some(target);
                    this.focus_composer = true;
                    cx.notify();
                }),
            );
            row = row.child(tagged("work-inspect", key, inspect));
        }
        self.text_actions(row, session, step, theme, cx)
    }

    /// Actions that reuse the submitted text: run it in a terminal, or run an instruction as a
    /// command. Both are explicit user decisions, never automatic.
    fn text_actions(
        &self,
        row: gpui_kit::Div,
        session: SessionId,
        step: &Step,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let key = step.id as usize;
        let text = step.text().to_string();
        let project = self.context.as_ref().map(|c| c.id);
        match &step.state {
            StepState::NotSent => {
                let run = quiet_button(("work-as-command", key), "Run as command".into(), theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.run_as_command(session, text.clone(), cx)
                    }));
                row.child(tagged("work-as-command", key, run))
            }
            state if !state.is_running() => row.when_some(project, |row, project| {
                let open = quiet_button(("work-in-terminal", key), "Run in terminal".into(), theme)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(WorkEvent::OpenInTerminal {
                            project,
                            line: text.clone(),
                        })
                    }));
                row.child(tagged("work-in-terminal", key, open))
            }),
            _ => row,
        }
    }
}

/// Wraps a control so tests can find and click its real bounds.
fn tagged(name: &'static str, key: usize, child: impl IntoElement) -> gpui_kit::Div {
    div()
        .debug_selector(move || format!("{name}-{key}"))
        .child(child)
}

fn quiet_button(
    id: impl Into<gpui_kit::ElementId>,
    label: SharedString,
    theme: &UiTheme,
) -> Button {
    Button::new(id)
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Xs)
        .label(label)
        .text_color(theme.colors.muted_foreground)
}

/// Right-aligned state of a step, from real process facts.
fn status(step: &Step, theme: &UiTheme) -> gpui_kit::Div {
    let c = &theme.colors;
    let elapsed = || {
        let ms = step
            .duration_ms()
            .unwrap_or_else(|| crate::work::now_ms().saturating_sub(step.started_ms));
        format_duration(ms)
    };
    let (mark, text, color): (Option<HugeIcon>, String, gpui_kit::Rgba) = match &step.state {
        StepState::Running if step.cancel_requested => {
            (None, format!("Stopping · {}", elapsed()), c.warning)
        }
        StepState::Running => (None, format!("Running · {}", elapsed()), c.foreground),
        StepState::Succeeded => (Some(HugeIcon::Check), elapsed(), c.success),
        StepState::Failed { code } => (
            Some(HugeIcon::X),
            format!("Exit {code} · {}", elapsed()),
            c.destructive,
        ),
        StepState::Killed { signal } => {
            (Some(HugeIcon::X), format!("Signal {signal}"), c.destructive)
        }
        StepState::Cancelled => (
            None,
            format!("Cancelled · {}", elapsed()),
            c.muted_foreground,
        ),
        StepState::NotStarted { .. } => (Some(HugeIcon::X), "Not started".into(), c.destructive),
        StepState::Interrupted { .. } => (None, "Interrupted".into(), c.warning),
        StepState::NotSent => (None, "Not sent".into(), c.muted_foreground),
        StepState::TurnEnded(outcome) => (None, outcome.name().into(), c.muted_foreground),
    };
    let running = step.state.is_running();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(theme.space(1.5))
        .text_size(theme.text(12.))
        .text_color(color)
        .when(running, |el| {
            el.child(div().size(px(6.)).rounded_full().bg(color))
        })
        .children(mark.map(|m| icon(m, 13., color)))
        .child(text)
}

/// A line under the step for states whose explanation is not in the output.
fn detail(step: &Step, theme: &UiTheme) -> Option<gpui_kit::Div> {
    let text: SharedString = match &step.state {
        StepState::NotStarted { error } => error.clone().into(),
        StepState::NotSent => {
            "Recorded only: it was not sent to a model or run (no provider was set up, or the project has no folder)."
                .into()
        }
        StepState::Succeeded if step.cancel_requested => {
            "Finished before the cancel took effect.".into()
        }
        StepState::Cancelled if step.exit.is_some_and(|e| e.lingering) => {
            "Some of its processes were still running when Foyer stopped waiting for them. \
             They may still be running."
                .into()
        }
        StepState::Cancelled if step.exit.is_some_and(|e| e.forced) => {
            "Some of its processes ignored the stop request and were killed.".into()
        }
        StepState::Interrupted { reason } => interruption_text(*reason).into(),
        _ => return None,
    };
    Some(
        div()
            .ml(px(24.))
            .text_size(theme.text(12.))
            .text_color(match step.state {
                StepState::NotStarted { .. } => theme.colors.destructive,
                _ => theme.colors.muted_foreground,
            })
            .child(text),
    )
}

/// Output lines in mono. Standard error is marked in the gutter, not recolored: many tools
/// write progress there, so red text would overstate failures.
pub(super) fn output_block(lines: &[Line], theme: &UiTheme) -> gpui_kit::Div {
    let mut block = mono(div(), theme)
        .flex()
        .flex_col()
        .py(theme.space(1.))
        .text_size(theme.text(12.))
        .text_color(theme.colors.muted_foreground);
    for line in lines {
        block = block.child(output_line(line, theme));
    }
    block
}

/// States that the saved history keeps only part of a long output (see `work::budget`).
fn truncation_note(step: &Step, theme: &UiTheme) -> Option<gpui_kit::Div> {
    (step.elided_bytes > 0).then(|| {
        div()
            .ml(px(24.))
            .text_size(theme.text(12.))
            .text_color(theme.colors.muted_foreground)
            .child(format!(
                "History keeps the first and last {} of this output; {} in between was not kept.",
                format_bytes(crate::work::budget::LOG_TAIL_BYTES),
                format_bytes(step.elided_bytes),
            ))
    })
}

/// Why a step was interrupted, and what that does and does not mean.
pub(super) fn interruption_text(reason: Interruption) -> &'static str {
    match reason {
        Interruption::Quit => {
            "Foyer quit while this was running. It stopped the command's processes but did not \
             see them end. It was not run again."
        }
        Interruption::Unobserved => {
            "Foyer stopped unexpectedly while this was running, so how it ended is unknown. \
             It was not run again, and its processes were not signalled."
        }
    }
}

/// "1.4 MB" style sizes for output counts.
pub(super) fn format_bytes(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} bytes"),
        1024..=1_048_575 => format!("{:.0} KB", bytes as f64 / 1024.),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

pub(super) fn output_line(line: &Line, theme: &UiTheme) -> gpui_kit::Div {
    if let Some(bytes) = line.elided {
        // Where the saved log leaves output out (see `work::budget`).
        return div()
            .min_h(px(17.))
            .pl(theme.space(3.))
            .italic()
            .child(format!("… {} of output not kept …", format_bytes(bytes)));
    }
    let stderr = line.stream == Stream::Stderr;
    div()
        .flex()
        .min_h(px(17.))
        .child(div().w(px(2.)).flex_none().bg(if stderr {
            theme.colors.destructive.opacity(0.7)
        } else {
            theme.colors.border
        }))
        .child(
            div()
                .pl(theme.space(3.))
                .min_w_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .child(if line.text.is_empty() {
                    " ".to_string()
                } else {
                    line.text.clone()
                }),
        )
}

pub(super) fn format_duration(ms: u64) -> String {
    match ms {
        0..=999 => format!("{ms} ms"),
        1_000..=59_999 => format!("{:.1} s", ms as f64 / 1000.),
        _ => format!("{}m {:02}s", ms / 60_000, (ms % 60_000) / 1000),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn durations_read_naturally() {
        assert_eq!(super::format_duration(12), "12 ms");
        assert_eq!(super::format_duration(4_210), "4.2 s");
        assert_eq!(super::format_duration(125_000), "2m 05s");
        assert_eq!(super::format_bytes(512 * 1024), "512 KB");
        assert_eq!(super::format_bytes(5 * 1_048_576 / 2), "2.5 MB");
    }
}
