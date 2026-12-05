//! Settings › Agents › Model provider: the API key (saved only in the system credential
//! store), what is sent and who pays, and the reasoning effort. Rendered by the settings page
//! with this entity's listeners.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, div,
};

use super::WorkSurface;
use super::provider::KeyState;
use super::provider_kind::ProviderKind;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    input::Input,
    tabs::{Tab, Tabs, TabsSize},
};

pub type Row<'a> = &'a dyn Fn(SharedString, SharedString, AnyElement) -> gpui_kit::Div;

const DEFAULT_EFFORT: &str = "default";

impl WorkSurface {
    pub fn render_provider_settings(&mut self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        let state: SharedString = match &self.provider.key_state {
            KeyState::Ready => "A key is saved in the system credential store.".into(),
            KeyState::Loading => "Working with the credential store…".into(),
            KeyState::Missing => "No key is saved.".into(),
            KeyState::Error(e) => format!("Credential store: {e}").into(),
        };
        let ready = self.provider.key_state == KeyState::Ready;
        let save = Button::new("provider-save-key")
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .label("Save key")
            .on_click(cx.listener(|this, _, window, cx| {
                let key = this.key_input.read(cx).value().to_string();
                this.key_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                this.save_api_key(&key, cx);
            }));
        let remove = ready.then(|| {
            Button::new("provider-remove-key")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .label("Remove")
                .on_click(cx.listener(|this, _, _, cx| this.remove_api_key(cx)))
        });
        let controls = div()
            .flex()
            .flex_col()
            .items_end()
            .gap(theme_gap(cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme_gap(cx))
                    .child(
                        div()
                            .w(gpui_kit::px(220.))
                            .child(Input::new(&self.key_input).aria_label(self.key_label())),
                    )
                    .child(
                        div()
                            .debug_selector(|| "provider-save-key".into())
                            .child(save),
                    )
                    .children(remove),
            )
            .child(div().text_size(gpui_kit::px(12.)).child(state))
            .into_any_element();
        let page = div().child(row(
            "Provider".into(),
            "Which API agent turns are sent to. OpenAI & compatible covers OpenAI and servers that speak \
             its Chat Completions API: Ollama, LM Studio, vLLM, OpenRouter and others."
                .into(),
            self.kind_tabs(cx),
        ));
        let page = match self.provider.kind {
            ProviderKind::OpenAi => page
                .child(self.endpoint_row(row, cx))
                .child(self.api_row(row, cx))
                .child(self.model_row(row, cx)),
            ProviderKind::Anthropic => page,
        };
        page.child(row(
            "Model provider".into(),
            self.key_description().into(),
            controls,
        ))
        .child(row(
            "Reasoning effort".into(),
            "Higher effort is slower and uses more tokens.".into(),
            self.effort_tabs(cx),
        ))
    }

    fn key_label(&self) -> &'static str {
        match self.provider.kind {
            ProviderKind::Anthropic => "Anthropic API key",
            ProviderKind::OpenAi => "API key",
        }
    }

    fn key_description(&self) -> &'static str {
        match self.provider.kind {
            ProviderKind::Anthropic => {
                "Agent turns in work sessions are sent to the Anthropic Messages API with your own API key, \
                 billed to your API account. The key is kept only in the system credential store. A turn sends \
                 your request, the project's AGENTS.md or CLAUDE.md, and what the agent reads or runs in the \
                 project. Reads inside the project run without asking; every edit and command asks first."
            }
            ProviderKind::OpenAi => {
                "Agent turns in work sessions are sent to the endpoint above with your own API key, billed \
                 by that provider. The key is kept only in the system credential store, saved per endpoint; \
                 a server on this computer needs none. A turn sends your request, the project's AGENTS.md or \
                 CLAUDE.md, and what the agent reads or runs in the project. Reads inside the project run \
                 without asking; every edit and command asks first."
            }
        }
    }

    fn effort_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let selected = self
            .provider
            .effort
            .clone()
            .unwrap_or_else(|| DEFAULT_EFFORT.into());
        let mut tabs = Tabs::new("provider-effort")
            .size(TabsSize::Sm)
            .aria_label("Reasoning effort")
            .selected(selected);
        for effort in std::iter::once(DEFAULT_EFFORT).chain(self.provider.efforts().iter().copied())
        {
            tabs = tabs.item(Tab::new(
                SharedString::from(format!("provider-effort-{effort}")),
                effort,
                effort,
            ));
        }
        tabs.on_change(move |value, _, cx| {
            let value = value.to_string();
            weak.update(cx, |this, cx| {
                let effort = (value != DEFAULT_EFFORT).then_some(value.as_str());
                this.set_effort(effort, cx);
            })
            .ok();
        })
        .into_any_element()
    }
}

fn theme_gap(cx: &gpui_kit::App) -> gpui_kit::Pixels {
    crate::ui::theme::UiTheme::read(cx).space(2.)
}
