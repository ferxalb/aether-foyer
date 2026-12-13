//! Session-local, non-modal feedback. Never interrupts or restarts the running agent.
use super::*;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

#[derive(Default)]
enum ClipboardPolicy {
    #[default]
    Ask,
    Allow,
    Ignore,
}

#[derive(Default)]
pub(super) struct Notices {
    input: Option<SharedString>,
    clipboard: Option<String>,
    policy: ClipboardPolicy,
}

impl TerminalView {
    pub(super) fn input_notice(&mut self, message: &'static str, cx: &mut Context<Self>) {
        self.notices.input = Some(message.into());
        cx.notify();
    }

    pub(super) fn receive_clipboard(&mut self, text: String, cx: &mut Context<Self>) {
        if text.len() > crate::terminal::MAX_CLIPBOARD_BYTES {
            return;
        }
        match self.notices.policy {
            ClipboardPolicy::Allow => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            ClipboardPolicy::Ignore => return,
            ClipboardPolicy::Ask => self.notices.clipboard = Some(text),
        }
        cx.notify();
    }

    pub(super) fn render_notices(
        &self,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if self.notices.input.is_none() && self.notices.clipboard.is_none() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(theme.colors.border)
                .bg(theme.colors.card)
                .text_size(theme.text(12.))
                .text_color(theme.colors.foreground)
                .children(self.notices.input.clone().map(|message| {
                    notice_row(theme)
                        .child(div().flex_1().child(message))
                        .child(
                            Button::new("session-input-dismiss")
                                .label("Dismiss")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    window.focus(&this.focus, cx);
                                    this.notices.input = None;
                                    cx.notify();
                                })),
                        )
                }))
                .children(
                    self.notices
                        .clipboard
                        .as_ref()
                        .map(|_| self.clipboard_notice(theme, cx)),
                ),
        )
    }

    fn clipboard_notice(&self, theme: &UiTheme, cx: &mut Context<Self>) -> impl IntoElement {
        notice_row(theme)
            .child(
                div()
                    .flex_1()
                    .child("This session wants to copy text to your clipboard."),
            )
            .child(
                div()
                    .debug_selector(|| "clipboard-allow-target".into())
                    .child(
                        Button::new("session-clipboard-allow")
                            .label("Allow for session")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.focus(&this.focus, cx);
                                this.notices.policy = ClipboardPolicy::Allow;
                                if let Some(text) = this.notices.clipboard.take() {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "clipboard-ignore-target".into())
                    .child(
                        Button::new("session-clipboard-ignore")
                            .label("Ignore for session")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.focus(&this.focus, cx);
                                this.notices.policy = ClipboardPolicy::Ignore;
                                this.notices.clipboard = None;
                                cx.notify();
                            })),
                    ),
            )
    }
}

fn notice_row(theme: &UiTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.space(2.))
        .px(theme.space(3.))
        .py(theme.space(2.))
}

#[cfg(test)]
#[path = "notices_tests.rs"]
mod tests;
