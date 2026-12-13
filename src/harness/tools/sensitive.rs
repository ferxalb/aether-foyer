//! File tools and Git diffs share a conservative name filter. Shell commands have
//! separate permissions. Keep patterns to exact names or one leading/trailing '*'.
use std::ffi::OsStr;
use std::path::Path;

const PATTERNS: &[&str] = &[
    ".env",
    ".env.*",
    ".netrc",
    "_netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".ssh",
    ".aws",
    ".gnupg",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
];

pub(super) fn protected(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_lowercase();
    PATTERNS.iter().any(|pattern| {
        if let Some(suffix) = pattern.strip_prefix('*') {
            name.ends_with(suffix)
        } else if let Some(prefix) = pattern.strip_suffix('*') {
            name.starts_with(prefix)
        } else {
            name == *pattern
        }
    })
}

pub(super) fn check(relative: &Path) -> Result<(), String> {
    if relative.iter().any(protected) {
        Err("Protected credential path. Ask the user for a sanitized example.".into())
    } else {
        Ok(())
    }
}

pub(super) fn git_exclusions() -> impl Iterator<Item = String> {
    PATTERNS.iter().flat_map(|pattern| {
        [
            format!(":(top,exclude,icase,glob)**/{pattern}"),
            format!(":(top,exclude,icase,glob)**/{pattern}/**"),
        ]
    })
}
