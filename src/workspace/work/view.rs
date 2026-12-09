//! Layout of the work surface: session header, step log, composer, contextual inspector.

use gpui_kit::base::input::{Enter, MoveDown, MoveUp};
use std::rc::Rc;

use gpui_kit::{
    Context, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px,
};

use super::frame_stats;
use super::{
    ApproveCall, CancelRun, CloseInspector, DeclineCall, ProjectContext, ToggleComposerMode,
    WorkEvent, WorkSurface, keys,
};
use crate::icons::{HugeIcon, hugeicon};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    kbd::Kbd,
    theme::UiTheme,
};

/// Readable measure for the step log; wider windows add margin rather than longer lines.
pub(super) const LOG_MAX_WIDTH: f32 = 820.;

impl Render for WorkSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        frame_stats::frame_started();
        let theme = Rc::new(UiTheme::read(cx).clone());
        if std::mem::take(&mut self.update_placeholder_later) {
            self.update_placeholder(window, cx);
        }
        if std::mem::take(&mut self.focus_composer) {
            let composer = self.composer.clone();
            window.defer(cx, move |window, cx| {
                composer.read(cx).focus_handle(cx).focus(window, cx)
            });
        }
        let Some(context) = self.context.clone() else {
            return div().id("work-surface").into_any_element();
        };
        self.sync_draft(window, cx);
        self.sync_session_menu(cx);
        self.sync_model_menu(cx);
        // Only an empty session shows the ambient dither; a log being read never does.
        let empty = self
            .current(context.id)
            .map_or(true, |s| s.steps().is_empty());
        let ambient = if empty {
            self.ambient_layer(&theme, window, cx)
        } else {
            None
        };
        let compact_inspector =
            self.inspecting.is_some() && window.viewport_size().width < px(1000.);
        let main = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.render_log(&context, &theme, cx))
            .child(self.render_composer(&context, &theme, window, cx));
        div()
            .id("work-surface")
            .key_context("WorkSurface")
            .relative()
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
            .on_action(cx.listener(|this, _: &ApproveCall, _, cx| this.decide_pending(true, cx)))
            .on_action(cx.listener(|this, _: &DeclineCall, _, cx| this.decide_pending(false, cx)))
            // The composer sends on Enter and lets the action bubble; ending it here keeps the
            // key from also being typed as a new line.
            .on_action(cx.listener(|_, action: &Enter, _, cx| {
                if action.shift {
                    cx.propagate();
                }
            }))
            // Up/Down recall earlier input; captured before the composer moves its cursor.
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.recall_older(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.recall_newer(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &CloseInspector, _, cx| {
                // Esc closes the inspector; otherwise it belongs to whoever is above.
                if this.inspecting.take().is_some() {
                    this.focus_composer = true;
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .children(ambient)
            .children((!compact_inspector).then_some(main))
            .children(self.render_inspector(&theme, window, cx))
            .into_any_element()
    }
}

impl WorkSurface {
    fn render_log(
        &mut self,
        context: &ProjectContext,
        theme: &Rc<UiTheme>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let notice = self.storage.notice.clone().map(|text| {
            div()
                .w_full()
                .max_w(px(LOG_MAX_WIDTH))
                .mx_auto()
                .px(theme.space(4.))
                .pt(theme.space(3.))
                .text_size(theme.text(12.))
                .text_color(theme.colors.muted_foreground)
                .child(text)
        });
        let session = self
            .current(context.id)
            .filter(|s| !s.steps().is_empty())
            .map(|s| s.id);
        let log = match session {
            Some(id) => self.render_timeline(id, theme, cx),
            // Empty sessions share the reading origin of short histories.
            None => div()
                .id("work-log")
                .debug_selector(|| "work-log".into())
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .max_w(px(LOG_MAX_WIDTH))
                        .mx_auto()
                        .px(theme.space(4.))
                        .py(theme.space(5.))
                        .child(self.render_empty(context, theme, cx)),
                ),
        };
        div()
            .id("work-log-area")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(notice)
            .child(log)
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
            .child(
                div()
                    .text_size(theme.text(20.))
                    .text_color(theme.colors.foreground)
                    .child("Start a session"),
            )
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
            .child(self.render_suggestions(theme, cx))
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
    match crate::home::home_dir().map(|home| path.strip_prefix(home).map(|r| r.to_path_buf())) {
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
