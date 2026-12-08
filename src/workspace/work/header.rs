//! The session header: the session's name, whether its history is kept, New session and the
//! overflow menu (`header_menu`) with the rarer actions on the whole session.
//!
//! Deleting a saved session asks once, inline: the consequence (its history is removed from
//! this computer, with no undo) is stated where the button was, not in a modal.

use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

use super::{ProjectContext, WorkSurface};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::WorkSession;
use crate::work::session::SessionId;

/// A separate entity keeps header-only state reactive without redrawing the workspace
/// for composer edits. The work surface remains the sole owner of session state.
pub(in crate::workspace) struct WorkHeader {
    work: gpui_kit::Entity<WorkSurface>,
    _subscription: gpui_kit::Subscription,
}

impl WorkHeader {
    pub(in crate::workspace) fn new(
        work: gpui_kit::Entity<WorkSurface>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.observe(&work, |_, _, cx| cx.notify());
        Self {
            work,
            _subscription: subscription,
        }
    }
}

impl gpui_kit::Render for WorkHeader {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        self.work
            .update(cx, |work, cx| work.contextual_header(window, cx))
    }
}

impl WorkSurface {
    pub(in crate::workspace) fn contextual_header(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let theme = UiTheme::read(cx).clone();
        match self.context.as_ref() {
            Some(context) => self.render_session_header(
                context,
                &theme,
                window.viewport_size().width < px(900.),
                cx,
            ),
            None => div(),
        }
    }

    pub(super) fn render_session_header(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let current = self.current(context.id);
        let session = current.filter(|s| !s.steps().is_empty());
        let title = session.map_or_else(|| "New session".to_string(), WorkSession::title);
        let row = div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .flex_1()
            .min_w_0()
            .when(!compact, |row| {
                row.child(
                    div()
                        .max_w(px(160.))
                        .text_size(theme.text(12.))
                        .text_color(theme.colors.muted_foreground)
                        .truncate()
                        .child(context.name.clone()),
                )
                .child(div().text_color(theme.colors.muted_foreground).child("/"))
            })
            .child(
                div()
                    .debug_selector(|| "work-session-title".into())
                    .flex_1()
                    // The title gives way first, but never below a readable width.
                    .min_w(px(96.))
                    .truncate()
                    .text_size(theme.text(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .when(session.is_none(), |el| {
                        el.text_color(theme.colors.muted_foreground)
                    })
                    .child(title),
            )
            .children(current.and_then(|s| self.history_note(s, theme)));
        match session {
            Some(s) if self.confirm_delete == Some(s.id) => {
                self.delete_confirmation(row, s.id, theme, cx)
            }
            _ => self.session_actions(row, session, context.id, theme, cx),
        }
    }

    /// Says when a session is not (or no longer) being saved, or was restored incompletely.
    /// Saved sessions, the normal case, say nothing.
    fn history_note(&self, session: &WorkSession, theme: &UiTheme) -> Option<gpui_kit::Div> {
        let (text, color): (SharedString, _) =
            if let Some(error) = self.storage.failed.get(&session.id) {
                (
                    format!("Not saved: {error}").into(),
                    theme.colors.destructive,
                )
            } else if !session.persistent && self.storage.enabled() {
                (
                    "Temporary · not saved".into(),
                    theme.colors.muted_foreground,
                )
            } else if session.skipped.any() {
                let n = session.skipped.unsupported
                    + session.skipped.rejected
                    + usize::from(session.skipped.incomplete);
                (
                    format!("{n} saved record(s) could not be shown").into(),
                    theme.colors.muted_foreground,
                )
            } else {
                return None;
            };
        Some(
            div()
                .debug_selector(|| "work-history-note".into())
                .min_w_0()
                .max_w(px(220.))
                .truncate()
                .text_size(theme.text(12.))
                .text_color(color)
                .child(text),
        )
    }

    fn session_actions(
        &self,
        row: gpui_kit::Div,
        session: Option<&WorkSession>,
        project: usize,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let new = session.map(|_| {
            Button::new("work-new-session")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .aria_label(format!("New work session ({})", super::keys::NEW_SESSION))
                .on_click(cx.listener(move |this, _, _, cx| this.new_session(project, false, cx)))
                .label("New session")
        });
        row.children(new).children(self.session_menu_trigger(theme))
    }

    fn delete_confirmation(
        &self,
        row: gpui_kit::Div,
        id: SessionId,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        row.child(
            div()
                .min_w_0()
                .truncate()
                .text_size(theme.text(12.))
                .text_color(theme.colors.muted_foreground)
                .child("Delete its commands, output and instructions from this computer?"),
        )
        .child(
            Button::new("work-delete-keep")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .label("Keep")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_delete = None;
                    this.focus_composer = true;
                    cx.notify();
                })),
        )
        .child(
            div().debug_selector(|| "work-delete-confirm".into()).child(
                Button::new("work-delete-confirm")
                    .variant(ButtonVariant::Destructive)
                    .size(ButtonSize::Sm)
                    .label("Delete")
                    .on_click(cx.listener(move |this, _, _, cx| this.delete_session(id, cx))),
            ),
        )
    }
}
