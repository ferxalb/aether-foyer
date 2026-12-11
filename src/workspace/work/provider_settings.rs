use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, div,
};

use super::WorkSurface;
use super::provider::KeyState;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    input::Input,
};

pub type Row<'a> = &'a dyn Fn(SharedString, SharedString, AnyElement) -> gpui_kit::Div;

impl WorkSurface {
    pub fn render_provider_settings(&mut self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        let mut page = div().child(self.endpoint_row(row, cx));
        if self.provider.uses_compatible_endpoint() {
            page = page
                .child(self.api_row(row, cx))
                .child(self.model_row(row, cx))
                .child(row(
                    "API key".into(),
                    "Saved for this endpoint in the system credential store.".into(),
                    self.provider_key_controls(cx),
                ));
        }
        page
    }

    pub(super) fn provider_key_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let state: SharedString = match &self.provider.key_state {
            KeyState::Ready => "A key is saved in the system credential store.".into(),
            KeyState::Loading => "Working with the credential store…".into(),
            KeyState::Missing => "No key is saved.".into(),
            KeyState::Error(e) => format!("Credential store: {e}").into(),
        };
        let busy = self.provider.key_state == KeyState::Loading;
        let saved = self.provider.key_saved();
        let save = Button::new("provider-save-key")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .disabled(busy)
            .label(if saved { "Replace key" } else { "Save key" })
            .on_click(cx.listener(|this, _, window, cx| {
                let key = this.key_input.read(cx).value().to_string();
                this.key_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                this.save_api_key(&key, cx);
            }));
        let remove = saved.then(|| {
            Button::new("provider-remove-key")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .disabled(busy)
                .label("Remove")
                .on_click(cx.listener(|this, _, _, cx| this.remove_api_key(cx)))
        });
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme_gap(cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(theme_gap(cx))
                    .child(
                        div()
                            .w(gpui_kit::px(190.))
                            .child(Input::new(&self.key_input).aria_label("API key")),
                    )
                    .child(
                        div()
                            .debug_selector(|| "provider-save-key".into())
                            .child(save),
                    )
                    .children(remove),
            )
            .child(
                div()
                    .text_size(gpui_kit::px(12.))
                    .text_color(crate::ui::theme::UiTheme::read(cx).colors.muted_foreground)
                    .child(state),
            )
            .into_any_element()
    }
}

fn theme_gap(cx: &gpui_kit::App) -> gpui_kit::Pixels {
    crate::ui::theme::UiTheme::read(cx).space(2.)
}
