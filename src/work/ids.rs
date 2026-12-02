//! Stable identifiers for work sessions and the projects they belong to.
//!
//! Both are random, so an id restored from disk cannot collide with one created later (unlike
//! a counter that restarts at 1), and neither is a pid, a PTY, a list position or a provider's
//! session id. [`SessionId`] is printed as 16 hex digits (its file name); [`ProjectUid`] as 32.

use std::hash::{BuildHasher as _, Hasher as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Foyer's own session id: never a PTY, a pid or a provider's session id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

impl SessionId {
    /// A fresh id not in `taken` (and never zero).
    pub fn fresh(mut taken: impl FnMut(SessionId) -> bool) -> Self {
        loop {
            let id = SessionId(random_u64());
            if id.0 != 0 && !taken(id) {
                return id;
            }
        }
    }

    pub fn hex(self) -> String {
        format!("{:016x}", self.0)
    }

    pub fn parse(text: &str) -> Option<Self> {
        (text.len() == 16)
            .then(|| u64::from_str_radix(text, 16).ok())
            .flatten()
            .filter(|v| *v != 0)
            .map(SessionId)
    }
}

/// A project's identity, kept in the configuration. Unlike a project's position, name or
/// folder it survives reordering, renaming and moving.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProjectUid(Arc<str>);

impl ProjectUid {
    pub fn fresh() -> Self {
        Self(format!("{:016x}{:016x}", random_u64(), random_u64()).into())
    }

    /// Accepts the stored form: 1 to 64 ASCII letters, digits, `-` or `_`.
    pub fn parse(text: &str) -> Option<Self> {
        let ok = (1..=64).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        ok.then(|| Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ProjectUid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// 64 unpredictable bits from the standard library's randomly keyed hasher (no dependency).
/// Identifiers only need to be unique, not secret.
fn random_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    hasher.write_u32(std::process::id());
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn fresh_ids_are_distinct_and_round_trip() {
        let ids: HashSet<_> = (0..10_000).map(|_| SessionId::fresh(|_| false)).collect();
        assert_eq!(ids.len(), 10_000);
        let id = *ids.iter().next().unwrap();
        assert_eq!(SessionId::parse(&id.hex()), Some(id));
        assert_eq!(SessionId::parse("0000000000000000"), None);
        assert_eq!(SessionId::parse("xyz"), None);
    }

    #[test]
    fn fresh_skips_taken_ids() {
        let first = SessionId::fresh(|_| false);
        let mut calls = 0;
        let next = SessionId::fresh(|id| {
            calls += 1;
            calls == 1 || id == first
        });
        assert_ne!(next, first);
        assert!(calls >= 2);
    }

    #[test]
    fn project_uids_are_validated() {
        let uid = ProjectUid::fresh();
        assert_eq!(uid.as_str().len(), 32);
        assert_eq!(ProjectUid::parse(uid.as_str()), Some(uid));
        assert!(ProjectUid::parse("").is_none());
        assert!(ProjectUid::parse("a b").is_none());
        assert!(ProjectUid::parse("../x").is_none());
    }
}
