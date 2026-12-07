//! The update flow without UI: check the manifest, download and verify the archive, apply it.
//! Blocking; callers run it on a background thread and pass a cancel flag and progress callback.

use super::apply::{self, Plan};
use super::install::Install;
use super::fetch::{Fetcher, MAX_ARCHIVE_BYTES};
use super::manifest::{self, MAX_MANIFEST_BYTES, Release};
use super::verify::Verifier;
use super::version::{Outcome, Version, evaluate};
use super::{Error, PUBLIC_KEY};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// What the manifest says relative to the running version.
#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    UpToDate,
    /// A newer release candidate exists but release candidates are not enabled.
    PrereleaseSkipped(Version),
    Available(Release),
}

/// The verifier for the pinned key, or [`Error::NoKey`] while none is pinned.
pub fn verifier() -> Result<Verifier, Error> {
    if PUBLIC_KEY.is_empty() {
        return Err(Error::NoKey);
    }
    Ok(Verifier::new(PUBLIC_KEY)?)
}

/// Folders under the app's data directory: `download` (partial and verified archives) and
/// `retained` (the previous bundle).
pub fn download_dir(data: &Path) -> PathBuf {
    data.join("update").join("download")
}

pub fn retain_dir(data: &Path) -> PathBuf {
    data.join("update").join("retained")
}

pub fn check(fetcher: &Fetcher, endpoint: &str, current: &Version, allow_rc: bool) -> Result<Check, Error> {
    let text = fetcher.text(endpoint, MAX_MANIFEST_BYTES)?;
    let release = manifest::parse(&text, &manifest::platform_keys())?;
    let release = if allow_rc && endpoint == super::ENDPOINT {
        super::preview::newer_release(fetcher, release.version.max(*current)).unwrap_or(release)
    } else {
        release
    };
    Ok(match evaluate(current, &release.version, allow_rc) {
        Outcome::Available => Check::Available(release),
        Outcome::UpToDate => Check::UpToDate,
        Outcome::PrereleaseSkipped => Check::PrereleaseSkipped(release.version),
    })
}

/// Downloads the release archive into `dir` and returns its path only after the signature over
/// the exact bytes verifies. An archive that fails is deleted.
pub fn download(
    fetcher: &Fetcher,
    verifier: &Verifier,
    release: &Release,
    dir: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<PathBuf, Error> {
    std::fs::create_dir_all(dir).map_err(|e| super::fetch::FetchError::Io(e.to_string()))?;
    let path = dir.join(archive_name(release));
    fetcher.file(&release.url, &path, MAX_ARCHIVE_BYTES, cancel, progress)?;
    if let Err(e) = verifier.verify_file(&path, &release.signature) {
        let _ = std::fs::remove_file(&path);
        return Err(e.into());
    }
    Ok(path)
}

/// The file name a release archive is stored under: the format follows the published URL (`.zip`
/// for Windows, `.tar.gz` for the macOS bundle).
pub fn archive_name(release: &Release) -> String {
    let zip = release.url.split(['?', '#']).next().is_some_and(|u| u.to_ascii_lowercase().ends_with(".zip"));
    format!("foyer-{}.{}", release.version, if zip { "zip" } else { "tar.gz" })
}

/// Switches the running install to the verified archive, then deletes the archive.
pub fn install(archive: &Path, release: &Release, current: &Version, install: &Install, retain: &Path) -> Result<(), Error> {
    let plan = Plan { archive, version: &release.version, current, install, retain, check_signature: true };
    let result = apply::apply(&plan);
    let _ = std::fs::remove_file(archive);
    Ok(result?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::extract::tests::temp;
    use super::super::fetch::tests::{ok, serve};
    use super::super::verify::tests::{pinned_key, signature};
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn manifest_json(version: &str) -> Vec<u8> {
        let keys = manifest::platform_keys();
        let platforms: String = keys
            .iter()
            .map(|k| format!(r#""{k}": {{"signature": "S", "url": "https://example.com/a.tar.gz"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        ok(format!(r#"{{"version":"{version}","platforms":{{{platforms}}}}}"#).as_bytes(), true)
    }

    #[test]
    fn check_reports_available_current_and_skipped_prereleases() {
        let fetcher = Fetcher::with(false);
        let current = v("0.0.2");
        assert!(matches!(check(&fetcher, &serve(manifest_json("0.0.3")), &current, false), Ok(Check::Available(r)) if r.version == v("0.0.3")));
        assert_eq!(check(&fetcher, &serve(manifest_json("0.0.2")), &current, false), Ok(Check::UpToDate));
        assert_eq!(check(&fetcher, &serve(manifest_json("0.0.1")), &current, false), Ok(Check::UpToDate));
        assert_eq!(check(&fetcher, &serve(manifest_json("0.0.3-rc.1")), &current, false), Ok(Check::PrereleaseSkipped(v("0.0.3-rc.1"))));
        assert!(matches!(check(&fetcher, &serve(manifest_json("0.0.3-rc.1")), &current, true), Ok(Check::Available(_))));
    }

    #[test]
    fn check_reports_server_and_manifest_errors() {
        let fetcher = Fetcher::with(false);
        let missing = serve(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec());
        assert!(matches!(check(&fetcher, &missing, &v("0.0.2"), false), Err(Error::Fetch(_))));
        let junk = serve(ok(b"not json", true));
        assert!(matches!(check(&fetcher, &junk, &v("0.0.2"), false), Err(Error::Manifest(_))));
    }

    fn release_for(url: String) -> Release {
        Release { version: v("0.0.3"), notes: String::new(), pub_date: None, url, signature: signature() }
    }

    #[test]
    fn download_keeps_only_a_verified_archive() {
        let dir = temp("run-download");
        let verifier = Verifier::new(&pinned_key()).unwrap();
        let fetcher = Fetcher::with(false);
        let idle = AtomicBool::new(false);
        // The test vector signs the bytes `test`.
        let release = release_for(serve(ok(b"test", true)));
        let path = download(&fetcher, &verifier, &release, &dir, &idle, &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"test");
        let tampered = release_for(serve(ok(b"Test", true)));
        let result = download(&fetcher, &verifier, &tampered, &dir, &idle, &mut |_, _| {});
        assert!(matches!(result, Err(Error::Verify(_))));
        assert!(!path.exists(), "a failed verification must leave no archive");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn no_key_pinned_means_no_updates() {
        if PUBLIC_KEY.is_empty() {
            assert!(matches!(verifier(), Err(Error::NoKey)));
        } else {
            assert!(verifier().is_ok());
        }
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    fn release(url: &str) -> Release {
        Release { version: Version::parse("0.0.3").unwrap(), notes: String::new(), pub_date: None, url: url.into(), signature: String::new() }
    }

    #[test]
    fn the_archive_format_follows_the_published_url() {
        assert_eq!(archive_name(&release("https://example.com/foyer-v0.0.3-windows-x86_64.zip")), "foyer-0.0.3.zip");
        assert_eq!(archive_name(&release("https://example.com/a.ZIP?download=1")), "foyer-0.0.3.zip");
        assert_eq!(archive_name(&release("https://example.com/foyer-v0.0.3-macos-universal.tar.gz")), "foyer-0.0.3.tar.gz");
    }
}
