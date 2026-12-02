//! Layout of the work surface: session header, step log, composer, contextual inspector.

use gpui_kit::{
    AnyElement, ClipboardItem, Context, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    div, prelude::FluentBuilder as _, px,
};

use super::{
    CancelRun, CloseInspector, ProjectContext, ToggleComposerMode, WorkEvent, WorkSurface, keys,
};
use crate::icons::{HugeIcon, hugeicon};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    kbd::Kbd,
    theme::UiTheme,
};
use crate::work::WorkSession;

/// Readable measure for the step log; wider windows add margin rather than longer lines.
pub(super) const LOG_MAX_WIDTH: f32 = 960.;

impl Render for WorkSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = UiTheme::read(cx).clone();
        if std::mem::take(&mut self.focus_composer) {
            let composer = self.composer.clone();
            window.defer(cx, move |window, cx| {
                composer.read(cx).focus_handle(cx).focus(window, cx)
            });
        }
        let Some(context) = self.context.clone() else {
            return div().id("work-surface").into_any_element();
        };
        let main = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.render_session_header(&context, &theme, cx))
            .child(self.render_log(&context, &theme, cx))
            .child(self.render_composer(&context, &theme, cx));
        div()
            .id("work-surface")
            .key_context("WorkSurface")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .bg(theme.colors.background)
            .on_action(
                cx.listener(|this, _: &ToggleComposerMode, window, cx| {
                    this.toggle_mode(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &CancelRun, _, cx| this.cancel_latest(cx)))
            .on_action(cx.listener(|this, _: &CloseInspector, _, cx| {
                // Esc closes the inspector; otherwise it belongs to whoever is above.
                if this.inspecting.take().is_some() {
                    this.focus_composer = true;
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .child(main)
            .children(self.render_inspector(&theme, window, cx))
            .into_any_element()
    }
}

impl WorkSurface {
    fn render_session_header(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let session = self.current(context.id).filter(|s| !s.steps().is_empty());
        let title = session.map_or_else(|| "New session".to_string(), WorkSession::title);
        let project = context.id;
        let export = session.map(|s| self.copy_log_button(s.id, cx));
        let close = session
            .filter(|s| !self.has_running(s.id))
            .map(|s| self.close_button(s.id, cx));
        let new = session.map(|_| {
            Button::new("work-new-session")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .aria_label("New work session")
                .on_click(cx.listener(move |this, _, _, cx| this.new_session(project, cx)))
                .child(header_action("New session", keys::NEW_SESSION, theme))
        });
        div()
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
            .child(div().flex_1())
            .children(export)
            .children(close)
            .children(new)
    }

    fn close_button(&self, id: crate::work::session::SessionId, cx: &mut Context<Self>) -> Button {
        Button::new("work-close-session")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .aria_label("Close this work session")
            .label("Close")
            .on_click(cx.listener(move |this, _, _, cx| this.close_session(id, cx)))
    }

    fn copy_log_button(
        &self,
        id: crate::work::session::SessionId,
        cx: &mut Context<Self>,
    ) -> Button {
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

    fn render_log(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let column = div()
            .w_full()
            .max_w(px(LOG_MAX_WIDTH))
            .mx_auto()
            .px(theme.space(6.))
            .py(theme.space(5.))
            .flex()
            .flex_col()
            .gap(theme.space(5.));
        // Following the newest output, and clamping after a resize (inspector closed,
        // window widened) left the offset past the shorter content.
        if self.log_at_bottom() {
            self.log_scroll.scroll_to_bottom();
        }
        let column = match self.current(context.id).filter(|s| !s.steps().is_empty()) {
            Some(session) => {
                let id = session.id;
                let steps: Vec<AnyElement> = session
                    .steps()
                    .iter()
                    .map(|step| self.render_step(id, step, theme, cx))
                    .collect();
                column.children(steps)
            }
            None => column.child(self.render_empty(context, theme, cx)),
        };
        div()
            .id("work-log")
            .debug_selector(|| "work-log".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.log_scroll)
            // Clicking the log keeps typing in the composer (the root would take focus).
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.composer.read(cx).focus_handle(cx).focus(window, cx);
                    cx.stop_propagation();
                }),
            )
            // Short logs sit next to the composer; long ones scroll. The bottom alignment lives
            // on an inner wrapper: on the scroll container itself it misplaces overflowing content.
            .child(
                div()
                    .min_h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(column),
            )
    }

    /// A new session: where commands run and how to reach a terminal. No headline.
    fn render_empty(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let project = context.id;
        let place = display_path(&context.cwd());
        let no_folder = context
            .folder
            .is_none()
            .then_some("(this project has no folder)");
        div()
            .flex()
            .flex_col()
            .gap(theme.space(3.))
            .text_size(theme.text(13.))
            .text_color(theme.colors.muted_foreground)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme.space(1.))
                    .child("Commands run on this machine in")
                    .child(
                        mono(div(), theme)
                            .text_color(theme.colors.foreground)
                            .child(place),
                    )
                    .children(no_folder),
            )
            .child(div().child(
                "They have no terminal: they cannot prompt for input. \
                 Use a terminal for interactive programs and coding agents.",
            ))
            .child(
                div().flex().child(
                    Button::new("work-open-terminal")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .aria_label("Show terminals")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(WorkEvent::ShowTerminals(project))
                        }))
                        .child(header_action("Terminals", keys::TOGGLE_VIEW, theme)),
                ),
            )
    }
}

pub(super) fn header_action(
    label: &'static str,
    keys: &'static str,
    theme: &UiTheme,
) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(theme.space(2.))
        .child(label)
        .child(Kbd::new(keys))
}

pub(super) fn display_path(path: &std::path::Path) -> String {
    match std::env::var_os("HOME").map(|home| path.strip_prefix(home).map(|r| r.to_path_buf())) {
        Some(Ok(relative)) if relative.as_os_str().is_empty() => "~".into(),
        Some(Ok(relative)) => format!("~/{}", relative.display()),
        _ => path.display().to_string(),
    }
}

/// Code, commands, paths and output: the theme's mono face with ligatures off, so `--`, `=>`
/// and `!=` read exactly as typed.
pub(super) fn mono<E: gpui_kit::Styled>(element: E, theme: &UiTheme) -> E {
    element
        .font_family(theme.fonts.mono.clone())
        .font_features(crate::terminal_view::literal_mono_features())
}

pub(super) fn icon(icon: HugeIcon, size: f32, color: gpui_kit::Rgba) -> impl IntoElement {
    hugeicon(icon).size(px(size)).text_color(color)
}
