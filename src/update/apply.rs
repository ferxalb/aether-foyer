//! Replacing the app bundle with a verified archive, keeping the previous one for rollback.
//!
//! The new bundle is unpacked and checked beside the old one (same volume), then two renames
//! switch them. If the second rename fails the first is undone, so the app path never stays
//! empty after an error. The running process keeps its already-open files; the new version
//! takes over at the next launch. Exactly one previous version is retained.

use super::bundle::{self, APP_NAME, BundleError};
use super::extract::{self, ExtractError};
use super::version::Version;
use std::path::{Path, PathBuf};

const PREVIOUS: &str = "previous";
const DISCARDED: &str = "discarded";
const VERSION_FILE: &str = "version";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyError {
    /// The folder holding the app is not writable by this user; nothing was changed.
    NotWritable(String),
    Extract(ExtractError),
    Bundle(BundleError),
    NoApp,
    NoPrevious,
    Io(String),
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyError::NotWritable(dir) => write!(f, "Foyer cannot write to {dir}; nothing was changed"),
            ApplyError::Extract(e) => e.fmt(f),
            ApplyError::Bundle(e) => e.fmt(f),
            ApplyError::NoApp => write!(f, "the update does not contain {APP_NAME}"),
            ApplyError::NoPrevious => f.write_str("there is no previous version to restore"),
            ApplyError::Io(e) => write!(f, "could not switch versions: {e}"),
        }
    }
}

impl std::error::Error for ApplyError {}

fn io(e: impl std::fmt::Display) -> ApplyError {
    ApplyError::Io(e.to_string())
}

pub struct Plan<'a> {
    /// The verified `.tar.gz`.
    pub archive: &'a Path,
    /// The version it must contain.
    pub version: &'a Version,
    /// The version being replaced (recorded beside the retained copy).
    pub current: &'a Version,
    /// The installed bundle to replace.
    pub bundle: &'a Path,
    /// Where the previous bundle is kept (same volume as `bundle` is not required, but a rename
    /// across volumes fails and is reported before anything changes).
    pub retain: &'a Path,
    /// Verify the bundle's code signature on macOS (tests turn this off).
    pub check_signature: bool,
}

/// Removes the staging folder however `apply` ends.
struct Stage(PathBuf);

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn apply(plan: &Plan) -> Result<(), ApplyError> {
    let parent = plan.bundle.parent().ok_or(ApplyError::NoApp)?;
    let stage = Stage(parent.join(format!(".foyer-update-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&stage.0);
    std::fs::create_dir(&stage.0).map_err(|_| ApplyError::NotWritable(parent.display().to_string()))?;
    extract::extract(plan.archive, &stage.0).map_err(ApplyError::Extract)?;
    let staged = bundle::find_app(&stage.0).ok_or(ApplyError::NoApp)?;
    bundle::check_staged(&staged, plan.version, plan.check_signature).map_err(ApplyError::Bundle)?;

    let previous = plan.retain.join(PREVIOUS);
    let _ = std::fs::remove_dir_all(&previous);
    std::fs::create_dir_all(&previous).map_err(io)?;
    let kept = previous.join(APP_NAME);
    std::fs::rename(plan.bundle, &kept).map_err(io)?;
    if let Err(e) = std::fs::rename(&staged, plan.bundle) {
        let _ = std::fs::rename(&kept, plan.bundle);
        return Err(io(e));
    }
    // Best effort: the version label only decorates the Restore action.
    let _ = std::fs::write(previous.join(VERSION_FILE), plan.current.to_string());
    Ok(())
}

/// The retained previous version, if one exists and is intact.
pub fn previous_version(retain: &Path) -> Option<Version> {
    let dir = retain.join(PREVIOUS);
    dir.join(APP_NAME).is_dir().then_some(())?;
    Version::parse(std::fs::read_to_string(dir.join(VERSION_FILE)).ok()?.trim())
}

/// Switches back to the retained previous version. The bundle being replaced is kept under
/// `discarded` until the next update, so a mistaken restore can still be undone by hand.
pub fn restore_previous(bundle: &Path, retain: &Path) -> Result<(), ApplyError> {
    let kept = retain.join(PREVIOUS).join(APP_NAME);
    if !kept.is_dir() {
        return Err(ApplyError::NoPrevious);
    }
    let discarded = retain.join(DISCARDED);
    let _ = std::fs::remove_dir_all(&discarded);
    std::fs::create_dir_all(&discarded).map_err(io)?;
    let aside = discarded.join(APP_NAME);
    std::fs::rename(bundle, &aside).map_err(io)?;
    if let Err(e) = std::fs::rename(&kept, bundle) {
        let _ = std::fs::rename(&aside, bundle);
        return Err(io(e));
    }
    let _ = std::fs::remove_dir_all(retain.join(PREVIOUS));
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::bundle::tests::fake_app;
    use super::super::extract::tests::{archive, temp};
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    /// An archive holding `Foyer.app` of `version` inside a top folder, like the release does.
    fn release_archive(dir: &Path, version: &str) -> PathBuf {
        let src = dir.join("src");
        let app = fake_app(&src, version, "new");
        let plist = std::fs::read(app.join("Contents/Info.plist")).unwrap();
        let tgz = dir.join("update.tar.gz");
        archive(
            &tgz,
            &[
                ("pkg/Foyer.app/Contents/MacOS/aether-foyer", 0o755, &b"new"[..]),
                ("pkg/Foyer.app/Contents/Info.plist", 0o644, &plist[..]),
            ],
        );
        tgz
    }

    fn plan<'a>(tgz: &'a Path, version: &'a Version, current: &'a Version, bundle: &'a Path, retain: &'a Path) -> Plan<'a> {
        Plan { archive: tgz, version, current, bundle, retain, check_signature: false }
    }

    #[test]
    fn replaces_the_bundle_and_keeps_the_previous_one() {
        let dir = temp("apply-ok");
        let tgz = release_archive(&dir, "0.0.3");
        let apps = dir.join("Applications");
        let bundle = fake_app(&apps, "0.0.2", "old");
        let retain = dir.join("retain");
        let (new, old) = (v("0.0.3"), v("0.0.2"));
        apply(&plan(&tgz, &new, &old, &bundle, &retain)).unwrap();
        assert_eq!(std::fs::read_to_string(bundle.join("Contents/MacOS/aether-foyer")).unwrap(), "new");
        assert_eq!(previous_version(&retain), Some(old));
        let kept = retain.join("previous/Foyer.app/Contents/MacOS/aether-foyer");
        assert_eq!(std::fs::read_to_string(kept).unwrap(), "old");
        assert!(std::fs::read_dir(&apps).unwrap().flatten().all(|e| e.file_name() == "Foyer.app"), "stage folder left behind");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wrong_version_changes_nothing() {
        let dir = temp("apply-wrong");
        let tgz = release_archive(&dir, "0.0.3");
        let apps = dir.join("Applications");
        let bundle = fake_app(&apps, "0.0.2", "old");
        let retain = dir.join("retain");
        let (announced, old) = (v("0.0.4"), v("0.0.2"));
        let result = apply(&plan(&tgz, &announced, &old, &bundle, &retain));
        assert!(matches!(result, Err(ApplyError::Bundle(BundleError::WrongVersion { .. }))));
        assert_eq!(std::fs::read_to_string(bundle.join("Contents/MacOS/aether-foyer")).unwrap(), "old");
        assert_eq!(previous_version(&retain), None);
        assert!(std::fs::read_dir(&apps).unwrap().flatten().all(|e| e.file_name() == "Foyer.app"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_archive_without_the_app_changes_nothing() {
        let dir = temp("apply-noapp");
        let tgz = dir.join("update.tar.gz");
        archive(&tgz, &[("pkg/readme.txt", 0o644, &b"hi"[..])]);
        let bundle = fake_app(&dir.join("Applications"), "0.0.2", "old");
        let (new, old) = (v("0.0.3"), v("0.0.2"));
        let result = apply(&plan(&tgz, &new, &old, &bundle, &dir.join("retain")));
        assert_eq!(result, Err(ApplyError::NoApp));
        assert_eq!(std::fs::read_to_string(bundle.join("Contents/MacOS/aether-foyer")).unwrap(), "old");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn restores_the_previous_version_once() {
        let dir = temp("apply-restore");
        let tgz = release_archive(&dir, "0.0.3");
        let bundle = fake_app(&dir.join("Applications"), "0.0.2", "old");
        let retain = dir.join("retain");
        let (new, old) = (v("0.0.3"), v("0.0.2"));
        apply(&plan(&tgz, &new, &old, &bundle, &retain)).unwrap();
        restore_previous(&bundle, &retain).unwrap();
        assert_eq!(std::fs::read_to_string(bundle.join("Contents/MacOS/aether-foyer")).unwrap(), "old");
        assert_eq!(previous_version(&retain), None);
        assert_eq!(restore_previous(&bundle, &retain), Err(ApplyError::NoPrevious));
        let discarded = retain.join("discarded/Foyer.app/Contents/MacOS/aether-foyer");
        assert_eq!(std::fs::read_to_string(discarded).unwrap(), "new");
        let _ = std::fs::remove_dir_all(dir);
    }
}
