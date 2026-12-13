use super::*;

fn key() -> Option<ApiKey> {
    ApiKey::new("sk-test-secret")
}

#[test]
fn the_url_is_the_base_plus_the_api_path() {
    let config = OpenAiConfig::openai(key().unwrap());
    assert_eq!(config.api, Api::Responses);
    assert_eq!(
        config.request_url().unwrap(),
        "https://api.openai.com/v1/responses"
    );
    let mut chat = config.clone();
    chat.api = Api::Chat;
    assert_eq!(
        chat.request_url().unwrap(),
        "https://api.openai.com/v1/chat/completions"
    );
    assert_eq!(config.name(), "openai");
    // Any other host defaults to Chat Completions, the API every compatible server has.
    assert_eq!(Api::for_base("http://localhost:11434/v1"), Api::Chat);
    assert_eq!(Api::parse("responses"), Some(Api::Responses));
    assert_eq!(Api::parse("nope"), None);
    for (given, want) in [
        (
            "https://openrouter.ai/api/v1/",
            "https://openrouter.ai/api/v1/chat/completions",
        ),
        (
            "https://x.example/openai/v1/chat/completions",
            "https://x.example/openai/v1/chat/completions",
        ),
        (
            "  http://localhost:11434/v1  ",
            "http://localhost:11434/v1/chat/completions",
        ),
        (
            "http://localhost/v1",
            "http://localhost/v1/chat/completions",
        ),
        ("http://[::1]:8080", "http://[::1]:8080/chat/completions"),
    ] {
        let config = OpenAiConfig::compatible(given, None);
        assert_eq!(config.request_url().as_deref(), Ok(want), "{given}");
        assert_eq!(config.name(), "openai-compatible");
    }
}

#[test]
fn credentials_only_travel_over_https_or_to_this_computer() {
    for hostile in [
        "http://127.0.0.1:80@evil.test",
        "http://localhost:1@evil.test/x",
        "http://127.0.0.1:9.evil.test",
        "http://127.0.0.1:",
        "http://example.com/v1",
        "https://api.openai.com/v1?x=1",
        "https://api.openai.com/v1#frag",
        "https://api.openai.com/../v1",
        "https://api.openai.com//v1",
        "https://exa mple.com",
        "https://ex\u{e4}mple.com",
        "https://example.com:99999",
        "ftp://example.com",
        "https://",
        "",
    ] {
        let config = OpenAiConfig::compatible(hostile, key());
        assert!(config.request_url().is_err(), "{hostile}");
    }
    let mut lan = OpenAiConfig::compatible("http://192.168.1.20:8000/v1", None);
    assert!(
        lan.request_url().is_err(),
        "plain http to a LAN host needs the opt-in"
    );
    lan.allow_plain_http = true;
    assert!(lan.request_url().is_ok());
    lan.key = key();
    lan.auth = Auth::Bearer;
    assert!(
        lan.request_url().is_err(),
        "a key never goes over plain http to another host"
    );
    assert!(OpenAiConfig::compatible("http://127.0.0.1:1/v1", key()).is_loopback());
    assert!(!OpenAiConfig::compatible("https://127.0.0.1:1/v1", key()).is_loopback());
    assert!(OpenAiConfig::compatible("http://localhost:1/v1", None).key_optional());
    assert!(!OpenAiConfig::openai(key().unwrap()).key_optional());
}

#[test]
fn presets_follow_the_documented_dialects() {
    let openai = OpenAiConfig::compatible("https://api.openai.com/v1", key());
    assert_eq!(openai.dialect, Dialect::openai());
    let other = OpenAiConfig::compatible("https://openrouter.ai/api/v1", key());
    assert_eq!(other.dialect.token_param, TokenParam::MaxTokens);
    assert!(!other.dialect.store_false && !other.dialect.reasoning_effort);
    assert!(!format!("{other:?}").contains("secret"));
}

#[test]
fn headers_that_could_split_a_request_are_refused() {
    let mut config = OpenAiConfig::compatible("https://x.example/v1", key());
    config.headers.push(("X-Title".into(), "ok".into()));
    assert!(config.request_url().is_ok());
    config.headers.push(("X-Bad".into(), "a\r\nb: c".into()));
    assert!(config.request_url().is_err());
    config.headers.pop();
    config.organization = Some("org\n".into());
    assert!(config.request_url().is_err());
}
