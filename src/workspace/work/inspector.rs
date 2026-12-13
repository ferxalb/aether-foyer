//! The contextual inspector: opened from a step, closed with Esc. It shows the complete kept
//! output (virtualized) and the process facts behind the step's state.

use gpui_kit::{
    ClipboardItem, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px, uniform_list,
};

use super::output_view::{format_bytes, format_duration, output_line};
use super::{Inspect, WorkSurface};
use crate::icons::HugeIcon;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::Interruption;
use crate::work::session::{Step, StepKind, StepState};

pub(super) const WIDTH: f32 = 440.;

impl WorkSurface {
    pub(super) fn render_inspector(
        &self,
        theme: &UiTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let (session, step_id) = match self.inspecting? {
            Inspect::Output(session, step) => (session, step),
            Inspect::Call(session, step, call) => {
                return self.render_call_inspector(
                    session,
                    step,
                    call,
                    theme,
                    window.viewport_size().width < px(1000.),
                    cx,
                );
            }
        };
        let session_id = session;
        let session = self.sessions.iter().find(|s| s.id == session)?;
        let step = session.step(step_id)?;
        let count = step.output.len();
        let list_theme = theme.clone();
        // Only the visible range is copied out of the step's output, each frame.
        let list = uniform_list(
            "work-inspector-lines",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                let lines = this
                    .session(session_id)
                    .and_then(|s| s.step(step_id))
                    .map(|st| st.output.range(range.start, range.len()))
                    .unwrap_or_default();
                lines
                    .iter()
                    .enumerate()
                    .map(|(i, l)| output_line(l, range.start + i, &list_theme))
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0()
        .font_features(crate::terminal_view::literal_mono_features())
        .font_family(theme.fonts.mono.clone())
        .text_size(theme.text(13.))
        .text_color(theme.colors.foreground);
        Some(
            div()
                .id("work-inspector")
                .w(px(WIDTH))
                .flex_none()
                .when(window.viewport_size().width < px(1000.), |el| {
                    el.w_full().min_w_0()
                })
                .h_full()
                .flex()
                .flex_col()
                .border_l_1()
                .border_color(theme.colors.border)
                .child(self.inspector_header(step, theme, cx))
                .child(facts(step, theme))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .px(theme.space(4.))
                        .pb(theme.space(3.))
                        .child(list),
                )
                .into_any_element(),
        )
    }

    fn inspector_header(
        &self,
        step: &Step,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let text = step.output.text();
        div()
            .flex()
            .items_center()
            .gap(theme.space(1.))
            .h(px(40.))
            .px(theme.space(4.))
            .flex_none()
            .border_b_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .flex_1()
                    .text_size(theme.text(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Output"),
            )
            .child(
                Button::new("work-inspector-copy")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .label("Copy")
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                    }),
            )
            .child(
                Button::new("work-inspector-close")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXs)
                    .aria_label("Close output (Esc)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.inspecting = None;
                        cx.notify();
                    }))
                    .child(super::view::icon(
                        HugeIcon::X,
                        14.,
                        theme.colors.muted_foreground,
                    )),
            )
    }
}

fn facts(step: &Step, theme: &UiTheme) -> gpui_kit::Div {
    let mut rows: Vec<(&'static str, String)> = Vec::new();
    if let StepKind::Command {
        line,
        cwd,
        environment,
        ..
    } = &step.kind
    {
        rows.push(("Command", line.clone()));
        rows.push((
            "Folder",
            super::view::display_path(std::path::Path::new(cwd)),
        ));
        rows.push(("Environment", environment.clone()));
        rows.push(("Started by", "You".into()));
    }
    if let Some(pid) = step.pid {
        rows.push(("PID", pid.to_string()));
    }
    if let Some(exit) = step.exit {
        let mut value = match (exit.code, exit.signal) {
            (Some(code), _) => format!("Exit code {code}"),
            (None, Some(signal)) => format!("Signal {signal}"),
            _ => "Unknown".into(),
        };
        if exit.forced {
            value.push_str(" · group killed after the stop request");
        }
        rows.push(("Ended", value));
    }
    if let StepState::Interrupted { reason } = step.state {
        let value = match reason {
            Interruption::Quit => "Not observed: Foyer quit",
            Interruption::Unobserved => "Not observed: Foyer stopped",
        };
        rows.push(("Ended", value.into()));
    }
    if let Some(ms) = step.duration_ms() {
        rows.push(("Duration", format_duration(ms)));
    }
    let lines = step.output.len();
    let mut kept = format!("{lines} lines, {} from stderr", step.output.stderr_lines());
    if step.output.dropped() > 0 {
        kept.push_str(&format!(" ({} older dropped)", step.output.dropped()));
    }
    rows.push(("Output", kept));
    if step.elided_bytes > 0 {
        let saved = format_bytes(step.logged_bytes);
        let left = format_bytes(step.elided_bytes);
        rows.push((
            "History",
            format!("{saved} kept (start and end), {left} not kept"),
        ));
    }
    let mut block = div()
        .flex_none()
        .px(theme.space(4.))
        .py(theme.space(3.))
        .flex()
        .flex_col()
        .gap(theme.space(1.))
        .text_size(theme.text(12.));
    for (key, value) in rows {
        block = block.child(
            div()
                .flex()
                .gap(theme.space(3.))
                .child(
                    div()
                        .w(px(84.))
                        .flex_none()
                        .text_color(theme.colors.muted_foreground)
                        .child(key),
                )
                .child(div().min_w_0().truncate().child(value)),
        );
    }
    block
}
