//! OpenAI-style API errors, from an HTTP status or an `error` object inside the stream, as
//! [`ProviderError`]s. The envelope is `{"error": {"message", "type", "param", "code"}}`;
//! compatible servers also answer with `{"message"}`, `{"detail"}`, a bare string or plain
//! text, and all of those are read. The message shown is the server's own, with the
//! credential removed should a server echo it back.
//!
//! The statuses follow the SDKs' error classes: 400/422 bad request, 401 authentication,
//! 403 permission, 404 not found, 408 timeout, 409 conflict, 429 rate limit, 5xx server.
//! A 429 that is really an exhausted quota (`insufficient_quota`) is a permission problem:
//! waiting does not lift it, so it is not retried.

use std::time::Duration;

use serde_json::Value;

use crate::harness::provider::{ErrorKind, ProviderError};

const MAX_MESSAGE: usize = 2000;
const MAX_PLAIN: usize = 500;

#[derive(Debug, Default, PartialEq)]
struct Parts {
    message: Option<String>,
    kind: Option<String>,
    code: Option<String>,
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn parts(body: &str) -> Parts {
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        let plain = body.trim();
        let readable = !plain.is_empty() && plain.len() <= MAX_PLAIN && !plain.starts_with('<');
        return Parts {
            message: readable.then(|| plain.to_string()),
            ..Parts::default()
        };
    };
    let error = root.get("error");
    // `{"error": "text"}`, `{"error": {...}}`, or the fields at the top level.
    let object = match error {
        Some(e) if e.is_object() => e,
        _ => &root,
    };
    Parts {
        message: text(object.get("message"))
            .or_else(|| text(error.filter(|e| e.is_string())))
            .or_else(|| text(root.get("detail"))),
        kind: text(object.get("type")),
        code: text(object.get("code")),
    }
}

/// The kind for what the server said, or else for the HTTP status.
fn kind(status: Option<u16>, parts: &Parts) -> ErrorKind {
    let code = parts.code.as_deref().unwrap_or_default();
    let etype = parts.kind.as_deref().unwrap_or_default();
    let message = parts.message.as_deref().unwrap_or_default().to_lowercase();
    if code == "insufficient_quota"
        || etype == "insufficient_quota"
        || code == "billing_hard_limit_reached"
        || message.contains("exceeded your current quota")
    {
        return ErrorKind::Permission;
    }
    match code {
        "invalid_api_key" | "invalid_authentication" | "incorrect_api_key" => {
            return ErrorKind::Auth;
        }
        "context_length_exceeded"
        | "model_not_found"
        | "invalid_prompt"
        | "data_residency_mismatch"
        | "bio_policy"
        | "misalignment_policy_violation" => return ErrorKind::InvalidRequest,
        // The Responses API's image codes (`invalid_image`, `image_too_large`, ...).
        code if code.contains("image") => return ErrorKind::InvalidRequest,
        "rate_limit_exceeded" => return ErrorKind::RateLimited,
        _ => {}
    }
    match status {
        Some(401) => ErrorKind::Auth,
        Some(402 | 403) => ErrorKind::Permission,
        Some(400 | 404 | 413 | 422) => ErrorKind::InvalidRequest,
        Some(408) => ErrorKind::Stalled,
        Some(409) => ErrorKind::Server,
        Some(429) => ErrorKind::RateLimited,
        Some(529) => ErrorKind::Overloaded,
        Some(s) if s >= 500 => ErrorKind::Server,
        Some(_) => ErrorKind::Protocol,
        // An error inside an already started stream: a failure of the server's, unless it says
        // otherwise.
        None => match etype {
            "invalid_request_error" => ErrorKind::InvalidRequest,
            "authentication_error" => ErrorKind::Auth,
            "rate_limit_error" | "tokens" | "requests" => ErrorKind::RateLimited,
            _ => ErrorKind::Server,
        },
    }
}

/// An error from a response body (`status` known) or an error event of the stream (`None`).
pub fn from_body(status: Option<u16>, body: &str, secret: Option<&str>) -> ProviderError {
    let parts = parts(body);
    let message = parts.message.clone().unwrap_or_else(|| match status {
        Some(s) => format!("The provider answered with HTTP {s}."),
        None => "The provider reported an error.".into(),
    });
    ProviderError {
        kind: kind(status, &parts),
        status,
        message: bounded(&scrub(&message, secret)),
        partial: false,
        retry_after: None,
    }
}

pub fn with_retry_after(mut error: ProviderError, seconds: Option<f64>) -> ProviderError {
    error.retry_after = seconds
        .filter(|s| s.is_finite() && *s > 0.0)
        .map(|s| Duration::from_secs_f64(s.min(3600.0)));
    error
}

/// Removes the credential from a message.
pub fn scrub(message: &str, secret: Option<&str>) -> String {
    match secret {
        Some(secret) if secret.len() >= 8 => message.replace(secret, "<redacted>"),
        _ => message.to_string(),
    }
}

fn bounded(message: &str) -> String {
    if message.len() <= MAX_MESSAGE {
        return message.to_string();
    }
    let mut end = MAX_MESSAGE;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &message[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(status: Option<u16>, body: &str) -> (ErrorKind, String) {
        let e = from_body(status, body, None);
        (e.kind, e.message)
    }

    #[test]
    fn the_openai_envelope_maps_to_kinds() {
        let wrong = r#"{"error":{"message":"Incorrect API key provided.","type":"invalid_request_error","param":null,"code":"invalid_api_key"}}"#;
        assert_eq!(
            read(Some(401), wrong),
            (ErrorKind::Auth, "Incorrect API key provided.".into())
        );
        let long = r#"{"error":{"message":"too long","type":"invalid_request_error","code":"context_length_exceeded"}}"#;
        assert_eq!(read(Some(400), long).0, ErrorKind::InvalidRequest);
        let rate = r#"{"error":{"message":"Rate limit reached","type":"requests","code":"rate_limit_exceeded"}}"#;
        assert_eq!(read(Some(429), rate).0, ErrorKind::RateLimited);
        assert!(ErrorKind::RateLimited.transient());
        let quota = r#"{"error":{"message":"You exceeded your current quota","type":"insufficient_quota","code":"insufficient_quota"}}"#;
        assert_eq!(read(Some(429), quota).0, ErrorKind::Permission);
        assert!(!ErrorKind::Permission.transient());
    }

    #[test]
    fn statuses_without_a_body_follow_the_sdk_classes() {
        for (status, want) in [
            (400, ErrorKind::InvalidRequest),
            (401, ErrorKind::Auth),
            (403, ErrorKind::Permission),
            (404, ErrorKind::InvalidRequest),
            (408, ErrorKind::Stalled),
            (409, ErrorKind::Server),
            (422, ErrorKind::InvalidRequest),
            (429, ErrorKind::RateLimited),
            (500, ErrorKind::Server),
            (502, ErrorKind::Server),
            (503, ErrorKind::Server),
            (529, ErrorKind::Overloaded),
        ] {
            let (kind, message) = read(Some(status), "");
            assert_eq!(kind, want, "{status}");
            assert_eq!(
                message,
                format!("The provider answered with HTTP {status}.")
            );
        }
        assert_eq!(read(Some(302), "").0, ErrorKind::Protocol);
    }

    #[test]
    fn compatible_servers_shapes_are_read() {
        // vLLM
        let vllm = r#"{"object":"error","message":"model does not exist","type":"NotFoundError","param":null,"code":404}"#;
        assert_eq!(
            read(Some(404), vllm),
            (ErrorKind::InvalidRequest, "model does not exist".into())
        );
        // A bare string and FastAPI's detail.
        assert_eq!(read(Some(400), r#"{"error":"bad model"}"#).1, "bad model");
        assert_eq!(
            read(Some(422), r#"{"detail":"field required"}"#).1,
            "field required"
        );
        // Plain text, but never an HTML page from a proxy.
        assert_eq!(read(Some(500), "upstream died\n").1, "upstream died");
        assert_eq!(
            read(Some(502), "<html>bad gateway</html>").1,
            "The provider answered with HTTP 502."
        );
    }

    #[test]
    fn an_error_inside_the_stream_has_no_status() {
        let e = from_body(
            None,
            r#"{"error":{"message":"The server had an error","type":"server_error"}}"#,
            None,
        );
        assert_eq!((e.kind, e.status), (ErrorKind::Server, None));
        let limited = from_body(
            None,
            r#"{"error":{"message":"slow down","type":"requests"}}"#,
            None,
        );
        assert_eq!(limited.kind, ErrorKind::RateLimited);
        assert_eq!(
            from_body(None, "", None).message,
            "The provider reported an error."
        );
    }

    #[test]
    fn a_credential_a_server_echoes_is_removed() {
        let body = r#"{"error":{"message":"Bad key sk-live-1234567890 for you"}}"#;
        let e = from_body(Some(401), body, Some("sk-live-1234567890"));
        assert_eq!(e.message, "Bad key <redacted> for you");
        assert_eq!(
            scrub("short", Some("abc")),
            "short",
            "a tiny secret would mangle text"
        );
    }

    #[test]
    fn messages_are_bounded_on_a_character_boundary() {
        let body = format!(r#"{{"error":{{"message":"{}"}}}}"#, "é".repeat(3000));
        let e = from_body(Some(400), &body, None);
        assert!(e.message.len() <= MAX_MESSAGE + 3);
        assert!(e.message.ends_with('…'));
    }

    #[test]
    fn retry_after_is_kept_for_display_only_when_usable() {
        let e = from_body(Some(429), "", None);
        assert_eq!(
            with_retry_after(e.clone(), Some(7.0)).retry_after,
            Some(Duration::from_secs(7))
        );
        assert_eq!(with_retry_after(e.clone(), Some(-1.0)).retry_after, None);
        assert_eq!(with_retry_after(e, Some(f64::INFINITY)).retry_after, None);
    }
}
