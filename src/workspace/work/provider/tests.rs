//! The provider preferences: the file they are kept in, the two families, and what counts as
//! configured. No window and no network.

use super::*;

fn key() -> Option<ApiKey> {
    ApiKey::new("sk-test-not-real")
}

fn openai_prefs(base_url: &str, key: Option<ApiKey>) -> ProviderPrefs {
    let mut prefs = ProviderPrefs::default();
    prefs.switch_kind(ProviderKind::OpenAi);
    prefs.base_url = base_url.into();
    prefs.key = key;
    prefs
}

#[test]
fn a_preferences_file_from_before_still_reads() {
    let mut prefs = ProviderPrefs::default();
    prefs.decode("model=claude-sonnet-5-5\neffort=low\nkey_saved=1\n");
    assert_eq!(prefs.kind, ProviderKind::Anthropic);
    assert_eq!(
        (prefs.model.as_str(), prefs.effort.as_deref()),
        ("claude-sonnet-5-5", Some("low"))
    );
    assert!(prefs.key_saved());
    assert_eq!(prefs.base_url, openai::OPENAI_BASE_URL);
}

#[test]
fn preferences_round_trip_for_both_families_and_never_hold_a_key() {
    let mut prefs = ProviderPrefs::default();
    prefs.decode(
        "provider=openai\nmodel=claude-haiku-5-5\neffort=max\nopenai.model=llama3.2\n\
         openai.effort=minimal\nbase_url=http://localhost:11434/v1\n\
         key_url=http://localhost:11434/v1\n",
    );
    assert_eq!(prefs.kind, ProviderKind::OpenAi);
    assert_eq!(
        (prefs.model.as_str(), prefs.effort.as_deref()),
        ("llama3.2", Some("minimal"))
    );
    assert_eq!(prefs.idle.model, "claude-haiku-5-5");
    assert!(prefs.key_saved());
    prefs.key = key();
    let text = prefs.encode();
    assert!(!text.contains("sk-test-not-real"));
    let mut again = ProviderPrefs::default();
    again.decode(&text);
    assert_eq!(again.encode(), text);
    assert_eq!(again.kind, ProviderKind::OpenAi);
    assert!(again.key_saved());
}

#[test]
fn values_the_api_does_not_know_are_ignored() {
    let mut prefs = ProviderPrefs::default();
    prefs.decode(
        "effort=turbo\nopenai.effort=none\nbase_url=http://127.0.0.1:1@evil.test\nmodel=\n\
         provider=nonsense\nkey_url=\n",
    );
    assert_eq!(
        prefs.effort.as_deref(),
        Some("high"),
        "an unknown effort changes nothing"
    );
    assert_eq!(prefs.idle.effort.as_deref(), Some("none"));
    assert_eq!(
        prefs.base_url,
        openai::OPENAI_BASE_URL,
        "an unsafe endpoint is not kept"
    );
    assert_eq!(prefs.model, DEFAULT_MODEL);
    assert_eq!(prefs.kind, ProviderKind::Anthropic);
    assert!(prefs.key_urls.is_empty());
}

#[test]
fn switching_families_keeps_each_ones_model_and_effort() {
    let mut prefs = ProviderPrefs::default();
    prefs.switch_kind(ProviderKind::OpenAi);
    assert_eq!(prefs.model, openai::DEFAULT_MODEL);
    assert_eq!(prefs.effort, None);
    prefs.model = "gpt-5.4".into();
    prefs.effort = Some("low".into());
    prefs.switch_kind(ProviderKind::Anthropic);
    assert_eq!(
        (prefs.model.as_str(), prefs.effort.as_deref()),
        (DEFAULT_MODEL, Some("high"))
    );
    prefs.switch_kind(ProviderKind::OpenAi);
    assert_eq!(
        (prefs.model.as_str(), prefs.effort.as_deref()),
        ("gpt-5.4", Some("low"))
    );
    assert_eq!(prefs.efforts(), openai::model_efforts("gpt-5.4"));
}

#[test]
fn what_counts_as_configured_and_who_answers() {
    let mut anthropic = ProviderPrefs::default();
    assert!(!anthropic.configured() && anthropic.current().is_none());
    anthropic.key = key();
    assert!(anthropic.configured());
    assert_eq!(anthropic.current().unwrap().name(), "anthropic");

    let cases = [
        ("https://api.openai.com/v1", true, true, "openai"),
        ("https://api.openai.com/v1", false, false, ""),
        (
            "https://openrouter.ai/api/v1",
            true,
            true,
            "openai-compatible",
        ),
        ("https://openrouter.ai/api/v1", false, false, ""),
        (
            "http://localhost:11434/v1",
            false,
            true,
            "openai-compatible",
        ),
        ("http://example.com/v1", true, false, ""),
        ("not a url", true, false, ""),
    ];
    for (base, with_key, configured, name) in cases {
        let prefs = openai_prefs(base, with_key.then(key).flatten());
        assert_eq!(prefs.configured(), configured, "{base} key={with_key}");
        assert_eq!(prefs.current().is_some(), configured, "{base}");
        if configured {
            assert_eq!(prefs.current().unwrap().name(), name, "{base}");
        }
    }
}

#[test]
fn the_composer_endpoint_label_omits_model_and_effort() {
    let openai = openai_prefs("https://api.openai.com/v1", key());
    assert_eq!(openai.endpoint_label(), "OpenAI API");
    let mut local = openai_prefs("http://localhost:11434/v1", None);
    local.model = "llama3.2".into();
    local.effort = Some("low".into());
    assert_eq!(local.endpoint_label(), "localhost");
    assert_eq!(ProviderPrefs::default().endpoint_label(), "Anthropic API");
}

#[test]
fn each_endpoint_has_its_own_credential_entry_and_model_list() {
    let mut prefs = ProviderPrefs::default();
    assert_eq!(prefs.credential_url(), CREDENTIAL_URL);
    prefs.switch_kind(ProviderKind::OpenAi);
    prefs.base_url = "https://openrouter.ai/api/v1/".into();
    assert_eq!(prefs.credential_url(), "https://openrouter.ai/api/v1");
    assert!(!prefs.key_saved());
    let url = prefs.credential_url();
    prefs.set_key_saved(&url, true);
    assert!(prefs.key_saved());
    prefs.base_url = "https://api.openai.com/v1".into();
    assert!(!prefs.key_saved(), "another endpoint, another key");
    prefs.set_key_saved(&url, false);
    prefs.base_url = "https://openrouter.ai/api/v1".into();
    assert!(!prefs.key_saved());

    assert_eq!(
        prefs.models(),
        vec![prefs.model.as_str()],
        "a compatible server has no known list"
    );
    prefs.base_url = "https://api.openai.com/v1".into();
    assert_eq!(prefs.models(), openai::MODELS.to_vec());
}

#[test]
fn the_api_follows_the_endpoint_until_the_user_chooses() {
    let mut prefs = openai_prefs("https://api.openai.com/v1", key());
    assert_eq!(prefs.effective_api(), Api::Responses);
    assert_eq!(prefs.openai_config().unwrap().api, Api::Responses);
    prefs.base_url = "http://localhost:11434/v1".into();
    assert_eq!(prefs.effective_api(), Api::Chat);
    assert_eq!(prefs.openai_config().unwrap().api, Api::Chat);
    prefs.api = Some(Api::Responses);
    assert_eq!(prefs.openai_config().unwrap().api, Api::Responses);
    let mut back = ProviderPrefs::default();
    back.decode(&prefs.encode());
    assert_eq!(back.api, Some(Api::Responses));
    back.decode("api=auto\napi=nonsense\n");
    assert_eq!(back.api, None);
}

#[test]
fn built_in_models_stay_listed_when_the_selection_changes() {
    let mut prefs = openai_prefs("https://api.openai.com/v1", key());
    prefs.decode("provider=openai\nopenai.model=gpt-5.5\n");
    assert_eq!(prefs.model, "gpt-5.5");
    prefs.select_model("gpt-6.2-astra");
    assert_eq!(prefs.models(), openai::MODELS);
    assert!(!prefs.models().contains(&"gpt-5.5"));
    assert!(prefs.models().contains(&"gpt-6-luna"));
    assert!(prefs.models().contains(&"gpt-6.2-sol"));
    assert!(prefs.efforts_for("gpt-6-luna").contains(&"max"));
    assert!(!prefs.efforts_for("gpt-6-luna").contains(&"minimal"));
    prefs.switch_kind(ProviderKind::Anthropic);
    assert!(prefs.models().contains(&"claude-fable-5-2"));
}

#[test]
fn legacy_and_new_custom_models_survive_switching_models_and_restarting() {
    let mut prefs = ProviderPrefs::default();
    prefs.decode("provider=openai\nbase_url=http://localhost:11434/v1\nopenai.model=llama3.2\n");
    prefs.select_model("qwen3:8b");
    prefs.select_model("llama3.2");

    let mut restored = ProviderPrefs::default();
    restored.decode(&prefs.encode());
    assert_eq!(restored.models(), vec!["llama3.2", "qwen3:8b"]);
    restored.base_url = "https://api.openai.com/v1".into();
    restored.select_model("gpt-5.5");
    assert!(!restored.models().contains(&"llama3.2"));
    assert!(!restored.models().contains(&"qwen3:8b"));
}

#[test]
fn compatible_endpoints_restore_their_own_model_and_api_after_restart() {
    let local = "http://localhost:11434/v1";
    let second = "http://localhost:1234/v1";
    let mut prefs = openai_prefs(openai::OPENAI_BASE_URL, key());
    assert!(prefs.change_openai_endpoint(local.into()));
    assert!(prefs.models().is_empty());
    assert!(!prefs.configured());
    assert_eq!(prefs.effective_api(), Api::Chat);
    prefs.select_model("qwen3:8b");
    prefs.effort = Some("high".into());
    prefs.api = Some(Api::Responses);
    assert!(prefs.change_openai_endpoint(second.into()));
    assert_eq!(prefs.effective_api(), Api::Chat);
    assert!(prefs.effort.is_none());

    let mut restored = ProviderPrefs::default();
    restored.decode(&prefs.encode());
    assert!(restored.models().is_empty());
    assert!(restored.change_openai_endpoint(local.into()));
    assert_eq!(restored.models(), vec!["qwen3:8b"]);
    assert_eq!(restored.model, "qwen3:8b");
    assert_eq!(restored.effort.as_deref(), Some("high"));
    assert_eq!(restored.effective_api(), Api::Responses);
    assert_eq!(
        restored.openai_config().unwrap().request_url().unwrap(),
        format!("{local}/responses")
    );
    assert!(restored.change_openai_endpoint(openai::OPENAI_BASE_URL.into()));
    assert_eq!(restored.model, openai::DEFAULT_MODEL);
}
