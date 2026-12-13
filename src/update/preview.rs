//! Discover opt-in release candidates without changing the stable update endpoint.

use super::fetch::Fetcher;
use super::manifest::{self, MAX_MANIFEST_BYTES, Release};
use super::version::Version;
use serde_json::Value;

const RELEASES: &str = "https://api.github.com/repos/ferxalb/aether-foyer/releases?per_page=10";
const DOWNLOADS: &str = "https://github.com/ferxalb/aether-foyer/releases/download";
const MAX_LIST_BYTES: usize = 2 * 1024 * 1024;

/// GitHub's unauthenticated API can be unavailable or rate-limited. The caller
/// keeps the stable manifest result if we cannot obtain a usable preview.
pub(super) fn newer_release(fetcher: &Fetcher, newer_than: Version) -> Option<Release> {
    let listing = fetcher.text(RELEASES, MAX_LIST_BYTES).ok()?;
    let (version, tag) = latest_candidate(&listing, newer_than)?;
    let text = fetcher
        .text(
            &format!("{DOWNLOADS}/{tag}/latest.json"),
            MAX_MANIFEST_BYTES,
        )
        .ok()?;
    let release = manifest::parse(&text, &manifest::platform_keys()).ok()?;
    (release.version == version).then_some(release)
}

fn latest_candidate(listing: &str, newer_than: Version) -> Option<(Version, String)> {
    serde_json::from_str::<Vec<Value>>(listing)
        .ok()?
        .into_iter()
        .filter_map(|entry| {
            if entry["draft"].as_bool() != Some(false)
                || entry["prerelease"].as_bool() != Some(true)
            {
                return None;
            }
            let tag = entry["tag_name"].as_str()?;
            let version = Version::parse(tag.strip_prefix('v')?)?;
            let has_manifest = entry["assets"]
                .as_array()?
                .iter()
                .any(|asset| asset["name"] == "latest.json");
            (!version.is_stable() && version > newer_than && has_manifest)
                .then(|| (version, tag.to_owned()))
        })
        .max_by_key(|(version, _)| *version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_the_highest_published_candidate_with_update_metadata() {
        let listing = r#"[
            {"tag_name":"v0.0.4-rc.1","draft":false,"prerelease":true,"assets":[]},
            {"tag_name":"v0.0.4-rc.2","draft":true,"prerelease":true,"assets":[{"name":"latest.json"}]},
            {"tag_name":"v0.0.3-rc.2","draft":false,"prerelease":true,"assets":[{"name":"latest.json"}]},
            {"tag_name":"v0.0.3-rc.10","draft":false,"prerelease":true,"assets":[{"name":"latest.json"}]}
        ]"#;
        let stable = Version::parse("0.0.2").unwrap();
        let (version, tag) = latest_candidate(listing, stable).unwrap();
        assert_eq!(tag, "v0.0.3-rc.10");
        assert_eq!(version, Version::parse("0.0.3-rc.10").unwrap());
        assert_eq!(
            latest_candidate(listing, Version::parse("0.0.3").unwrap()),
            None
        );
    }
}
