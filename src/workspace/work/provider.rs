//! The model provider the work surface sends agent turns to, and its preferences.
//!
//! The API key is kept in the system credential store (Keychain on macOS, the Secret Service
//! on Linux) through GPUI's credential API, never in the configuration, the work history or a
//! log. Foyer reads it only if a key was saved from Settings (`key_saved`), so an unused
//! provider never touches the credential store. Model and effort are plain preferences in
//! `agent.conf` beside the work history (written atomically).

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::Context;

use super::WorkSurface;
use crate::harness::anthropic::request::{DEFAULT_MODEL, EFFORTS, MODELS};
use crate::harness::anthropic::{Anthropic, AnthropicConfig, ApiKey};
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
    key_saved: bool,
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
            key_saved: false,
        }
    }
}

impl ProviderPrefs {
    pub fn current(&self) -> Option<Arc<dyn Provider>> {
        if let Some((p, _)) = &self.fixture {
            return Some(p.clone());
        }
        let key = self.key.clone()?;
        Some(Arc::new(Anthropic::new(AnthropicConfig::new(key))))
    }

    /// A scripted stand-in is answering: no model is involved.
    pub fn is_fixture(&self) -> bool {
        self.fixture.is_some()
    }

    pub fn configured(&self) -> bool {
        self.fixture.is_some() || self.key.is_some()
    }

    /// Who the turn goes to, as the composer states it.
    pub fn label(&self) -> String {
        let effort = self
            .effort
            .as_deref()
            .map(|e| format!(" · {e} effort"))
            .unwrap_or_default();
        match &self.fixture {
            Some((_, name)) => (*name).to_string(),
            None => format!("Anthropic API · {}{effort}", self.model),
        }
    }

    pub fn models(&self) -> Vec<&str> {
        let mut models: Vec<&str> = MODELS.to_vec();
        if !models.contains(&self.model.as_str()) {
            models.push(&self.model);
        }
        models
    }

    pub fn efforts() -> [&'static str; 5] {
        EFFORTS
    }

    fn encode(&self) -> String {
        format!(
            "model={}\neffort={}\nkey_saved={}\n",
            self.model,
            self.effort.as_deref().unwrap_or("default"),
            u8::from(self.key_saved)
        )
    }

    fn decode(&mut self, text: &str) {
        for line in text.lines() {
            match line.split_once('=') {
                Some(("model", m)) if !m.trim().is_empty() => self.model = m.trim().into(),
                Some(("effort", "default")) => self.effort = None,
                Some(("effort", e)) if EFFORTS.contains(&e.trim()) => {
                    self.effort = Some(e.trim().into())
                }
                Some(("key_saved", v)) => self.key_saved = v.trim() == "1",
                _ => {}
            }
        }
    }

    fn save(&self) {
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
        let prefs = &mut self.provider;
        prefs.file = dir.map(|d| d.join("agent.conf"));
        if let Some(text) = prefs
            .file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
        {
            prefs.decode(&text);
        }
        if prefs.key_saved && prefs.fixture.is_none() {
            prefs.key_state = KeyState::Loading;
            let read = cx.read_credentials(CREDENTIAL_URL);
            cx.spawn(async move |this, cx| {
                let result = read.await;
                this.update(cx, |this, cx| {
                    this.key_loaded(result.map_err(|e| e.to_string()), cx)
                })
            })
            .detach();
        }
    }

    fn key_loaded(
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
        let write = cx.write_credentials(CREDENTIAL_URL, CREDENTIAL_USER, key.expose_for_storage());
        cx.spawn(async move |this, cx| {
            let result = write.await;
            this.update(cx, |this, cx| match result {
                Ok(()) => {
                    this.provider.key_saved = true;
                    this.provider.save();
                    this.key_loaded(
                        Ok(Some((String::new(), key.expose_for_storage().to_vec()))),
                        cx,
                    );
                }
                Err(e) => {
                    this.provider.key_state = KeyState::Error(e.to_string());
                    cx.notify();
                }
            })
        })
        .detach();
    }

    pub fn remove_api_key(&mut self, cx: &mut Context<Self>) {
        self.provider.key = None;
        self.provider.key_saved = false;
        self.provider.key_state = KeyState::Missing;
        self.provider.save();
        cx.delete_credentials(CREDENTIAL_URL).detach();
        cx.notify();
    }

    pub(super) fn set_model(&mut self, model: &str, cx: &mut Context<Self>) {
        self.provider.model = model.into();
        self.provider.save();
        cx.notify();
    }

    pub(super) fn set_effort(&mut self, effort: Option<&str>, cx: &mut Context<Self>) {
        self.provider.effort = effort.map(Into::into);
        self.provider.save();
        cx.notify();
    }

    /// Uses `provider` instead of the configured one (demo mode and tests; never sent to a
    /// network unless the provider itself does).
    pub fn use_fixture_provider(&mut self, provider: Arc<dyn Provider>, name: &'static str) {
        self.provider.fixture = Some((provider, name));
        // Turns record this as their model, so nothing reads as real model activity.
        self.provider.model = name.to_string();
        self.mode = crate::work::composer::Mode::Instruct;
        self.update_placeholder_later = true;
    }
}
