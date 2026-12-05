//! Settings › Agents: the provider family tabs, and the endpoint and model rows that only the
//! OpenAI family has. Rendered with `provider_settings`' rows and this entity's listeners.

use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div, px,
};

use super::WorkSurface;
use super::provider_kind::ProviderKind;
use super::provider_settings::Row;
use crate::harness::openai::Api;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    input::Input,
    tabs::{Tab, Tabs, TabsSize},
};

impl WorkSurface {
    pub(super) fn kind_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        Tabs::new("provider-kind")
            .size(TabsSize::Sm)
            .aria_label("Provider")
            .selected(self.provider.kind.id())
            .item(Tab::new(
                "provider-kind-anthropic",
                ProviderKind::Anthropic.id(),
                "Anthropic",
            ))
            .item(Tab::new(
                "provider-kind-openai",
                ProviderKind::OpenAi.id(),
                "OpenAI & compatible",
            ))
            .on_change(move |value, window, cx| {
                let kind = ProviderKind::parse(value);
                weak.update(cx, |this, cx| this.set_provider_kind(kind, window, cx))
                    .ok();
            })
            .into_any_element()
    }

    pub(super) fn endpoint_row(&mut self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        let apply = Button::new("provider-apply-endpoint")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .label("Apply")
            .on_click(cx.listener(|this, _, window, cx| {
                let text = this.provider_inputs.endpoint.read(cx).value().to_string();
                this.apply_endpoint(&text, window, cx);
            }));
        let note: SharedString = match &self.provider.endpoint_error {
            Some(e) => e.clone().into(),
            None => format!("Using {}.", self.provider.credential_url()).into(),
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
            "Endpoint".into(),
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
            .selected(self.provider.effective_api().id())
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
                if let Some(api) = Api::parse(value) {
                    weak.update(cx, |this, cx| this.set_api(api, cx)).ok();
                }
            })
            .into_any_element();
        row(
            "API".into(),
            "Responses is OpenAI's current API, built for its newest models: they keep their \
             reasoning across tool calls without the provider storing your conversation. Chat \
             Completions is what most other servers implement; choose it for those."
                .into(),
            tabs,
        )
    }

    pub(super) fn model_row(&mut self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        let apply = Button::new("provider-apply-model")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .label("Apply")
            .on_click(cx.listener(|this, _, window, cx| {
                let text = this.provider_inputs.model.read(cx).value().to_string();
                this.apply_model(&text, window, cx);
            }));
        let note: SharedString = format!("Using {}.", self.provider.model).into();
        let control = self.field_with_button(
            Input::new(&self.provider_inputs.model)
                .aria_label("Model")
                .into_any_element(),
            apply,
            note,
            cx,
        );
        row(
            "Model".into(),
            "The model id the endpoint serves, as that provider names it (for a local server, the \
             model you pulled)."
                .into(),
            control,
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
                    .child(apply),
            )
            .child(div().text_size(px(12.)).child(note))
            .into_any_element()
    }
}
