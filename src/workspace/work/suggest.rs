//! Contextual first actions in a new session. A suggestion only fills the composer: nothing is
//! sent or run until the user presses Enter, and commands and edits keep their usual approval.

use gpui_kit::{Context, InteractiveElement as _, ParentElement as _, Styled as _, Window, div};

use super::WorkSurface;
use crate::onboarding;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::composer::Mode;

impl WorkSurface {
    /// Instructions appear only when a provider is set up; commands always do.
    pub(super) fn render_suggestions(
        &self,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let chips = onboarding::suggestions(self.provider.configured())
            .enumerate()
            .map(|(index, suggestion)| {
                let text = suggestion.text;
                div()
                    .debug_selector(move || format!("work-suggest-{index}"))
                    .child(
                        Button::new(("work-suggest", index))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .aria_label(suggestion.label)
                            .label(suggestion.label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.fill_suggestion(text, window, cx)
                            })),
                    )
            });
        div()
            .flex()
            .flex_col()
            .gap(theme.space(2.))
            .child(
                div()
                    .text_size(theme.text(12.))
                    .text_color(theme.colors.muted_foreground)
                    .child("Try one of these"),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme.space(2.))
                    .children(chips),
            )
    }

    /// Puts a suggestion in the composer for the user to read, edit and send.
    pub(super) fn fill_suggestion(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // In shell mode every line already is a command, so the `$` marker would be literal.
        let text = match (self.mode, text.strip_prefix("$ ")) {
            (Mode::Shell, Some(command)) => command,
            _ => text,
        };
        self.composer
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.focus_composer = true;
        cx.notify();
    }
}
