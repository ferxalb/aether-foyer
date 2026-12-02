//! The session header: the session's name, whether its history is kept, and the actions on the
//! whole session (copy its log, delete or close it, start a new one).
//!
//! Deleting a saved session asks once, inline: the consequence (its history is removed from
//! this computer, with no undo) is stated where the button was, not in a modal.

use gpui_kit::{
    ClipboardItem, Context, FontWeight, InteractiveElement as _, ParentElement as _, SharedString,
    Styled as _, div, prelude::FluentBuilder as _, px,
};

use super::view::header_action;
use super::{ProjectContext, WorkSurface, keys};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::WorkSession;
use crate::work::session::SessionId;

impl WorkSurface {
    pub(super) fn render_session_header(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let current = self.current(context.id);
        let session = current.filter(|s| !s.steps().is_empty());
        let title = session.map_or_else(|| "New session".to_string(), WorkSession::title);
        let row = div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .h(px(40.))
            .px(theme.space(4.))
            .flex_none()
            .border_b_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.text(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .when(session.is_none(), |el| {
                        el.text_color(theme.colors.muted_foreground)
                    })
                    .child(title),
            )
            .children(current.and_then(|s| self.history_note(s, theme)))
            .child(div().flex_1());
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
        let export = session.map(|s| self.copy_log_button(s.id, cx));
        let remove = session
            .filter(|s| !self.has_running(s.id))
            .map(|s| self.remove_button(s, cx));
        let new = session.map(|_| {
            Button::new("work-new-session")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .aria_label("New work session")
                .on_click(cx.listener(move |this, _, _, cx| this.new_session(project, false, cx)))
                .child(header_action("New session", keys::NEW_SESSION, theme))
        });
        row.children(export).children(remove).children(new)
    }

    /// Saved sessions are deleted (after confirmation); temporary ones are simply closed.
    fn remove_button(&self, session: &WorkSession, cx: &mut Context<Self>) -> gpui_kit::Div {
        let id = session.id;
        let saved = session.persistent && self.storage.enabled();
        let button = Button::new("work-remove-session")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .label(if saved { "Delete" } else { "Close" })
            .aria_label(if saved {
                "Delete this work session and its saved history"
            } else {
                "Close this temporary work session"
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if saved {
                    this.confirm_delete = Some(id);
                    cx.notify();
                } else {
                    this.delete_session(id, cx);
                }
            }));
        div()
            .debug_selector(|| "work-remove-session".into())
            .child(button)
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

    fn copy_log_button(&self, id: SessionId, cx: &mut Context<Self>) -> Button {
        Button::new("work-copy-log")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .aria_label("Copy event log as JSON Lines")
            .label("Copy log")
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(text) = this.export(id) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
    }
}
