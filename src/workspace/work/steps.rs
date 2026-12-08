//! One step of the log: what was submitted, its real state, a tail of its output and the
//! actions that apply to it. Output is collapsed to its last lines, where errors usually are.

use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, prelude::FluentBuilder as _, px,
};

use super::output_view::{format_duration, interruption_text, output_block, truncation_note};
use super::timeline::rows::{OUTPUT_CHUNK, shown_lines};
use super::view::{icon, mono};
use super::{Inspect, WorkEvent, WorkSurface};
use crate::icons::HugeIcon;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::session::{SessionId, Step, StepKind, StepState};

/// Lines shown while a step is collapsed, and at most while expanded (the rest: Inspect).
pub(super) const PREVIEW_LINES: usize = 10;
pub(super) const EXPANDED_LINES: usize = 400;

impl WorkSurface {
    /// A command or recorded instruction: its line, real state and any explanation.
    pub(super) fn render_step_head(&self, step: &Step, theme: &UiTheme) -> gpui_kit::Stateful<gpui_kit::Div> {
        let command = matches!(step.kind, StepKind::Command { .. });
        let glyph = if command { "$" } else { "›" };
        let text = div()
            .flex_1()
            .min_w_0()
            .text_size(theme.text(13.))
            .when(command, |el| mono(el, theme))
            .font_weight(FontWeight::MEDIUM)
            .child(gpui_kit::base::SelectableText::new(
                ("step-text", step.id as usize),
                step.text().to_string(),
            ));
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
    }

    /// Lines `chunk * OUTPUT_CHUNK ..` of the output the log shows for `step`: its last lines,
    /// or up to [`EXPANDED_LINES`] once expanded. The first chunk offers the earlier lines.
    pub(super) fn render_output_chunk(
        &self,
        session: SessionId,
        step: &Step,
        chunk: usize,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let total = step.output.len();
        let expanded = self.expanded.contains(&(session, step.id));
        let shown = shown_lines(step, expanded);
        let from = total - shown + chunk * OUTPUT_CHUNK;
        let lines = step.output.range(from, OUTPUT_CHUNK.min(total - from));
        let hidden = total - shown + step.output.dropped();
        let id = step.id;
        let more = (chunk == 0 && hidden > 0 && !expanded).then(|| {
            quiet_button(
                ("work-more", id as usize),
                format!("{hidden} earlier lines").into(),
                theme,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.expanded.insert((session, id));
                this.timelines.invalidate(session, id);
                cx.notify();
            }))
        });
        div()
            .ml(px(24.))
            .flex()
            .flex_col()
            .children(more.map(|more| div().flex().ml(px(-8.)).child(tagged("work-more", id as usize, more))))
            .child(output_block(&lines, theme))
    }

    pub(super) fn step_actions(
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
                        this.timelines.invalidate(session, id);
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
