//! Anthropic API errors, from an HTTP status or an `error` object, as [`ProviderError`]s.
//! The message shown to the user is the API's own (it never contains the credential).

use std::time::Duration;

use serde_json::Value;

use crate::harness::provider::{ErrorKind, ProviderError};

/// The kind for an error `type` (from a body or a mid-stream `error` event) or, without one,
/// for an HTTP status.
pub fn kind(error_type: Option<&str>, status: Option<u16>) -> ErrorKind {
    match error_type {
        Some("authentication_error") => ErrorKind::Auth,
        Some("permission_error" | "billing_error") => ErrorKind::Permission,
        Some("rate_limit_error") => ErrorKind::RateLimited,
        Some("overloaded_error") => ErrorKind::Overloaded,
        Some("invalid_request_error" | "request_too_large" | "not_found_error") => {
            ErrorKind::InvalidRequest
        }
        Some("api_error" | "timeout_error") => ErrorKind::Server,
        _ => match status {
            Some(401) => ErrorKind::Auth,
            Some(402 | 403) => ErrorKind::Permission,
            Some(429) => ErrorKind::RateLimited,
            Some(529) => ErrorKind::Overloaded,
            Some(400 | 404 | 413 | 422) => ErrorKind::InvalidRequest,
            Some(s) if s >= 500 => ErrorKind::Server,
            _ => ErrorKind::Protocol,
        },
    }
}

/// An error from an `error` object (`{"type": "error", "error": {"type", "message"}}`).
pub fn from_body(status: Option<u16>, body: &str, retry_after: Option<Duration>) -> ProviderError {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let error = parsed.as_ref().and_then(|v| v.get("error"));
    let error_type = error.and_then(|e| e.get("type")).and_then(Value::as_str);
    let message = error
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| match status {
            Some(s) => format!("The provider answered with HTTP {s}."),
            None => "The provider reported an error.".into(),
        });
    let mut kind = kind(error_type, status);
    // A spend or usage limit is not lifted by waiting a few seconds: do not retry it.
    if kind == ErrorKind::RateLimited && message.to_lowercase().contains("spend") {
        kind = ErrorKind::Permission;
    }
    ProviderError {
        kind,
        status,
        message: bounded(&message),
        partial: false,
        retry_after,
    }
}

/// `retry-after` in seconds (the HTTP-date form is not used by the API and is ignored).
pub fn retry_after(header: Option<&str>) -> Option<Duration> {
    let secs: f64 = header?.trim().parse().ok()?;
    (secs.is_finite() && secs >= 0.0).then(|| Duration::from_secs_f64(secs.min(3600.0)))
}

fn bounded(message: &str) -> String {
    const MAX: usize = 2000;
    if message.len() <= MAX {
        return message.to_string();
    }
    let mut end = MAX;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &message[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_map_to_kinds_and_spend_limits_are_not_retried() {
        let body = r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        let e = from_body(Some(529), body, None);
        assert_eq!(
            (e.kind, e.message.as_str()),
            (ErrorKind::Overloaded, "Overloaded")
        );
        assert_eq!(from_body(Some(401), "nope", None).kind, ErrorKind::Auth);
        assert_eq!(from_body(Some(503), "", None).kind, ErrorKind::Server);
        let spend =
            r#"{"error":{"type":"rate_limit_error","message":"Workspace spend limit reached"}}"#;
        assert_eq!(
            from_body(Some(429), spend, None).kind,
            ErrorKind::Permission
        );
        assert!(!ErrorKind::Permission.transient());
        assert_eq!(retry_after(Some(" 7 ")), Some(Duration::from_secs(7)));
        assert_eq!(retry_after(Some("Wed, 21 Oct")), None);
    }
}
