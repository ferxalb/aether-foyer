//! The composer: an explicit Shell / Instruct mode, one input, and a line that states where
//! a command will run or that instructions are not sent anywhere yet.

use gpui_kit::{Context, ParentElement as _, SharedString, Styled as _, div, px};

use super::view::display_path;
use super::{ProjectContext, WorkSurface, keys};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    input::Input,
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
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let row = div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .child(self.mode_switch(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.composer).aria_label("Composer")),
            )
            .child(
                Button::new("work-submit")
                    .variant(ButtonVariant::Default)
                    .size(ButtonSize::Sm)
                    .aria_label(match self.mode {
                        Mode::Shell => "Run command",
                        Mode::Instruct => "Record instruction",
                    })
                    .label(match self.mode {
                        Mode::Shell => "Run",
                        Mode::Instruct => "Record",
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            );
        div()
            .flex_none()
            .border_t_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .w_full()
                    .max_w(px(super::view::LOG_MAX_WIDTH))
                    .mx_auto()
                    .px(theme.space(6.))
                    .pt(theme.space(3.))
                    .pb(theme.space(3.))
                    .flex()
                    .flex_col()
                    .gap(theme.space(2.))
                    .child(row)
                    .child(self.composer_note(context, theme)),
            )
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

    /// States the execution authority (shell) or the missing provider (instruct).
    fn composer_note(&self, context: &ProjectContext, theme: &UiTheme) -> gpui_kit::Div {
        let text: SharedString = match self.mode {
            Mode::Shell => format!(
                "Local · {} · no terminal input",
                display_path(&context.cwd())
            )
            .into(),
            Mode::Instruct => {
                "No model provider is configured. Instructions are recorded in the session, not sent."
                    .into()
            }
        };
        div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .text_size(theme.text(12.))
            .text_color(theme.colors.muted_foreground)
            .child(div().flex_1().min_w_0().truncate().child(text))
            .child(Kbd::new(keys::MODE))
            .child("mode")
            .child(Kbd::new(keys::CANCEL))
            .child("cancel")
    }
}
