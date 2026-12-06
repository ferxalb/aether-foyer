//! Which provider family agent turns go to, and the settings only the OpenAI family has.
//!
//! * Anthropic: the Messages API, fixed endpoint, a model picked from a list.
//! * OpenAI: Chat Completions at a base URL, so OpenAI itself and any compatible server
//!   (Ollama, LM Studio, vLLM, OpenRouter, ...). The model is free text, because a local server
//!   serves whatever the user pulled. A server on this computer needs no key.
//!
//! Each family keeps its own model and effort; switching swaps them, and the key is looked up
//! per endpoint (the credential store entry is the endpoint's URL).

use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::WorkSurface;
use super::provider::KeyState;
use crate::harness::openai::{Api, config::OPENAI_BASE_URL};
use crate::ui::input::InputState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProviderKind {
    Anthropic,
    OpenAi,
}

impl ProviderKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
        }
    }

    pub fn parse(id: &str) -> Self {
        if id.trim() == "openai" {
            Self::OpenAi
        } else {
            Self::Anthropic
        }
    }
}

/// What a family remembers: the model and the reasoning effort (`None`: the provider default).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Profile {
    pub model: String,
    pub effort: Option<String>,
}

/// The text fields only the OpenAI family shows in Settings.
pub(super) struct ProviderInputs {
    pub endpoint: Entity<InputState>,
    pub model: Entity<InputState>,
    pub model_error: Option<&'static str>,
}

impl ProviderInputs {
    pub fn new(window: &mut Window, cx: &mut Context<WorkSurface>) -> Self {
        Self {
            endpoint: cx
                .new(|cx| InputState::new(window, cx).placeholder("https://server.example/v1")),
            model: cx.new(|cx| InputState::new(window, cx).placeholder("Model ID")),
            model_error: None,
        }
    }
}

impl WorkSurface {
    pub(super) fn select_provider(
        &mut self,
        kind: ProviderKind,
        endpoint: Option<&str>,
        api: Option<Api>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = (self.provider.kind, self.provider.credential_url());
        self.provider.switch_kind(kind);
        if kind == ProviderKind::OpenAi {
            self.provider
                .change_openai_endpoint(endpoint.unwrap_or(OPENAI_BASE_URL).into());
            if let Some(api) = api {
                self.provider.api = Some(api);
            }
        }
        if previous != (self.provider.kind, self.provider.credential_url()) {
            self.provider_changed(window, cx);
        }
        self.provider.save();
        self.after_provider_change(window, cx);
    }

    fn provider_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.provider_inputs.model_error = None;
        self.provider_inputs
            .model
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.key_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.reload_key(cx);
    }

    /// Uses `text` as the OpenAI-compatible base URL. An unusable one is reported and not kept.
    pub(super) fn apply_endpoint(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.trim().trim_end_matches('/');
        let base = match crate::harness::openai::config::check_base(text) {
            Ok(base) if base.https || base.loopback => base,
            Ok(_) => {
                self.provider.endpoint_error = Some("Use HTTPS for a remote endpoint.".into());
                cx.notify();
                return;
            }
            Err(error) => {
                self.provider.endpoint_error = Some(error);
                cx.notify();
                return;
            }
        };
        if crate::harness::openai::config::host_of(&base.url).as_deref() == Some("api.openai.com") {
            self.provider.endpoint_error =
                Some("Choose OpenAI from the Agent provider menu.".into());
            cx.notify();
            return;
        }
        let api = [Api::Responses, Api::Chat]
            .into_iter()
            .find(|api| text.ends_with(api.path()));
        self.provider.endpoint_error = None;
        self.select_provider(ProviderKind::OpenAi, Some(&base.url), api, window, cx);
        self.provider_inputs
            .endpoint
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// Sends the OpenAI family's requests to `api`.
    pub(super) fn set_api(&mut self, api: Option<Api>, cx: &mut Context<Self>) {
        self.provider.api = api;
        self.provider.save();
        cx.notify();
    }

    /// Uses `text` as the model id (OpenAI family).
    pub(super) fn apply_model(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let model = text.trim();
        if model.is_empty() || model.chars().any(|c| c.is_whitespace() || c.is_control()) {
            self.provider_inputs.model_error = Some("Enter a model ID without spaces.");
            cx.notify();
            return;
        }
        self.provider_inputs.model_error = None;
        self.set_model(model, cx);
        self.provider_inputs
            .model
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// Forgets the key in use and reads the one saved for the current endpoint, if any.
    pub(super) fn reload_key(&mut self, cx: &mut Context<Self>) {
        self.provider.forget_key();
        if !self.provider.key_saved() {
            return;
        }
        self.provider.key_state = KeyState::Loading;
        let endpoint = self.provider.credential_url();
        let read = cx.read_credentials(&endpoint);
        cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |this, cx| {
                if this.provider.credential_url() == endpoint {
                    this.key_loaded(result.map_err(|e| e.to_string()), cx);
                }
            })
        })
        .detach();
    }

    pub(super) fn after_provider_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_placeholder(window, cx);
        cx.notify();
    }
}
