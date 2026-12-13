//! An agent turn in the step log: the user's request, the model's text and tool calls in the
//! order they were produced, failures and the end, with no cards or bubbles. Calls are one line
//! each (what, where, state); an approval opens inline under its call. Usage is a quiet footer.

use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, ParentElement as _,
    SharedString, Styled as _, div, prelude::FluentBuilder as _, px,
};

use super::approval::render_approval;
use super::output_view::output_block;
use super::steps::PREVIEW_LINES;
use super::view::mono;
use super::{Inspect, WorkSurface};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::session::{SessionId, Step};
use crate::work::turn::{CallState, ToolCall, Turn, TurnState};
use crate::work::turn_event::{Authority, Outcome};

impl WorkSurface {
    /// The user's request and the turn's live state.
    pub(super) fn render_turn_head(&self, step: &Step, turn: &Turn, theme: &UiTheme) -> gpui_kit::Stateful<gpui_kit::Div> {
        div()
            .id(("work-turn", step.id as usize))
            .flex()
            .items_start()
            .gap(theme.space(3.))
            .child(
                mono(div(), theme)
                    .w(px(12.))
                    .flex_none()
                    .text_size(theme.text(13.))
                    .text_color(theme.colors.muted_foreground)
                    .child("›"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme.space(1.))
                    .child(
                        div()
                            .text_size(theme.text(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(gpui_kit::base::SelectableText::new(
                                ("turn-prompt", step.id as usize),
                                turn.text.clone(),
                            )),
                    )
                    .children(attached_line(turn, theme)),
            )
            .child(turn_status(turn, theme))
    }

    /// A failed model request (cancellations and interruptions are told by the ending).
    pub(super) fn render_turn_failure(&self, turn: &Turn, request: u32, theme: &UiTheme) -> gpui_kit::Div {
        let message = turn
            .requests
            .iter()
            .find(|r| r.request == request)
            .and_then(|r| r.failure.as_ref())
            .map(|f| f.message.clone())
            .unwrap_or_default();
        note(format!("The model request failed: {message}"), theme.colors.destructive, theme).ml(px(24.))
    }

    /// Why the turn ended, when that needs saying, and the usage footer.
    pub(super) fn render_turn_end(&self, turn: &Turn, theme: &UiTheme) -> gpui_kit::Div {
        let ending = turn.outcome.as_ref().filter(|(o, r)| *o != Outcome::Completed && !r.is_empty()).map(|(outcome, reason)| {
            let color = match outcome {
                Outcome::Failed => theme.colors.destructive,
                Outcome::Interrupted | Outcome::BudgetExhausted => theme.colors.warning,
                _ => theme.colors.muted_foreground,
            };
            note(reason.clone(), color, theme).ml(px(24.))
        });
        div().flex().flex_col().gap(theme.space(2.)).children(ending).children(usage_line(turn, theme))
    }

    /// A tool call, with its approval or output preview, indented under the turn.
    pub(super) fn render_call_row(
        &self,
        session: SessionId,
        step: &Step,
        call: &ToolCall,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div().ml(px(24.)).child(self.render_call(session, step, call, theme, cx))
    }

    fn render_call(
        &self,
        session: SessionId,
        step: &Step,
        call: &ToolCall,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let (label, color) = call_state(call, theme);
        let key = (step.id as usize) * 1000 + call.call as usize;
        let turn_step = step.id;
        let id = call.call;
        let open = self.inspecting == Some(Inspect::Call(session, turn_step, id));
        let inspect = Button::new(("work-call-inspect", key))
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Xs)
            .aria_label("Inspect this call")
            .label(if open { "Close" } else { "Inspect" })
            .on_click(cx.listener(move |this, _, _, cx| {
                let target = Inspect::Call(session, turn_step, id);
                this.inspecting = if this.inspecting == Some(target) {
                    None
                } else {
                    Some(target)
                };
                cx.notify();
            }));
        let line = div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .text_size(theme.text(12.))
            .child(
                mono(div(), theme)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.colors.foreground)
                    .child(describe(call)),
            )
            .child(div().flex_none().text_color(color).child(label))
            .child(
                div()
                    .debug_selector(move || format!("work-call-inspect-{key}"))
                    .child(inspect),
            );
        let output = call
            .command
            .and_then(|c| self.session(session)?.step(c))
            .filter(|c| !c.output.is_empty())
            .map(|c| output_block(&c.output.tail(PREVIEW_LINES), theme));
        let result = (output.is_none())
            .then(|| result_preview(call, theme))
            .flatten();
        let approval = matches!(call.state, CallState::AwaitingApproval { .. })
            .then(|| render_approval(session, call, theme, cx));
        div()
            .flex()
            .flex_col()
            .gap(theme.space(1.))
            .child(line)
            .children(approval)
            .children(output)
            .children(result)
    }
}

/// One line saying what a call does.
pub(super) fn describe(call: &ToolCall) -> String {
    let s = |k: &str| {
        call.input
            .get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    match call.name.as_str() {
        "read_file" => format!("Read {}", s("path")),
        "list_files" => format!(
            "List {}",
            if s("path").is_empty() {
                ".".into()
            } else {
                s("path")
            }
        ),
        "search_text" => format!("Search {:?}", s("query")),
        "edit_file" if s("old_text").is_empty() => format!("Create {}", s("path")),
        "edit_file" => format!("Edit {}", s("path")),
        "run_command" => format!("$ {}", s("command")),
        "git_status" => "git status".into(),
        "git_diff" => "git diff".into(),
        other => format!("{other} (unknown tool)"),
    }
}

fn call_state(call: &ToolCall, theme: &UiTheme) -> (SharedString, gpui_kit::Rgba) {
    let c = &theme.colors;
    match &call.state {
        CallState::Proposed => ("Checking".into(), c.muted_foreground),
        CallState::AwaitingApproval { .. } => ("Needs your approval".into(), c.warning),
        CallState::Approved { .. } => ("Allowed".into(), c.muted_foreground),
        CallState::Running { .. } => ("Running".into(), c.foreground),
        CallState::Done {
            ok: true,
            authority: Authority::User,
        } => ("Done · you allowed it".into(), c.muted_foreground),
        CallState::Done { ok: true, .. } => ("Done".into(), c.muted_foreground),
        CallState::Done { ok: false, .. } => ("Failed".into(), c.destructive),
        CallState::Rejected(_) => ("Not run".into(), c.muted_foreground),
        CallState::Declined => ("Declined".into(), c.muted_foreground),
        CallState::Unknown(_) => ("Outcome unknown".into(), c.warning),
        CallState::NotRun => ("Not run".into(), c.muted_foreground),
    }
}

fn result_preview(call: &ToolCall, theme: &UiTheme) -> Option<gpui_kit::Div> {
    let text = match &call.state {
        CallState::Done { ok: false, .. } | CallState::Rejected(_) => call.result.clone()?,
        CallState::Unknown(_) => {
            "It started, but Foyer did not see it end. It may have partly run.".into()
        }
        _ => return None,
    };
    let shown: Vec<&str> = text.lines().take(4).collect();
    Some(
        mono(div(), theme)
            .text_size(theme.text(12.))
            .text_color(theme.colors.muted_foreground)
            .child(gpui_kit::base::SelectableText::new(
                ("call-result", call.call as usize),
                shown.join("\n"),
            )),
    )
}

fn turn_status(turn: &Turn, theme: &UiTheme) -> gpui_kit::Div {
    let c = &theme.colors;
    let (text, color) = match turn.state() {
        TurnState::Submitted | TurnState::Requesting => {
            ("Waiting for the model", c.muted_foreground)
        }
        TurnState::Streaming => ("Responding", c.foreground),
        TurnState::AwaitingApproval => ("Waiting for you", c.warning),
        TurnState::Executing => ("Running a tool", c.foreground),
        TurnState::Continuing => ("Continuing", c.muted_foreground),
        TurnState::Ended(Outcome::Completed) => ("Finished", c.muted_foreground),
        TurnState::Ended(Outcome::Failed) => ("Failed", c.destructive),
        TurnState::Ended(Outcome::Cancelled) => ("Stopped", c.muted_foreground),
        TurnState::Ended(Outcome::BudgetExhausted) => ("Stopped at a limit", c.warning),
        TurnState::Ended(Outcome::Interrupted) => ("Interrupted", c.warning),
    };
    let live = turn.is_open();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(theme.space(1.5))
        .text_size(theme.text(12.))
        .text_color(color)
        .when(live, |el| {
            el.child(div().size(px(6.)).rounded_full().bg(color))
        })
        .child(text)
}

fn note(text: String, color: gpui_kit::Rgba, theme: &UiTheme) -> gpui_kit::Div {
    div()
        .text_size(theme.text(12.))
        .text_color(color)
        .child(text)
}

/// Tokens as the provider reported them; unreported values are left out, never shown as 0.
fn usage_line(turn: &Turn, theme: &UiTheme) -> Option<gpui_kit::Div> {
    let u = turn.tree_usage();
    let input = u.input?;
    let k = |n: u64| {
        if n >= 1000 {
            format!("{:.1}k", n as f64 / 1000.)
        } else {
            n.to_string()
        }
    };
    let agent_requests: u32 = turn.agents.iter().filter_map(|a| a.end.as_ref()).map(|e| e.requests).sum();
    let mut parts = vec![format!("{} request(s)", turn.requests.len() + agent_requests as usize)];
    if !turn.agents.is_empty() {
        parts.push(format!("{} agent(s)", turn.agents.len()));
    }
    parts.push(format!("{} input", k(input)));
    if let Some(read) = u.cache_read {
        parts.push(format!("{} from cache", k(read)));
    }
    if let Some(out) = u.output {
        parts.push(format!("{} output", k(out)));
    }
    parts.push(turn.model.clone());
    Some(
        div()
            .ml(px(24.))
            .text_size(theme.text(11.))
            .text_color(theme.colors.muted_foreground)
            .child(parts.join(" · ")),
    )
}

/// What the user attached to the turn, named exactly as it was recorded.
fn attached_line(turn: &Turn, theme: &UiTheme) -> Option<gpui_kit::Div> {
    if turn.images.is_empty() {
        return None;
    }
    let names = turn
        .images
        .iter()
        .map(|i| format!("{} ({}×{})", i.name, i.width, i.height))
        .collect::<Vec<_>>()
        .join(", ");
    Some(
        div()
            .text_size(theme.text(12.))
            .text_color(theme.colors.muted_foreground)
            .child(SharedString::from(format!("Attached: {names}"))),
    )
}
