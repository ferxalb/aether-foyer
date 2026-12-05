//! `agent.conf`: the provider preferences as `key=value` lines. Unknown keys and unusable
//! values are ignored, and files written before a key existed read as before.

use super::super::provider_kind::{Profile, ProviderKind};
use super::{CREDENTIAL_URL, ProviderPrefs, decode_effort};
use crate::harness::anthropic::request::EFFORTS;
use crate::harness::openai::Api;
use crate::harness::openai::config as openai;

impl ProviderPrefs {
    pub(super) fn encode(&self) -> String {
        let (anthropic, openai) = self.profiles();
        let effort = |p: &Profile| p.effort.clone().unwrap_or_else(|| "default".into());
        let mut text = format!(
            "provider={}\nmodel={}\neffort={}\nopenai.model={}\nopenai.effort={}\nbase_url={}\napi={}\n",
            self.kind.id(),
            anthropic.model,
            effort(&anthropic),
            openai.model,
            effort(&openai),
            self.base_url,
            self.api.map_or("auto", Api::id)
        );
        // `key_saved` is how the Anthropic key has always been recorded.
        if self.key_urls.iter().any(|u| u == CREDENTIAL_URL) {
            text.push_str("key_saved=1\n");
        }
        for url in self.key_urls.iter().filter(|u| *u != CREDENTIAL_URL) {
            text.push_str(&format!("key_url={url}\n"));
        }
        text
    }

    pub(super) fn decode(&mut self, text: &str) {
        let (mut anthropic, mut openai_profile) = self.profiles();
        let mut kind = self.kind;
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key {
                "provider" => kind = ProviderKind::parse(value),
                "model" if !value.is_empty() => anthropic.model = value.into(),
                "effort" => decode_effort(value, &EFFORTS, &mut anthropic.effort),
                "openai.model" if !value.is_empty() => openai_profile.model = value.into(),
                "openai.effort" => {
                    decode_effort(value, &openai::WIRE_EFFORTS, &mut openai_profile.effort)
                }
                "base_url" if openai::check_base(value).is_ok() => self.base_url = value.into(),
                "api" => self.api = Api::parse(value),
                "key_saved" if value == "1" => self.key_urls.push(CREDENTIAL_URL.into()),
                "key_url" if !value.is_empty() => self.key_urls.push(value.into()),
                _ => {}
            }
        }
        self.key_urls.sort();
        self.key_urls.dedup();
        self.kind = kind;
        let (active, idle) = match kind {
            ProviderKind::Anthropic => (anthropic, openai_profile),
            ProviderKind::OpenAi => (openai_profile, anthropic),
        };
        (self.model, self.effort, self.idle) = (active.model, active.effort, idle);
    }
}
