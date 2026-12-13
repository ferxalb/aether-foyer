//! Settings › Agents: the provider family tabs, and the endpoint and model rows that only the
//! OpenAI family has. Rendered with `provider_settings`' rows and this entity's listeners.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, div, px,
};

use super::WorkSurface;
use super::provider_settings::Row;
use crate::harness::openai::Api;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    input::Input,
    tabs::{Tab, Tabs, TabsSize},
    theme::UiTheme,
};

impl WorkSurface {
    pub(super) fn endpoint_row(&mut self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        let apply = Button::new("provider-apply-endpoint")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .label("Add endpoint")
            .on_click(cx.listener(|this, _, window, cx| {
                let text = this.provider_inputs.endpoint.read(cx).value().to_string();
                this.apply_endpoint(&text, window, cx);
            }));
        let note: SharedString = match &self.provider.endpoint_error {
            Some(e) => e.clone().into(),
            None if self.provider.uses_compatible_endpoint() => {
                format!("Using {}.", self.provider.credential_url()).into()
            }
            None => "".into(),
        };
        let control = self.field_with_button(
            Input::new(&self.provider_inputs.endpoint)
                .aria_label("Endpoint")
                .into_any_element(),
            apply,
            note,
            cx,
        );
        row(
            "OpenAI-compatible endpoint".into(),
            "The base URL of the API, with its version path. Keys are only sent over https, or to a \
             server on this computer such as http://localhost:11434/v1, which needs no key."
                .into(),
            control,
        )
    }

    pub(super) fn api_row(&mut self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        let weak = cx.entity().downgrade();
        let tabs = Tabs::new("provider-api")
            .size(TabsSize::Sm)
            .aria_label("API")
            .selected(self.provider.api.map_or("auto", Api::id))
            .item(Tab::new("provider-api-auto", "auto", "Auto"))
            .item(Tab::new(
                "provider-api-responses",
                Api::Responses.id(),
                "Responses",
            ))
            .item(Tab::new(
                "provider-api-chat",
                Api::Chat.id(),
                "Chat Completions",
            ))
            .on_change(move |value, _, cx| {
                let api = Api::parse(&value);
                weak.update(cx, |this, cx| this.set_api(api, cx)).ok();
            })
            .into_any_element();
        row(
            "API".into(),
            "Auto uses Responses for OpenAI and Chat Completions for compatible endpoints. Choose an API if your server requires one."
                .into(),
            tabs,
        )
    }

    pub(super) fn model_row(&mut self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        let apply = Button::new("provider-apply-model")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .label("Add model")
            .on_click(cx.listener(|this, _, window, cx| {
                let text = this.provider_inputs.model.read(cx).value().to_string();
                this.apply_model(&text, window, cx);
            }));
        let theme = UiTheme::read(cx);
        let weak = cx.entity().downgrade();
        let models = self.provider.models().into_iter().map(|model| {
            let selected = model == self.provider.model;
            let model = model.to_owned();
            let weak = weak.clone();
            div()
                .flex()
                .items_center()
                .gap(theme.space(2.))
                .child(div().flex_1().min_w_0().truncate().child(model.clone()))
                .child(if selected {
                    Button::new(format!("provider-selected-model-{model}"))
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .label("Active")
                        .disabled(true)
                } else {
                    Button::new(format!("provider-select-model-{model}"))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .label("Use")
                        .aria_label(format!("Use {model}"))
                        .on_click(move |_, _, cx| {
                            weak.update(cx, |this, cx| {
                                this.provider.model.clone_from(&model);
                                this.provider.save();
                                cx.notify();
                            })
                            .ok();
                        })
                })
        });
        let control = div()
            .w(px(280.))
            .flex()
            .flex_col()
            .gap(theme.space(2.))
            .children(models)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space(2.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.provider_inputs.model).aria_label("Model ID")),
                    )
                    .child(
                        div()
                            .debug_selector(|| "provider-add-model".into())
                            .child(apply),
                    ),
            )
            .children(self.provider_inputs.model_error.map(|error| {
                div()
                    .text_size(theme.text(12.))
                    .text_color(theme.colors.destructive)
                    .child(error)
            }));
        row(
            "Models".into(),
            "Add the exact model ID served by this endpoint. Added models appear in the Agent selector.".into(),
            control.into_any_element(),
        )
    }

    /// A text field, its Apply button and a line saying what is in use.
    fn field_with_button(
        &self,
        field: AnyElement,
        apply: Button,
        note: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gap = crate::ui::theme::UiTheme::read(cx).space(2.);
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap(gap)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(gap)
                    .child(div().w(px(220.)).child(field))
                    .child(
                        div()
                            .debug_selector(|| "provider-apply-endpoint".into())
                            .child(apply),
                    ),
            )
            .children((!note.is_empty()).then(|| div().text_size(px(12.)).child(note)))
            .into_any_element()
    }
}
