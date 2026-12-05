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
use crate::harness::openai::Api;
use crate::ui::input::InputState;
use crate::ui::select::SelectItem;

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
    /// The fields show the saved preferences. Until a change is applied they are left alone,
    /// so what the user is typing is never overwritten.
    filled: bool,
}

impl ProviderInputs {
    pub fn new(window: &mut Window, cx: &mut Context<WorkSurface>) -> Self {
        Self {
            endpoint: cx
                .new(|cx| InputState::new(window, cx).placeholder("https://api.openai.com/v1")),
            model: cx.new(|cx| InputState::new(window, cx).placeholder("Model id, e.g. gpt-5.5")),
            filled: false,
        }
    }
}

impl WorkSurface {
    /// Switches the provider family. The inactive family's model and effort are kept.
    pub(super) fn set_provider_kind(
        &mut self,
        kind: ProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider.kind == kind {
            return;
        }
        self.provider.switch_kind(kind);
        self.provider.save();
        self.reload_key(cx);
        self.after_provider_change(window, cx);
    }

    /// Uses `text` as the OpenAI-compatible base URL. An unusable one is reported and not kept.
    pub(super) fn apply_endpoint(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.trim();
        match crate::harness::openai::config::check_base(text) {
            Ok(base) => {
                self.provider.base_url = base.url;
                self.provider.endpoint_error = None;
                self.provider.save();
                self.reload_key(cx);
            }
            Err(e) => self.provider.endpoint_error = Some(e),
        }
        self.after_provider_change(window, cx);
    }

    /// Sends the OpenAI family's requests to `api`.
    pub(super) fn set_api(&mut self, api: Api, cx: &mut Context<Self>) {
        self.provider.api = Some(api);
        self.provider.save();
        cx.notify();
    }

    /// Uses `text` as the model id (OpenAI family).
    pub(super) fn apply_model(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let model = text.trim();
        if !model.is_empty() && !model.chars().any(char::is_whitespace) {
            self.set_model(model, cx);
        }
        self.after_provider_change(window, cx);
    }

    /// Forgets the key in use and reads the one saved for the current endpoint, if any.
    pub(super) fn reload_key(&mut self, cx: &mut Context<Self>) {
        self.provider.forget_key();
        if !self.provider.key_saved() {
            return;
        }
        self.provider.key_state = KeyState::Loading;
        let read = cx.read_credentials(&self.provider.credential_url());
        cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |this, cx| {
                this.key_loaded(result.map_err(|e| e.to_string()), cx)
            })
        })
        .detach();
    }

    /// The model picker, the settings fields and the composer follow the preferences.
    pub(super) fn after_provider_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_provider_widgets(true, window, cx);
        self.update_placeholder(window, cx);
        cx.notify();
    }

    /// Shows the preferences in the model picker and, the first time or when `force`d, in the
    /// settings fields. It asks for nothing further, so the render that calls it cannot loop.
    pub(super) fn sync_provider_widgets(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items: Vec<SelectItem> = self
            .provider
            .models()
            .into_iter()
            .map(|m| SelectItem::new(m.to_string(), m.to_string()))
            .collect();
        let model = self.provider.model.clone();
        self.model_select.update(cx, |select, cx| {
            select.set_items(items, cx);
            select.set_value(Some(model.into()), window, cx);
        });
        if self.provider_inputs.filled && !force {
            return;
        }
        self.provider_inputs.filled = true;
        let (endpoint, model) = (self.provider.base_url.clone(), self.provider.model.clone());
        self.provider_inputs
            .endpoint
            .update(cx, |input, cx| input.set_value(endpoint, window, cx));
        self.provider_inputs
            .model
            .update(cx, |input, cx| input.set_value(model, window, cx));
    }
}
