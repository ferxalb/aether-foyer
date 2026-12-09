//! The inspector for one tool call of an agent turn: what the model asked for (its exact
//! input), what the user was shown when asked to allow it, who authorized it, and the complete
//! result the model read. Read-only.

use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};

use super::WorkSurface;
use super::inspector::WIDTH;
use super::kit::diff_view::diff_view;
use super::turn_view::describe;
use super::view::mono;
use crate::ui::theme::UiTheme;
use crate::work::event::StepId;
use crate::work::session::SessionId;
use crate::work::turn::CallState;
use crate::work::turn_event::Authority;

/// Diff lines drawn in the inspector (the edit tool's changes are far smaller).
const MAX_DIFF_LINES: usize = 5000;

impl WorkSurface {
    pub(super) fn render_call_inspector(
        &self,
        session: SessionId,
        step: StepId,
        call: u32,
        theme: &UiTheme,
        compact: bool,
        _cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let turn = self.session(session)?.step(step)?.turn()?;
        let call = turn.call(call)?;
        let authority = match &call.state {
            CallState::Done {
                authority: Authority::User,
                ..
            }
            | CallState::Running {
                authority: Authority::User,
            } => "You allowed it once.",
            CallState::Done {
                authority: Authority::Policy,
                ..
            }
            | CallState::Running {
                authority: Authority::Policy,
            } => "Foyer ran it: a read-only tool inside the project.",
            CallState::Done {
                authority: Authority::Auto,
                ..
            }
            | CallState::Running {
                authority: Authority::Auto,
            } => "Auto mode ran it: its rules found nothing that needs your approval.",
            CallState::Declined => "You declined it. It did not run.",
            CallState::Rejected(_) | CallState::NotRun => "It did not run.",
            CallState::Unknown(_) => {
                "It started, but its end was not observed: it may have partly run."
            }
            _ => "Not decided yet.",
        };
        let input = serde_json::to_string_pretty(&call.input).unwrap_or_default();
        let section = |title: &str, body: String| {
            div()
                .flex()
                .flex_col()
                .gap(theme.space(1.))
                .child(
                    div()
                        .text_size(theme.text(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title.to_string()),
                )
                .child(
                    mono(div(), theme)
                        .text_size(theme.text(12.))
                        .text_color(theme.colors.muted_foreground)
                        .child(body),
                )
        };
        let panel = div()
            .id("work-call-inspector")
            .w(px(WIDTH))
            .flex_none()
            .when(compact, |el| el.w_full().min_w_0())
            .h_full()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(theme.colors.border)
            .p(theme.space(4.))
            .flex()
            .flex_col()
            .gap(theme.space(4.))
            .child(
                mono(div(), theme)
                    .text_size(theme.text(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(describe(call)),
            )
            .child(
                div()
                    .text_size(theme.text(12.))
                    .text_color(theme.colors.muted_foreground)
                    .child(authority),
            )
            .child(section("Input", input))
            .children(call.preview.clone().map(|p| {
                match call.name.as_str() {
                    "edit_file" => div()
                        .flex()
                        .flex_col()
                        .gap(theme.space(1.))
                        .child(
                            div()
                                .text_size(theme.text(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("Shown for approval"),
                        )
                        .child(diff_view(&p, MAX_DIFF_LINES, theme)),
                    _ => section("Shown for approval", p),
                }
            }))
            .children(
                call.result
                    .clone()
                    .map(|r| section("Result sent to the model", r)),
            );
        Some(panel.into_any_element())
    }
}
