//! The adapter's configuration and the endpoint rules.
//!
//! One adapter serves OpenAI and servers that speak its Chat Completions dialect (Ollama, LM
//! Studio, vLLM, llama.cpp, OpenRouter, Azure's `/openai/v1`, ...). They differ in a handful of
//! request details, which are plain switches here ([`Dialect`] presets) instead of branches
//! scattered through the code.
//!
//! The endpoint is a *base URL* with its version path, exactly as the OpenAI SDKs take it
//! (`https://api.openai.com/v1`); the adapter appends `/chat/completions`. Credentials only
//! travel over `https`, except to a loopback server (and, if the user opted in, to a keyless
//! plain-http server). Redirects are never followed, so a key cannot move to another host.

use std::time::Duration;

use super::retry::RetryPolicy;
use crate::harness::anthropic::ApiKey;

pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_MODEL: &str = "gpt-6.2-sol";
/// Rendered tokens at which the Responses API compacts by default.
pub const DEFAULT_COMPACTION: u64 = 100_000;
/// Models offered in the model picker. Any model id can be configured.
pub const MODELS: [&str; 4] = [
    "gpt-6.2-astra",
    DEFAULT_MODEL,
    "gpt-6.1-terra",
    "gpt-6-luna",
];
/// Efforts offered in Settings (`reasoning_effort`).
pub const EFFORTS: [&str; 5] = ["minimal", "low", "medium", "high", "xhigh"];
/// Every value the API documents for `reasoning_effort`; nothing else is ever sent.
pub const WIRE_EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Reasoning levels for known first-party models.
pub fn model_efforts(model: &str) -> &'static [&'static str] {
    match model {
        "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.1-sol" | "gpt-6-astra" => &WIRE_EFFORTS[2..],
        "gpt-6.1-terra" | "gpt-6-sol" | "gpt-6-luna" | "gpt-5.6-sol" | "gpt-5.6-terra"
        | "gpt-5.6-luna" => &["none", "low", "medium", "high", "xhigh", "max"],
        "gpt-5.5" | "gpt-5.4" | "gpt-5.4-mini" => &["none", "low", "medium", "high", "xhigh"],
        _ => &EFFORTS,
    }
}

/// Which request field carries the output limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenParam {
    /// `max_completion_tokens`: what OpenAI documents (`max_tokens` is deprecated there and
    /// rejected by its reasoning models).
    MaxCompletionTokens,
    /// `max_tokens`: what most compatible servers read.
    MaxTokens,
}

/// Which of the API's endpoints a request goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    /// `POST /responses`: OpenAI's current API, and the only one that keeps a reasoning model's
    /// reasoning across tool calls without the provider storing the conversation.
    Responses,
    /// `POST /chat/completions`: what most compatible servers implement.
    Chat,
}

impl Api {
    pub fn id(self) -> &'static str {
        match self {
            Self::Responses => "responses",
            Self::Chat => "chat",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id.trim() {
            "responses" => Some(Self::Responses),
            "chat" => Some(Self::Chat),
            _ => None,
        }
    }

    pub fn path(self) -> &'static str {
        match self {
            Self::Responses => "/responses",
            Self::Chat => "/chat/completions",
        }
    }

    /// OpenAI itself speaks Responses; any other server is assumed to speak Chat Completions
    /// (the one every compatible server has), unless the user chooses otherwise.
    pub fn for_base(base_url: &str) -> Self {
        if host_of(base_url).as_deref() == Some("api.openai.com") {
            Self::Responses
        } else {
            Self::Chat
        }
    }
}

/// How the key is presented.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Auth {
    /// `Authorization: Bearer <key>` (OpenAI and most servers).
    Bearer,
    /// No credentials (local servers).
    None,
}

/// What the server understands beyond the common core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialect {
    pub token_param: TokenParam,
    /// Send `reasoning_effort`.
    pub reasoning_effort: bool,
    /// Send `store: false`, so the provider keeps no copy of the conversation.
    pub store_false: bool,
    /// Ask for the final usage chunk (`stream_options.include_usage`).
    pub include_usage: bool,
}

impl Dialect {
    pub fn openai() -> Self {
        Self {
            token_param: TokenParam::MaxCompletionTokens,
            reasoning_effort: true,
            store_false: true,
            include_usage: true,
        }
    }

    /// The conservative core: what every compatible server accepts.
    pub fn compatible() -> Self {
        Self {
            token_param: TokenParam::MaxTokens,
            reasoning_effort: false,
            store_false: false,
            include_usage: true,
        }
    }
}

/// Optional comparison settings for the opt-in live evaluator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PromptCache {
    #[default]
    Default,
    Baseline,
    Breakpoint,
    ExplicitOnly,
    Extended,
}

#[derive(Clone, Debug)]
pub struct OpenAiConfig {
    /// The base URL as given; use [`OpenAiConfig::request_url`] for the checked one.
    pub base_url: String,
    pub key: Option<ApiKey>,
    pub auth: Auth,
    pub dialect: Dialect,
    pub api: Api,
    /// `OpenAI-Organization` / `OpenAI-Project`.
    pub organization: Option<String>,
    pub project: Option<String>,
    /// Further headers (`HTTP-Referer` for OpenRouter, ...). Never the key.
    pub headers: Vec<(String, String)>,
    /// Allow plain http to a non-loopback server, only when no key is sent.
    pub allow_plain_http: bool,
    /// No byte for this long ends the request as stalled.
    pub stall: Duration,
    pub retry: RetryPolicy,
    /// Server-side compaction on the Responses API (`context_management` with a
    /// `compaction` entry): the rendered tokens at which the server compacts, for OpenAI's own
    /// API and the models documented to support it. `None` turns it off. Foyer's own context
    /// window stays the fallback.
    pub compaction: Option<u64>,
    pub prompt_cache: PromptCache,
}

impl OpenAiConfig {
    /// OpenAI itself.
    #[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
    pub fn openai(key: ApiKey) -> Self {
        Self::new(OPENAI_BASE_URL, Some(key), Dialect::openai())
    }

    /// Any server that speaks Chat Completions. The key is optional (local servers).
    pub fn compatible(base_url: impl Into<String>, key: Option<ApiKey>) -> Self {
        let base_url = base_url.into();
        let dialect = if host_of(&base_url).as_deref() == Some("api.openai.com") {
            Dialect::openai()
        } else {
            Dialect::compatible()
        };
        Self::new(base_url, key, dialect)
    }

    fn new(base_url: impl Into<String>, key: Option<ApiKey>, dialect: Dialect) -> Self {
        let base_url = base_url.into();
        let api = Api::for_base(&base_url);
        let auth = if key.is_some() {
            Auth::Bearer
        } else {
            Auth::None
        };
        Self {
            base_url,
            key,
            auth,
            dialect,
            api,
            organization: None,
            project: None,
            headers: Vec::new(),
            allow_plain_http: false,
            stall: Duration::from_secs(120),
            retry: RetryPolicy::default(),
            compaction: Some(DEFAULT_COMPACTION),
            prompt_cache: PromptCache::Default,
        }
    }

    /// The request URL (`/responses` or `/chat/completions`), or why the endpoint is not acceptable.
    pub fn request_url(&self) -> Result<String, String> {
        let base = check_base(&self.base_url)?;
        if !base.https && !base.loopback && !(self.allow_plain_http && self.sends_no_key()) {
            return Err(format!(
                "{} is not an https endpoint; credentials and code are only sent over https \
                 (plain http is allowed for this computer, or for a server that takes no key \
                 once you allow it)",
                base.url
            ));
        }
        for (name, value) in &self.headers {
            if !header_name_ok(name) || !header_value_ok(value) {
                return Err(format!("the header `{name}` is not valid"));
            }
        }
        for value in self.organization.iter().chain(&self.project) {
            if !header_value_ok(value) {
                return Err("the organization or project id is not valid".into());
            }
        }
        Ok(format!("{}{}", base.url, self.api.path()))
    }

    /// True for a plain-http server on this computer (never for a remote host).
    #[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
    pub fn is_loopback(&self) -> bool {
        check_base(&self.base_url).is_ok_and(|b| !b.https && b.loopback)
    }

    /// A server on this computer needs no key; any other one does.
    pub fn key_optional(&self) -> bool {
        check_base(&self.base_url).is_ok_and(|b| b.loopback)
    }

    /// The name recorded with each turn.
    pub fn name(&self) -> &'static str {
        if host_of(&self.base_url).as_deref() == Some("api.openai.com") {
            "openai"
        } else {
            "openai-compatible"
        }
    }

    fn sends_no_key(&self) -> bool {
        self.key.is_none() || self.auth == Auth::None
    }
}

/// Who the endpoint is, as the composer states it: `OpenAI API`, or the server's host.
pub fn endpoint_label(base_url: &str) -> String {
    match host_of(base_url).as_deref() {
        Some("api.openai.com") => "OpenAI API".into(),
        Some(host) => host.to_string(),
        None => "OpenAI-compatible endpoint".into(),
    }
}

/// A validated base URL.
#[derive(Debug, PartialEq, Eq)]
pub struct Base {
    /// Without a trailing slash or a pasted `/chat/completions`.
    pub url: String,
    pub https: bool,
    pub loopback: bool,
}

/// The lowercase host of a valid base URL.
pub fn host_of(base_url: &str) -> Option<String> {
    check_base(base_url).ok().map(|b| {
        let rest = b.url.split_once("://").map_or("", |(_, rest)| rest);
        let authority = rest.split('/').next().unwrap_or_default();
        let host = match authority.rsplit_once(':') {
            Some((host, port)) if port.bytes().all(|c| c.is_ascii_digit()) => host,
            _ => authority,
        };
        host.to_ascii_lowercase()
    })
}

/// Checks the shape of a base URL. A prefix check is not enough: `http://127.0.0.1:80@evil.test`
/// has the host `evil.test`, so userinfo, queries, fragments and anything unusual are refused
/// outright instead of being interpreted.
pub fn check_base(raw: &str) -> Result<Base, String> {
    let text = raw.trim();
    let text = text.trim_end_matches('/');
    let text = text
        .strip_suffix("/chat/completions")
        .or_else(|| text.strip_suffix("/responses"))
        .unwrap_or(text);
    let bad = |c: char| c.is_whitespace() || c.is_control() || !c.is_ascii() || "\\@?#".contains(c);
    if text.chars().any(bad) {
        return Err("the endpoint holds a character that is not allowed in a base URL".into());
    }
    let (https, rest) = match (text.strip_prefix("https://"), text.strip_prefix("http://")) {
        (Some(rest), _) => (true, rest),
        (_, Some(rest)) => (false, rest),
        _ => {
            return Err(
                "the endpoint must start with https:// (or http:// for this computer)".into(),
            );
        }
    };
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    let (host, port) = split_authority(authority)?;
    if let Some(port) = port
        && !matches!(port.parse::<u32>(), Ok(1..=65535))
    {
        return Err(format!("`{port}` is not a port"));
    }
    if path
        .split('/')
        .skip(1)
        .any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Err("the endpoint path is not valid".into());
    }
    Ok(Base {
        url: text.to_string(),
        https,
        loopback: matches!(
            host.to_ascii_lowercase().as_str(),
            "127.0.0.1" | "localhost" | "[::1]"
        ),
    })
}

fn split_authority(authority: &str) -> Result<(&str, Option<&str>), String> {
    let (host, port) = if authority.starts_with('[') {
        let end = authority
            .find(']')
            .ok_or("the endpoint host is not valid")?;
        let rest = &authority[end + 1..];
        match rest.strip_prefix(':') {
            Some(port) => (&authority[..=end], Some(port)),
            None if rest.is_empty() => (&authority[..=end], None),
            None => return Err("the endpoint host is not valid".into()),
        }
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let name_ok = if host.starts_with('[') {
        host.len() > 2
            && host[1..host.len() - 1]
                .bytes()
                .all(|c| c.is_ascii_hexdigit() || c == b':' || c == b'.')
    } else {
        !host.is_empty()
            && !host.starts_with(['.', '-'])
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'.')
    };
    if !name_ok {
        return Err("the endpoint host is not valid".into());
    }
    if port.is_some_and(|p| p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit())) {
        return Err("the endpoint port is not valid".into());
    }
    Ok((host, port))
}

fn header_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
}

fn header_value_ok(value: &str) -> bool {
    value
        .bytes()
        .all(|c| c == b'\t' || (0x20..0x7f).contains(&c))
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
