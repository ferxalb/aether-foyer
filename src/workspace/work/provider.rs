//! The model provider the work surface sends agent turns to, and its preferences.
//!
//! The API key is kept in the system credential store (Keychain on macOS, the Secret Service
//! on Linux) through GPUI's credential API, never in the configuration, the work history or a
//! log. Foyer reads it only if a key was saved from Settings (`key_urls`), so an unused
//! provider never touches the credential store. The credential entry is named by the
//! endpoint it is for. Family (Anthropic or OpenAI-compatible, see `provider_kind`), endpoint,
//! model and effort are plain preferences in `agent.conf` beside the work history (written
//! atomically).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::Context;

use super::WorkSurface;
use super::provider_kind::{Profile, ProviderKind};
use crate::harness::anthropic::request::{DEFAULT_MODEL, EFFORTS, MODELS};
use crate::harness::anthropic::{Anthropic, AnthropicConfig, ApiKey};
use crate::harness::openai::Api;
use crate::harness::openai::config as openai;
use crate::harness::openai::{OpenAi, OpenAiConfig};
use crate::harness::provider::Provider;

/// The credential store entry (documented API-key authentication for the Messages API).
pub(super) const CREDENTIAL_URL: &str = "https://api.anthropic.com";
const CREDENTIAL_USER: &str = "aether-foyer";

#[derive(Clone, Debug, PartialEq)]
pub(super) enum KeyState {
    /// No key was saved.
    Missing,
    Loading,
    Ready,
    /// The credential store could not be read or written.
    Error(String),
}

pub(super) struct ProviderPrefs {
    pub model: String,
    pub effort: Option<String>,
    pub key_state: KeyState,
    key: Option<ApiKey>,
    /// A provider set directly (demo mode, tests): no key, no network.
    fixture: Option<(Arc<dyn Provider>, &'static str)>,
    file: Option<PathBuf>,
    /// The credential store entries a key was saved to (an endpoint URL each).
    key_urls: Vec<String>,
    custom_models: Vec<(String, String)>,
    endpoint_profiles: BTreeMap<String, (Profile, Option<Api>)>,
    pub kind: ProviderKind,
    /// The base URL of the OpenAI family.
    pub base_url: String,
    /// The API chosen for it; `None`: the one that suits the endpoint (see [`Api::for_base`]).
    pub api: Option<Api>,
    /// Why the endpoint last typed in Settings was not used.
    pub endpoint_error: Option<String>,
    /// The model and effort of the family that is not in use.
    idle: Profile,
}

impl Default for ProviderPrefs {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.into(),
            effort: Some("high".into()),
            key_state: KeyState::Missing,
            key: None,
            fixture: None,
            file: None,
            key_urls: Vec::new(),
            custom_models: Vec::new(),
            endpoint_profiles: BTreeMap::new(),
            kind: ProviderKind::Anthropic,
            base_url: openai::OPENAI_BASE_URL.into(),
            api: None,
            endpoint_error: None,
            idle: Profile {
                model: openai::DEFAULT_MODEL.into(),
                effort: None,
            },
        }
    }
}

impl ProviderPrefs {
    pub fn current(&self) -> Option<Arc<dyn Provider>> {
        if let Some((p, _)) = &self.fixture {
            return Some(p.clone());
        }
        match self.kind {
            ProviderKind::Anthropic => {
                let key = self.key.clone()?;
                Some(Arc::new(Anthropic::new(AnthropicConfig::new(key))))
            }
            ProviderKind::OpenAi => {
                let config = self.openai_config()?;
                Some(Arc::new(OpenAi::new(config)))
            }
        }
    }

    /// The OpenAI-family configuration, if the endpoint is usable and has the key it needs.
    fn openai_config(&self) -> Option<OpenAiConfig> {
        if self.model.is_empty() {
            return None;
        }
        let mut config = OpenAiConfig::compatible(self.base_url.clone(), self.key.clone());
        config.api = self.effective_api();
        config.request_url().ok()?;
        (config.key.is_some() || config.key_optional()).then_some(config)
    }

    /// The API requests go to: the user's choice, else the one that suits the endpoint.
    pub fn effective_api(&self) -> Api {
        self.api.unwrap_or_else(|| Api::for_base(&self.base_url))
    }

    /// A scripted stand-in is answering: no model is involved.
    pub fn is_fixture(&self) -> bool {
        self.fixture.is_some()
    }

    pub fn configured(&self) -> bool {
        self.fixture.is_some()
            || match self.kind {
                ProviderKind::Anthropic => self.key.is_some(),
                ProviderKind::OpenAi => self.openai_config().is_some(),
            }
    }

    /// Who the turn goes to, as the composer states it.
    pub fn endpoint_label(&self) -> String {
        match (&self.fixture, self.kind) {
            (Some((_, name)), _) => (*name).to_string(),
            (None, ProviderKind::Anthropic) => "Anthropic API".into(),
            (None, ProviderKind::OpenAi) => openai::endpoint_label(&self.base_url),
        }
    }

    fn uses_official_openai_endpoint(&self) -> bool {
        openai::host_of(&self.base_url).as_deref() == Some("api.openai.com")
    }

    pub(super) fn uses_compatible_endpoint(&self) -> bool {
        self.kind == ProviderKind::OpenAi && !self.uses_official_openai_endpoint()
    }

    pub(super) fn compatible_endpoints(&self) -> Vec<&str> {
        let mut endpoints: Vec<_> = std::iter::once(self.base_url.as_str())
            .chain(self.endpoint_profiles.keys().map(String::as_str))
            .chain(self.custom_models.iter().map(|(url, _)| url.as_str()))
            .filter(|url| openai::host_of(url).is_some_and(|host| host != "api.openai.com"))
            .collect();
        endpoints.sort_unstable();
        endpoints.dedup();
        endpoints
    }

    fn openai_builtin_models(&self) -> &'static [&'static str] {
        if self.uses_official_openai_endpoint() {
            &openai::MODELS
        } else {
            &[]
        }
    }

    pub fn models(&self) -> Vec<&str> {
        let mut models = match self.kind {
            ProviderKind::Anthropic => MODELS.to_vec(),
            ProviderKind::OpenAi => self.openai_builtin_models().to_vec(),
        };
        if self.kind == ProviderKind::OpenAi {
            let endpoint = self.credential_url();
            for (url, model) in &self.custom_models {
                if url == &endpoint && !models.contains(&model.as_str()) {
                    models.push(model);
                }
            }
        }
        if !self.model.is_empty() && !models.contains(&self.model.as_str()) {
            models.push(&self.model);
        }
        models
    }

    fn remember_openai_model(&mut self, model: &str) {
        if model.is_empty()
            || model.chars().any(char::is_whitespace)
            || self.openai_builtin_models().contains(&model)
        {
            return;
        }
        let entry = (
            self.base_url.trim().trim_end_matches('/').to_owned(),
            model.to_owned(),
        );
        if !self.custom_models.contains(&entry) {
            self.custom_models.push(entry);
        }
    }

    pub(super) fn change_openai_endpoint(&mut self, url: String) -> bool {
        let previous = self.credential_url();
        if previous == url {
            return false;
        }
        let profile = Profile {
            model: std::mem::take(&mut self.model),
            effort: self.effort.take(),
        };
        self.endpoint_profiles
            .insert(previous, (profile, self.api.take()));
        let saved = self.endpoint_profiles.remove(&url);
        self.base_url = url;
        if let Some((profile, api)) = saved {
            self.model = profile.model;
            self.effort = profile.effort;
            self.api = api;
        } else if self.uses_official_openai_endpoint() {
            self.model = openai::DEFAULT_MODEL.into();
        } else if let Some((_, model)) = self
            .custom_models
            .iter()
            .find(|(url, _)| url == &self.base_url)
        {
            self.model.clone_from(model);
        }
        true
    }

    pub(super) fn select_model(&mut self, model: &str) {
        if self.kind == ProviderKind::OpenAi {
            self.remember_openai_model(model);
        }
        self.model = model.into();
    }

    pub fn efforts(&self) -> &'static [&'static str] {
        self.efforts_for(&self.model)
    }

    pub fn efforts_for(&self, model: &str) -> &'static [&'static str] {
        match self.kind {
            ProviderKind::Anthropic => &EFFORTS,
            ProviderKind::OpenAi if self.uses_official_openai_endpoint() => {
                openai::model_efforts(model)
            }
            ProviderKind::OpenAi => &openai::EFFORTS,
        }
    }

    pub fn effective_effort(&self) -> Option<&str> {
        let effort = self.effort.as_deref()?;
        if self.kind == ProviderKind::OpenAi
            && self.uses_official_openai_endpoint()
            && self.efforts() != openai::EFFORTS
        {
            return self.efforts().contains(&effort).then_some(effort);
        }
        Some(effort)
    }

    /// Makes `kind` the family in use, keeping the other's model and effort.
    pub fn switch_kind(&mut self, kind: ProviderKind) {
        if self.kind == kind {
            return;
        }
        std::mem::swap(&mut self.model, &mut self.idle.model);
        std::mem::swap(&mut self.effort, &mut self.idle.effort);
        self.kind = kind;
    }

    /// The credential store entry of the endpoint in use.
    pub fn credential_url(&self) -> String {
        match self.kind {
            ProviderKind::Anthropic => CREDENTIAL_URL.into(),
            ProviderKind::OpenAi => self.base_url.trim().trim_end_matches('/').into(),
        }
    }

    /// A key was saved for the endpoint in use.
    pub fn key_saved(&self) -> bool {
        self.key_saved_for(&self.credential_url())
    }

    pub(super) fn key_saved_for(&self, url: &str) -> bool {
        self.key_urls
            .iter()
            .any(|saved| saved == url.trim_end_matches('/'))
    }

    fn set_key_saved(&mut self, url: &str, saved: bool) {
        self.key_urls.retain(|u| u != url);
        if saved {
            self.key_urls.push(url.to_string());
        }
    }

    /// The key in memory is not the endpoint's any more.
    pub fn forget_key(&mut self) {
        self.key = None;
        self.key_state = KeyState::Missing;
    }

    /// `(Anthropic, OpenAI)` model and effort, whichever is in use.
    fn profiles(&self) -> (Profile, Profile) {
        let active = Profile {
            model: self.model.clone(),
            effort: self.effort.clone(),
        };
        match self.kind {
            ProviderKind::Anthropic => (active, self.idle.clone()),
            ProviderKind::OpenAi => (self.idle.clone(), active),
        }
    }

    pub fn save(&self) {
        let Some(file) = &self.file else { return };
        let temp = file.with_extension("conf.tmp");
        if std::fs::write(&temp, self.encode()).is_ok() {
            let _ = std::fs::rename(&temp, file);
        }
    }
}

impl WorkSurface {
    /// Reads the preferences in `dir` and, if a key was saved, loads it in the background.
    pub fn attach_provider_prefs(&mut self, dir: Option<PathBuf>, cx: &mut Context<Self>) {
        self.agents.dir = dir.clone();
        let prefs = &mut self.provider;
        prefs.file = dir.map(|d| d.join("agent.conf"));
        if let Some(text) = prefs
            .file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
        {
            prefs.decode(&text);
        }
        // The model picker and the settings fields are filled by the next render.
        self.update_placeholder_later = true;
        let prefs = &mut self.provider;
        if prefs.key_saved() && prefs.fixture.is_none() {
            prefs.key_state = KeyState::Loading;
            let endpoint = prefs.credential_url();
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
    }

    pub(super) fn key_loaded(
        &mut self,
        result: Result<Option<(String, Vec<u8>)>, String>,
        cx: &mut Context<Self>,
    ) {
        let prefs = &mut self.provider;
        let key = result.map(|found| {
            found
                .and_then(|(_, bytes)| String::from_utf8(bytes).ok())
                .and_then(ApiKey::new)
        });
        match key {
            Ok(Some(key)) => {
                prefs.key = Some(key);
                prefs.key_state = KeyState::Ready;
            }
            Ok(None) => prefs.key_state = KeyState::Missing,
            Err(e) => prefs.key_state = KeyState::Error(e),
        }
        self.update_placeholder_later = true;
        cx.notify();
    }

    /// Saves `key` in the credential store; it is used once the store confirms.
    pub fn save_api_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(key) = ApiKey::new(key) else {
            self.provider.key_state = KeyState::Error("That is not an API key.".into());
            return cx.notify();
        };
        self.provider.key_state = KeyState::Loading;
        let url = self.provider.credential_url();
        let write = cx.write_credentials(&url, CREDENTIAL_USER, key.expose_for_storage());
        cx.spawn(async move |this, cx| {
            let result = write.await;
            this.update(cx, |this, cx| match result {
                Ok(()) => {
                    this.provider.set_key_saved(&url, true);
                    this.provider.save();
                    // The endpoint may have changed while the store worked: the key is only
                    // used for the one it was saved for.
                    if this.provider.credential_url() == url {
                        this.key_loaded(
                            Ok(Some((String::new(), key.expose_for_storage().to_vec()))),
                            cx,
                        );
                    } else {
                        cx.notify();
                    }
                }
                Err(e) if this.provider.credential_url() == url => {
                    this.provider.key_state = KeyState::Error(e.to_string());
                    cx.notify();
                }
                Err(_) => {}
            })
        })
        .detach();
    }

    pub fn remove_api_key(&mut self, cx: &mut Context<Self>) {
        let url = self.provider.credential_url();
        self.provider.forget_key();
        self.provider.set_key_saved(&url, false);
        self.provider.save();
        cx.delete_credentials(&url).detach();
        cx.notify();
    }

    pub(super) fn set_model(&mut self, model: &str, cx: &mut Context<Self>) {
        self.provider.select_model(model);
        self.provider.save();
        cx.notify();
    }

    /// Uses `provider` instead of the configured one (demo mode and tests; never sent to a
    /// network unless the provider itself does).
    pub fn use_fixture_provider(&mut self, provider: Arc<dyn Provider>, name: &'static str) {
        self.provider.fixture = Some((provider, name));
        // Turns record this as their model, so nothing reads as real model activity.
        self.provider.model = name.to_string();
        self.update_placeholder_later = true;
    }
}

/// `default` is the provider's own default; anything else must be an effort the API knows.
fn decode_effort(value: &str, known: &[&str], slot: &mut Option<String>) {
    if value == "default" {
        *slot = None;
    } else if known.contains(&value) {
        *slot = Some(value.into());
    }
}

mod codec;

#[cfg(test)]
mod tests;
