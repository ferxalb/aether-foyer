//! The `latest.json` update manifest (Tauri's static-endpoint format) and platform selection.
//!
//! ```json
//! { "version": "0.0.2", "notes": "...", "pub_date": "2026-12-04T10:00:00Z",
//!   "platforms": { "darwin-aarch64": { "signature": "<base64 .sig>", "url": "https://..." } } }
//! ```
//!
//! The manifest itself is not signed: each platform entry carries the signature of its archive,
//! checked against the pinned key before the archive is used. A forged manifest can at worst
//! point at bytes that then fail verification.

use super::version::Version;
use serde_json::Value;

/// Manifests larger than this are refused before parsing.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
const MAX_NOTES_CHARS: usize = 4096;
const MAX_URL_BYTES: usize = 2048;

/// One downloadable update for this platform.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub notes: String,
    pub pub_date: Option<String>,
    pub url: String,
    /// Base64 of the minisign `.sig` file, exactly as `tauri signer sign` writes it.
    pub signature: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestError {
    TooLarge,
    NotJson,
    Missing(&'static str),
    BadVersion(String),
    NoPlatform,
    BadUrl,
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestError::TooLarge => f.write_str("update manifest is too large"),
            ManifestError::NotJson => f.write_str("update manifest is not valid JSON"),
            ManifestError::Missing(what) => write!(f, "update manifest has no {what}"),
            ManifestError::BadVersion(v) => write!(f, "update manifest has an invalid version {v:?}"),
            ManifestError::NoPlatform => f.write_str("no update is published for this platform"),
            ManifestError::BadUrl => f.write_str("update manifest has an unusable download URL"),
        }
    }
}

impl std::error::Error for ManifestError {}

/// Manifest keys for this machine, most specific first (`darwin-aarch64`, then `darwin-universal`).
pub fn platform_keys() -> Vec<String> {
    keys_for(std::env::consts::OS, std::env::consts::ARCH)
}

pub(crate) fn keys_for(os: &str, arch: &str) -> Vec<String> {
    let os = if os == "macos" { "darwin" } else { os };
    let mut keys = vec![format!("{os}-{arch}")];
    if os == "darwin" {
        keys.push("darwin-universal".to_string());
    }
    keys
}

/// Parses a manifest and selects the entry for the first of `keys` that it contains.
pub fn parse(text: &str, keys: &[String]) -> Result<Release, ManifestError> {
    if text.len() > MAX_MANIFEST_BYTES {
        return Err(ManifestError::TooLarge);
    }
    let root: Value = serde_json::from_str(text).map_err(|_| ManifestError::NotJson)?;
    let raw = root.get("version").and_then(Value::as_str).ok_or(ManifestError::Missing("version"))?;
    let version = Version::parse(raw).ok_or_else(|| ManifestError::BadVersion(raw.chars().take(32).collect()))?;
    let platforms = root.get("platforms").and_then(Value::as_object).ok_or(ManifestError::Missing("platforms"))?;
    let entry = keys.iter().find_map(|key| platforms.get(key)).ok_or(ManifestError::NoPlatform)?;
    let url = entry.get("url").and_then(Value::as_str).ok_or(ManifestError::Missing("url"))?;
    let signature = entry.get("signature").and_then(Value::as_str).ok_or(ManifestError::Missing("signature"))?;
    if signature.trim().is_empty() {
        return Err(ManifestError::Missing("signature"));
    }
    if !usable_url(url) {
        return Err(ManifestError::BadUrl);
    }
    Ok(Release {
        version,
        notes: root.get("notes").and_then(Value::as_str).unwrap_or("").chars().take(MAX_NOTES_CHARS).collect(),
        pub_date: root.get("pub_date").and_then(Value::as_str).map(|d| d.chars().take(40).collect()),
        url: url.to_string(),
        signature: signature.trim().to_string(),
    })
}

/// HTTPS only, with a host and no whitespace, control characters or credentials.
fn usable_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= MAX_URL_BYTES
        && !host.is_empty()
        && !host.contains('@')
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{
        "version": "0.0.2", "notes": "Fixes", "pub_date": "2026-12-04T10:00:00Z",
        "platforms": {
            "darwin-universal": { "signature": "UNIVERSAL", "url": "https://example.com/u.tar.gz" },
            "darwin-aarch64": { "signature": "ARM", "url": "https://example.com/a.tar.gz" }
        }
    }"#;

    fn keys(list: &[&str]) -> Vec<String> {
        list.iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn selects_the_most_specific_platform_first() {
        let r = parse(GOOD, &keys(&["darwin-aarch64", "darwin-universal"])).unwrap();
        assert_eq!((r.signature.as_str(), r.url.as_str()), ("ARM", "https://example.com/a.tar.gz"));
        assert_eq!(r.version.to_string(), "0.0.2");
        assert_eq!(r.notes, "Fixes");
        let r = parse(GOOD, &keys(&["darwin-x86_64", "darwin-universal"])).unwrap();
        assert_eq!(r.signature, "UNIVERSAL");
    }

    #[test]
    fn platform_keys_name_macos_as_darwin_with_a_universal_fallback() {
        assert_eq!(keys_for("macos", "aarch64"), keys(&["darwin-aarch64", "darwin-universal"]));
        assert_eq!(keys_for("linux", "x86_64"), keys(&["linux-x86_64"]));
    }

    #[test]
    fn reports_a_missing_platform() {
        assert_eq!(parse(GOOD, &keys(&["windows-x86_64"])), Err(ManifestError::NoPlatform));
    }

    #[test]
    fn rejects_malformed_manifests() {
        let k = keys(&["darwin-aarch64"]);
        assert_eq!(parse("nope", &k), Err(ManifestError::NotJson));
        assert_eq!(parse("{}", &k), Err(ManifestError::Missing("version")));
        assert!(matches!(parse(r#"{"version":"x","platforms":{}}"#, &k), Err(ManifestError::BadVersion(_))));
        assert_eq!(parse(r#"{"version":"0.0.2"}"#, &k), Err(ManifestError::Missing("platforms")));
        let no_sig = r#"{"version":"0.0.2","platforms":{"darwin-aarch64":{"url":"https://e.com/a"}}}"#;
        assert_eq!(parse(no_sig, &k), Err(ManifestError::Missing("signature")));
        let blank = r#"{"version":"0.0.2","platforms":{"darwin-aarch64":{"url":"https://e.com/a","signature":" "}}}"#;
        assert_eq!(parse(blank, &k), Err(ManifestError::Missing("signature")));
    }

    #[test]
    fn rejects_unsafe_urls() {
        let k = keys(&["darwin-aarch64"]);
        for url in [
            "http://example.com/a.tar.gz", "file:///etc/passwd", "https://", "https:///a",
            "https://user@example.com/a", "https://example.com/a b", "https://example.com/a\nb",
        ] {
            let text = format!(
                r#"{{"version":"0.0.2","platforms":{{"darwin-aarch64":{{"url":{},"signature":"S"}}}}}}"#,
                serde_json::to_string(url).unwrap()
            );
            assert_eq!(parse(&text, &k), Err(ManifestError::BadUrl), "{url:?}");
        }
    }

    #[test]
    fn refuses_oversized_manifests_and_bounds_notes() {
        let k = keys(&["darwin-aarch64"]);
        assert_eq!(parse(&" ".repeat(MAX_MANIFEST_BYTES + 1), &k), Err(ManifestError::TooLarge));
        let notes = "n".repeat(MAX_NOTES_CHARS * 2);
        let text = format!(
            r#"{{"version":"0.0.2","notes":"{notes}","platforms":{{"darwin-aarch64":{{"url":"https://e.com/a","signature":"S"}}}}}}"#
        );
        assert_eq!(parse(&text, &k).unwrap().notes.chars().count(), MAX_NOTES_CHARS);
    }
}
