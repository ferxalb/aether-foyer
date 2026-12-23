//! Drawing the timeline: GPUI's `list` asks for rows by index only for what is visible (plus
//! overdraw); each row is drawn from the session's current state, inside the log's readable
//! measure. A "Latest" control appears only while the reader has scrolled away from the end.

use std::rc::Rc;

use gpui_kit::{
    AnimationExt as _, AnyElement, App, Context, InteractiveElement as _, IntoElement as _,
    Focusable as _, ParentElement as _, Styled as _, Window, canvas, div, list, px,
};

use super::RowKey;
use super::super::frame_stats::{self, Counter};
use super::super::kit::activity_group::activity_group;
use super::super::kit::markdown_view::markdown_block;
use super::super::kit::motion;
use super::super::view::LOG_MAX_WIDTH;
use super::super::WorkSurface;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::session::SessionId;

impl WorkSurface {
    /// The virtualized log of `session`, brought up to date with its new records first.
    pub(in super::super) fn render_timeline(
        &mut self,
        session: SessionId,
        theme: &Rc<UiTheme>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let Some(s) = self.sessions.iter().find(|s| s.id == session) else {
            return div().id("work-log");
        };
        let timeline = self.timelines.get(session);
        timeline.measured_with((
            theme.text_scale.to_bits(),
            theme.fonts.body.clone(),
            theme.fonts.mono.clone(),
        ));
        timeline.sync(s, &self.expanded);
        let state = timeline.list.clone();
        // Tail mode stops following only when the reader scrolls away, and resumes at the end.
        let away = !state.is_following_tail();
        let row_theme = theme.clone();
        let rows = list(
            state.clone(),
            cx.processor(move |this, ix: usize, window, cx| this.render_row(session, ix, &row_theme, window, cx)),
        )
        .size_full();
        let latest = away.then(|| {
            div().absolute().bottom(theme.space(3.)).right(theme.space(6.)).debug_selector(|| "work-latest".into()).child(
                Button::new("work-latest")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Xs)
                    .aria_label("Scroll to the latest output")
                    .label("Latest ↓")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.timelines.follow(session);
                        cx.notify();
                    })),
            )
            .with_animation("work-latest-appear", motion::appear(), |el, t| el.opacity(t.clamp(0., 1.)))
        });
        div()
            .id("work-log")
            .debug_selector(|| "work-log".into())
            .relative()
            .flex_1()
            .min_h_0()
            // Keep typing available after clicking unused log space. Selectable output
            // participates in the window selection layer above this focus behavior.
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|this, _, window, cx| {
                this.composer.read(cx).focus_handle(cx).focus(window, cx);
                cx.stop_propagation();
            }))
            .child(rows)
            .children(latest)
            .child(
                // Last in paint order: closes the surface's frame timing (when enabled).
                canvas(|_, _, _| {}, |_, _, _, _| frame_stats::frame_painted()).absolute().size_0(),
            )
    }

    fn render_row(
        &mut self,
        session: SessionId,
        ix: usize,
        theme: &UiTheme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        frame_stats::add(Counter::RowsRendered, 1);
        let Some(timeline) = self.timelines.peek(session) else {
            return div().into_any_element();
        };
        let Some(row) = timeline.rows.get(ix).copied() else {
            return div().into_any_element();
        };
        let count = timeline.rows.len();
        let content = self.row_content(session, row.key, ix, theme, cx).unwrap_or_else(|| div().into_any_element());
        let lead = match row.key {
            _ if ix == 0 => theme.space(5.),
            k if k.starts_step() => theme.space(5.),
            RowKey::StepOutput(_, chunk) if chunk > 0 => px(0.),
            _ => theme.space(2.),
        };
        let column = div()
            .w_full()
            .max_w(px(LOG_MAX_WIDTH))
            .px(theme.space(4.))
            .pt(lead)
            .child(content);
        let column = if ix + 1 == count { column.pb(theme.space(5.)) } else { column };
        div().w_full().flex().justify_center().child(column).into_any_element()
    }

    fn row_content(
        &self,
        session: SessionId,
        key: RowKey,
        ix: usize,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let timeline = self.timelines.peek(session)?;
        let s = self.sessions.iter().find(|s| s.id == session)?;
        let step = s.steps().get(timeline.step_ix(key.step())?)?;
        Some(match key {
            RowKey::StepHead(_) => self.render_step_head(step, theme).into_any_element(),
            RowKey::StepOutput(_, chunk) => {
                self.render_output_chunk(session, step, chunk as usize, theme, cx).into_any_element()
            }
            RowKey::StepActions(_) => self.step_actions(session, step, theme, cx).into_any_element(),
            RowKey::TurnHead(_) => self.render_turn_head(step, step.turn()?, theme).into_any_element(),
            RowKey::TurnBlock { request, item, block, part, .. } => {
                let doc = timeline.doc(step.id, request, item)?;
                let block = doc.blocks.get(block as usize)?;
                div().ml(px(24.)).child(markdown_block(block, part as usize, ix, theme)).into_any_element()
            }
            RowKey::RenderComponent(_, call, component) => {
                let surface = step.turn()?.call(call)?.surface.as_ref()?;
                self.render_component(session, step.id, call, component as usize, surface, theme, cx)
            }
            RowKey::TurnCall(_, call) => {
                let call = step.turn()?.call(call)?;
                self.render_call_row(session, step, call, theme, cx).into_any_element()
            }
            RowKey::TurnGroup(_, first) => {
                let calls = super::rows::group(step.turn()?, first);
                let open = timeline.group_open(step.id, first);
                activity_group(session, step.id, &calls, open, theme, cx).into_any_element()
            }
            RowKey::TurnFailure(_, request) => {
                self.render_turn_failure(step.turn()?, request, theme).into_any_element()
            }
            RowKey::TurnAgents(_) => {
                self.render_agents(session, step, step.turn()?, theme, cx).into_any_element()
            }
            RowKey::TurnEnd(_) => self.render_turn_end(step.turn()?, theme).into_any_element(),
        })
    }
}

/// Whether the session's log follows its newest rows (tests and the demo read this).
#[allow(dead_code)]
pub(in super::super) fn following(surface: &WorkSurface, session: SessionId, _cx: &App) -> bool {
    surface.timelines.peek(session).is_some_and(|t| t.list.is_following_tail())
}
