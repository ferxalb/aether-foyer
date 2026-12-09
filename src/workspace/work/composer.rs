//! The composer: an explicit Shell / Agent mode, a compact multi-line input (Enter sends,
//! Shift+Enter starts a new line), the model in Agent mode, Send or Stop, and a footer
//! with execution context, setup messages, and keyboard shortcuts.

use gpui_kit::{
    Context, ExternalPaths, Focusable as _, InteractiveElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, px,
};

use super::view::display_path;
use super::{ProjectContext, WorkSurface};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    input::Textarea,
    kbd::Kbd,
    tabs::{Tab, Tabs, TabsSize},
    theme::UiTheme,
};
use crate::work::composer::Mode;

impl WorkSurface {
    pub(super) fn render_composer(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let focused = self.composer.read(cx).focus_handle(cx).is_focused(window);
        let weak = cx.entity().downgrade();
        let tray = self.render_tray(theme, cx);
        let queued = self.render_queued(context, theme, cx);
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.space(2.))
            .child(self.mode_switch(cx))
            .children(self.model_menu_trigger(theme))
            .children(self.auto_switch(cx))
            .children(self.attach_button(cx))
            .child(div().flex_1())
            .child(
                div()
                    .debug_selector(|| "work-submit".into())
                    .child(self.submit_button(context, cx)),
            );
        let mut field = div()
            .rounded(px(12.))
            .border_1()
            .border_color(if focused {
                theme.colors.ring
            } else {
                theme.colors.border
            })
            .bg(theme.colors.muted.opacity(0.3))
            .p(theme.space(2.))
            .flex()
            .flex_col()
            .gap(theme.space(2.))
            .children(queued)
            .children(tray)
            .child(
                Textarea::new(&self.composer)
                    .bordered(false)
                    .aria_label("Composer")
                    .on_paste(move |item, _, cx| {
                        weak.update(cx, |this, cx| this.paste_attachments(item, cx))
                            .unwrap_or(false)
                    }),
            )
            .child(controls);
        if self.mode == Mode::Instruct {
            field = field.on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.drop_attachments(paths, cx);
            }));
        }
        div().flex_none().child(
            div()
                .w_full()
                .max_w(px(super::view::LOG_MAX_WIDTH))
                .mx_auto()
                .px(theme.space(4.))
                .pt(theme.space(3.))
                .pb(theme.space(4.))
                .flex()
                .flex_col()
                .gap(theme.space(2.))
                .child(field)
                .child(self.composer_note(context, theme, cx)),
        )
    }

    /// Shows the queued follow-up instruction while a turn is running, with a Clear button.
    fn render_queued(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let session = self.current(context.id)?.id;
        let (_, text) = self.queued.get(&session)?;
        let preview = text.lines().next().unwrap_or(text).trim().to_string();
        Some(
            div()
                .debug_selector(|| "work-queued".into())
                .flex()
                .items_center()
                .gap(theme.space(2.))
                .px(theme.space(2.))
                .py(px(4.))
                .rounded(px(6.))
                .bg(theme.colors.muted.opacity(0.6))
                .text_size(theme.text(12.))
                .child(
                    div()
                        .flex_none()
                        .text_color(theme.colors.muted_foreground)
                        .child("Queued next"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.colors.foreground)
                        .child(preview),
                )
                .child(
                    div()
                        .debug_selector(|| "work-queue-clear".into())
                        .flex_none()
                        .child(
                            Button::new("work-queue-clear-btn")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Xs)
                                .label("Clear")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.queued.remove(&session);
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    /// Send (or Run / Record), or Stop while the session's agent turn runs.
    fn submit_button(&self, context: &ProjectContext, cx: &mut Context<Self>) -> Button {
        let running = self
            .current(context.id)
            .map(|s| s.id)
            .filter(|id| self.turn_active(*id));
        if let Some(session) = running {
            return Button::new("work-stop")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .aria_label(format!("Stop the agent ({})", super::keys::CANCEL))
                .label("Stop")
                .on_click(cx.listener(move |this, _, _, cx| this.stop_turn(session, cx)));
        }
        let (label, aria) = match self.mode {
            Mode::Shell => ("Run", "Run command"),
            Mode::Instruct if self.provider.configured() => ("Send", "Send to the agent"),
            Mode::Instruct => ("Record", "Record instruction"),
        };
        Button::new("work-submit")
            .variant(ButtonVariant::Default)
            .size(ButtonSize::Sm)
            .aria_label(aria)
            .label(label)
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
    }

    fn mode_switch(&self, cx: &mut Context<Self>) -> Tabs {
        let weak = cx.entity().downgrade();
        Tabs::new("work-mode")
            .size(TabsSize::Sm)
            .aria_label("Composer mode")
            .selected(self.mode.label())
            .item(Tab::new(
                "work-mode-shell",
                Mode::Shell.label(),
                Mode::Shell.label(),
            ))
            .item(Tab::new(
                "work-mode-instruct",
                Mode::Instruct.label(),
                Mode::Instruct.label(),
            ))
            .on_change(move |value, window, cx| {
                let value = value.clone();
                weak.update(cx, |this, cx| {
                    if value.as_ref() != this.mode.label() {
                        this.toggle_mode(window, cx);
                    }
                })
                .ok();
            })
    }

    fn composer_note(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let text: SharedString = match self.mode {
            Mode::Shell => {
                let place = display_path(&context.cwd());
                format!("Local · {place} · no terminal input").into()
            }
            Mode::Instruct if self.provider.configured() && context.folder.is_none() => {
                "The agent needs a project folder. Instructions are recorded, not sent.".into()
            }
            Mode::Instruct if self.provider.configured() => {
                if self.provider.is_fixture() {
                    self.provider.endpoint_label().into()
                } else {
                    "".into()
                }
            }
            Mode::Instruct if self.provider.model.is_empty() => {
                "Add a model for this endpoint in Settings › Agents.".into()
            }
            Mode::Instruct => match &self.provider.key_state {
                super::provider::KeyState::Error(e) => {
                    format!("The API key could not be read: {e}").into()
                }
                super::provider::KeyState::Loading => "Reading the API key…".into(),
                _ if self.provider.uses_compatible_endpoint() => {
                    "Add an API key in Settings › Agents.".into()
                }
                _ => "Add an API key in Provider.".into(),
            },
        };
        let mut note = div().flex_1().min_w_0().child(text);
        if self.mode == Mode::Shell || (self.provider.configured() && context.folder.is_some()) {
            note = note.truncate();
        }
        div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .text_size(theme.text(12.))
            .text_color(theme.colors.muted_foreground)
            .children(
                (self.mode == Mode::Instruct && !self.provider.is_fixture())
                    .then(|| self.provider_picker(cx)),
            )
            .child(note)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .whitespace_nowrap()
                    .gap(theme.space(2.))
                    .child(Kbd::new(super::keys::MODE))
                    .child("mode")
                    .child(Kbd::new("⇧↵"))
                    .child("new line"),
            )
    }
}
