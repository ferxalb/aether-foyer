//! Finds saved sessions written before secrets were masked. Reading only: a session file is
//! never rewritten, so the user is told and can delete the history instead.

#[cfg(test)]
use serde_json::Value;

/// Whether any record of a session file holds text that masking would change.
#[cfg(test)]
pub fn holds_unmasked(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes)
        .split('\n')
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .any(|record| crate::work::redact::changes(&record))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unmasked_records_are_reported() {
        let old = b"{\"v\":1,\"type\":\"output\",\"text\":\"TOKEN=abc123\"}\n";
        let new = b"{\"v\":1,\"type\":\"output\",\"text\":\"TOKEN=[redacted]\"}\n";
        assert!(holds_unmasked(old));
        assert!(!holds_unmasked(new));
        assert!(!holds_unmasked(b"not json\n"));
    }
}
