//! Masks secrets in text before it is written to the saved history.
//!
//! Free of crate imports. Heuristic by design: it removes well-known token shapes, private
//! key blocks, credentials inside URLs, `Authorization` values and the values of
//! assignments or flags whose name says they are secret (`API_KEY=…`, `"password": "…"`,
//! `--token …`). It cannot see a secret with no telltale name or shape; `KNOWN_ISSUES.md`
//! says so. A secret split across output chunks is handled by [`Carry`]. Values that only
//! reference another variable (`$TOKEN`) are kept.

use std::borrow::Cow;

mod carry;
pub use carry::Carry;

pub const MASK: &str = "[redacted]";
const KEY_BLOCK: &str = "[redacted private key]";
const PREFIXES: [&str; 12] = [
    "sk-", "ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "npm_",
    "AIza", "AKIA",
];
const NAMES: [&str; 7] = [
    "secret",
    "token",
    "passw",
    "credential",
    "authorization",
    "cookie",
    "apikey",
];

/// `text` with secrets masked; borrowed when there was nothing to mask.
pub fn text(text: &str) -> Cow<'_, str> {
    let blocks = private_keys(text);
    let mut changed = matches!(blocks, Cow::Owned(_));
    let mut out = String::with_capacity(blocks.len());
    for (n, line) in blocks.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let masked = line_text(line);
        changed |= matches!(masked, Cow::Owned(_));
        out.push_str(&masked);
    }
    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(text)
    }
}

/// Masks every string of a JSON value except the structural keys the codec owns.
pub fn value(value: &mut serde_json::Value) {
    use serde_json::Value;
    match value {
        Value::String(s) => {
            if let Cow::Owned(masked) = text(s) {
                *s = masked;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(self::value),
        Value::Object(map) => {
            for (key, v) in map.iter_mut() {
                if !matches!(key.as_str(), "type" | "stream" | "reason" | "environment") {
                    self::value(v);
                }
            }
        }
        _ => {}
    }
}

/// Whether [`value`] would change anything: true for a record saved before masking existed.
pub fn changes(value: &serde_json::Value) -> bool {
    use serde_json::Value;
    match value {
        Value::String(s) => matches!(text(s), Cow::Owned(_)),
        Value::Array(items) => items.iter().any(changes),
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| !matches!(k.as_str(), "type" | "stream" | "reason" | "environment") && changes(v)),
        _ => false,
    }
}

fn private_keys(text: &str) -> Cow<'_, str> {
    const BEGIN: &str = "-----BEGIN ";
    let mut out = String::new();
    let mut remaining = text;
    let mut scan = 0;
    while let Some(offset) = remaining[scan..].find(BEGIN) {
        let start = scan + offset;
        scan = start + BEGIN.len();
        let header = &remaining[scan..];
        let Some((label, _)) = header.split_once("-----") else { continue };
        if label.contains(['\n', '\r']) || !label.ends_with("PRIVATE KEY") {
            continue;
        }
        out.push_str(&remaining[..start]);
        out.push_str(KEY_BLOCK);
        let end = format!("-----END {label}-----");
        remaining = remaining[scan..].split_once(&end).map_or("", |(_, tail)| tail);
        scan = 0;
    }
    if out.is_empty() {
        Cow::Borrowed(text)
    } else {
        out.push_str(remaining);
        Cow::Owned(out)
    }
}

fn line_text(line: &str) -> Cow<'_, str> {
    let mut s = Cow::Borrowed(line);
    for pass in [prefixed, url_users, assignments, flags] {
        if let Some(next) = pass(&s) {
            s = Cow::Owned(next);
        }
    }
    s
}

fn is_token(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Well-known token shapes: a known prefix, then at least 16 token characters in total.
fn prefixed(line: &str) -> Option<String> {
    let mut out = String::new();
    let (mut last, mut i, mut hit) = (0, 0, false);
    while i < line.len() {
        let before_ok = line[..i].chars().next_back().is_none_or(|c| !is_token(c));
        let rest = &line[i..];
        if before_ok && let Some(p) = PREFIXES.iter().find(|p| rest.starts_with(**p)) {
            let run = rest.find(|c: char| !is_token(c)).unwrap_or(rest.len());
            if run >= 16 && run > p.len() {
                out.push_str(&line[last..i]);
                out.push_str(MASK);
                (last, i, hit) = (i + run, i + run, true);
                continue;
            }
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    out.push_str(&line[last..]);
    hit.then_some(out)
}

/// `scheme://user:password@host` keeps the user and drops the password.
fn url_users(line: &str) -> Option<String> {
    let at = line.find("://")? + 3;
    let rest = &line[at..];
    let end = rest.find(|c: char| c == '/' || c.is_whitespace()).unwrap_or(rest.len());
    let auth = &rest[..end];
    let (info, _) = auth.rsplit_once('@')?;
    let (_, pass) = info.split_once(':')?;
    if pass.is_empty() || pass == MASK {
        return None;
    }
    let from = at + info.len() - pass.len();
    let tail = url_users(&line[at + info.len()..]).unwrap_or_else(|| line[at + info.len()..].into());
    Some(format!("{}{MASK}{tail}", &line[..from]))
}

fn sensitive(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with("key") || NAMES.iter().any(|w| n.contains(w))
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')
}

/// `NAME=value`, `NAME: value`, `"NAME": "value"` with a secret-looking NAME.
fn assignments(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    let mut out = String::new();
    let (mut last, mut i, mut hit) = (0, 0, false);
    while i < bytes.len() {
        if !is_name(bytes[i] as char) || (i > 0 && is_name(bytes[i - 1] as char)) {
            i += 1;
            continue;
        }
        let name_end = line[i..].find(|c: char| !is_name(c)).map_or(line.len(), |n| i + n);
        let mut j = name_end;
        while line[j..].starts_with(['"', '\'']) {
            j += 1;
        }
        let spaces = line[j..].len() - line[j..].trim_start_matches(' ').len();
        let after = j + spaces;
        if sensitive(&line[i..name_end]) && line[after..].starts_with(['=', ':']) {
            let mut v = after + 1;
            v += line[v..].len() - line[v..].trim_start_matches(' ').len();
            let quote = bytes.get(v).copied().filter(|b| matches!(b, b'"' | b'\''));
            let mut end = if let Some(quote) = quote {
                v += 1;
                let mut escaped = false;
                bytes[v..].iter().position(|&b| {
                    let closing = !escaped && b == quote;
                    escaped = !escaped && b == b'\\';
                    closing
                }).map_or(line.len(), |n| v + n)
            } else {
                line[v..]
                    .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '&' | '}'))
                    .map_or(line.len(), |n| v + n)
            };
            // `Authorization: Bearer <token>`: the secret is the word after the scheme.
            let scheme = &line[v..end];
            if quote.is_none() && matches!(scheme.to_ascii_lowercase().as_str(), "bearer" | "basic" | "token") {
                let w = line.len() - line[end..].trim_start().len();
                if w > end && w < line.len() {
                    v = w;
                    end = line[v..]
                        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\''))
                        .map_or(line.len(), |n| v + n);
                }
            }
            let value = &line[v..end];
            if !value.is_empty() && !value.starts_with('$') && value != MASK {
                out.push_str(&line[last..v]);
                out.push_str(MASK);
                (last, hit) = (end, true);
            }
            i = end.max(i + 1);
            continue;
        }
        i = name_end;
    }
    out.push_str(&line[last..]);
    hit.then_some(out)
}

/// `--password value`, `--api-key value` (the `=` form is an assignment).
fn flags(line: &str) -> Option<String> {
    let words: Vec<&str> = line.split(' ').collect();
    let mut hit = false;
    let mut masked: Vec<&str> = Vec::with_capacity(words.len());
    let mut hide = false;
    for w in words {
        if hide && !w.is_empty() {
            hide = false;
            if !w.starts_with(['-', '$']) && w != MASK {
                masked.push(MASK);
                hit = true;
                continue;
            }
        }
        hide = w.starts_with("--") && !w.contains('=') && sensitive(w.trim_start_matches('-'));
        masked.push(w);
    }
    hit.then(|| masked.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> String {
        text(s).into_owned()
    }

    #[test]
    fn token_shapes_are_masked() {
        assert_eq!(r("key sk-ant-api03-abcdefghijklmnop1234 ok"), "key [redacted] ok");
        assert_eq!(r("ghp_0123456789abcdefABCDEF"), MASK);
        assert_eq!(r("id AKIAIOSFODNN7EXAMPLE end"), "id [redacted] end");
        assert_eq!(r("task-list sk-short"), "task-list sk-short");
    }

    #[test]
    fn named_assignments_are_masked() {
        assert_eq!(r("PASSWORD='two words, more'"), "PASSWORD='[redacted]'");
        assert_eq!(r("Authorization: Bearer   abc"), "Authorization: Bearer   [redacted]");
        assert_eq!(r("API_KEY=abc123 cargo build"), "API_KEY=[redacted] cargo build");
        assert_eq!(r("export DB_PASSWORD='hunter2'"), "export DB_PASSWORD='[redacted]'");
        assert_eq!(r(r#"{"token": "abc", "n": 1}"#), r#"{"token": "[redacted]", "n": 1}"#);
        assert_eq!(r("curl -H 'Authorization: Bearer abcdef123456' x"), "curl -H 'Authorization: Bearer [redacted]' x");
        assert_eq!(r("curl 'u?a=1&token=zzz'"), "curl 'u?a=1&token=[redacted]'");
    }

    #[test]
    fn references_and_plain_text_are_kept() {
        let kept = "TOKEN=$TOKEN npm test; echo hello world";
        assert_eq!(r(kept), kept);
        assert!(matches!(text("nothing here"), Cow::Borrowed(_)));
        assert_eq!(r("monkey=banana"), "monkey=[redacted]");
        assert_eq!(r("name=ana"), "name=ana");
    }

    #[test]
    fn flags_and_urls_are_masked() {
        assert_eq!(r("tool --password hunter2 --verbose"), "tool --password [redacted] --verbose");
        assert_eq!(r("git clone https://bob:s3cr3t@host/x.git"), "git clone https://bob:[redacted]@host/x.git");
        assert_eq!(r("https://host/x"), "https://host/x");
    }

    #[test]
    fn private_key_blocks_are_removed_across_lines() {
        let bundle = "-----BEGIN CERTIFICATE-----\npublic\n-----END CERTIFICATE-----\n";
        let key = "-----BEGIN PRIVATE KEY-----\nsecret\n-----END PRIVATE KEY-----";
        assert_eq!(r(&format!("{bundle}{key}{key}")), format!("{bundle}{KEY_BLOCK}{KEY_BLOCK}"));
        let pem = "a\n-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\nBBBB\n-----END OPENSSH PRIVATE KEY-----\nb";
        assert_eq!(r(pem), "a\n[redacted private key]\nb");
        assert_eq!(r("-----BEGIN CERTIFICATE-----\nx"), "-----BEGIN CERTIFICATE-----\nx");
    }

    #[test]
    fn changes_finds_unmasked_records_only() {
        let old = serde_json::json!({"type": "output", "text": "API_KEY=abc"});
        assert!(changes(&old));
        let mut fresh = old.clone();
        value(&mut fresh);
        assert!(!changes(&fresh));
        assert!(!changes(&serde_json::json!({"type": "usage", "tokens": 12})));
    }

    #[test]
    fn json_values_keep_structure() {
        let mut v = serde_json::json!({"type": "output", "text": "TOKEN=abc", "n": 3});
        value(&mut v);
        assert_eq!(v["text"], "TOKEN=[redacted]");
        assert_eq!(v["type"], "output");
    }
}
