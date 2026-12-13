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
        for (url, model) in &self.custom_models {
            text.push_str(&format!("openai.custom_model={url}\t{model}\n"));
        }
        for (url, (profile, api)) in &self.endpoint_profiles {
            let fields = (
                url,
                &profile.model,
                effort(profile),
                api.map_or("auto", Api::id),
            );
            text.push_str(&format!(
                "openai.endpoint_profile={}\n",
                serde_json::json!(fields)
            ));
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
                "openai.model" if valid_model(value) => openai_profile.model = value.into(),
                "openai.endpoint_profile" => {
                    if let Ok((url, model, effort, api)) =
                        serde_json::from_str::<(String, String, String, String)>(value)
                        && let Ok(base) = openai::check_base(&url)
                        && valid_model(&model)
                    {
                        let mut profile = Profile {
                            model,
                            effort: None,
                        };
                        decode_effort(&effort, &openai::WIRE_EFFORTS, &mut profile.effort);
                        self.endpoint_profiles
                            .insert(base.url, (profile, Api::parse(&api)));
                    }
                }
                "openai.custom_model" => {
                    if let Some((url, model)) = value.split_once('\t')
                        && openai::check_base(url).is_ok()
                        && !model.is_empty()
                        && !model.chars().any(char::is_whitespace)
                    {
                        let entry = (url.trim_end_matches('/').into(), model.into());
                        if !self.custom_models.contains(&entry) {
                            self.custom_models.push(entry);
                        }
                    }
                }
                "openai.effort" => {
                    decode_effort(value, &openai::WIRE_EFFORTS, &mut openai_profile.effort)
                }
                "base_url" => {
                    if let Ok(base) = openai::check_base(value) {
                        self.base_url = base.url;
                    }
                }
                "api" => self.api = Api::parse(value),
                "key_saved" if value == "1" => self.key_urls.push(CREDENTIAL_URL.into()),
                "key_url" if !value.is_empty() => self.key_urls.push(value.into()),
                _ => {}
            }
        }
        self.key_urls.sort();
        self.key_urls.dedup();
        // Keep a legacy custom ID without adding retired catalog entries back to the menu.
        if !self.uses_official_openai_endpoint()
            || openai::model_efforts(&openai_profile.model) == openai::EFFORTS
        {
            self.remember_openai_model(&openai_profile.model);
        }
        self.kind = kind;
        let (active, idle) = match kind {
            ProviderKind::Anthropic => (anthropic, openai_profile),
            ProviderKind::OpenAi => (openai_profile, anthropic),
        };
        (self.model, self.effort, self.idle) = (active.model, active.effort, idle);
    }
}

fn valid_model(model: &str) -> bool {
    !model.chars().any(|c| c.is_whitespace() || c.is_control())
}
