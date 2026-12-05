//! Finding the running app bundle and checking a staged one before it replaces it.

use super::version::Version;
use std::path::{Path, PathBuf};

pub const APP_NAME: &str = "Foyer.app";
const EXECUTABLE: &str = "Contents/MacOS/aether-foyer";
/// Where the legacy shell installer keeps versions; those installs are switched by symlink and
/// are not replaced in place.
const LEGACY_MARKER: &str = "/distribution/releases/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BundleError {
    /// Not running from an `.app` bundle (for example `cargo run`).
    NotABundle,
    /// Installed by the legacy `install.sh`; it keeps managing that copy.
    Legacy,
    Missing(&'static str),
    NotExecutable,
    /// The staged bundle is not the version the manifest announced.
    WrongVersion { expected: String, found: String },
    Link(String),
    Signature,
    Io(String),
}

impl std::fmt::Display for BundleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BundleError::NotABundle => f.write_str("Foyer is not running from an app bundle"),
            BundleError::Legacy => f.write_str("this copy is managed by the shell installer; reinstall Foyer once to enable in-app updates"),
            BundleError::Missing(what) => write!(f, "the update has no {what}"),
            BundleError::NotExecutable => f.write_str("the update's executable is not runnable"),
            BundleError::WrongVersion { expected, found } => {
                write!(f, "the update contains version {found}, expected {expected}")
            }
            BundleError::Link(p) => write!(f, "the update contains a link: {p}"),
            BundleError::Signature => f.write_str("the update's app signature is invalid"),
            BundleError::Io(e) => write!(f, "could not inspect the update: {e}"),
        }
    }
}

impl std::error::Error for BundleError {}

/// The bundle that contains `exe` (`…/Foyer.app/Contents/MacOS/aether-foyer`).
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))?;
    bundle.join(EXECUTABLE).is_file().then(|| bundle.to_path_buf())
}

/// The bundle this process runs from, when it can be replaced in place.
pub fn running_bundle() -> Result<PathBuf, BundleError> {
    let exe = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| BundleError::Io(e.to_string()))?;
    let bundle = bundle_of(&exe).ok_or(BundleError::NotABundle)?;
    if bundle.to_string_lossy().contains(LEGACY_MARKER) {
        return Err(BundleError::Legacy);
    }
    Ok(bundle)
}

/// Finds `Foyer.app` at the top of `dir` or one folder down (both archive layouts).
pub fn find_app(dir: &Path) -> Option<PathBuf> {
    let direct = dir.join(APP_NAME);
    if direct.is_dir() {
        return Some(direct);
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path().join(APP_NAME))
        .find(|p| p.is_dir())
}

/// Checks a staged bundle: runnable executable, the announced version, no links. With
/// `signature` the macOS ad-hoc/structural code signature is verified as well.
pub fn check_staged(app: &Path, expected: &Version, signature: bool) -> Result<(), BundleError> {
    let exe = app.join(EXECUTABLE);
    let meta = std::fs::metadata(&exe).map_err(|_| BundleError::Missing("executable"))?;
    if !meta.is_file() || !is_executable(&meta) {
        return Err(BundleError::NotExecutable);
    }
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).map_err(|_| BundleError::Missing("Info.plist"))?;
    let found = plist_string(&plist, "FoyerReleaseVersion").ok_or(BundleError::Missing("version"))?;
    if found != expected.to_string() {
        return Err(BundleError::WrongVersion { expected: expected.to_string(), found });
    }
    reject_links(app)?;
    if signature && !codesign_ok(app) {
        return Err(BundleError::Signature);
    }
    Ok(())
}

#[cfg(unix)]
fn is_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &std::fs::Metadata) -> bool {
    true
}

/// The `<string>` that follows `<key>name</key>` in a property list.
pub(crate) fn plist_string(plist: &str, key: &str) -> Option<String> {
    let after = plist.split_once(&format!("<key>{key}</key>"))?.1;
    let after = after.split_once("<string>")?.1;
    Some(after.split_once("</string>")?.0.trim().to_string())
}

fn reject_links(dir: &Path) -> Result<(), BundleError> {
    for entry in std::fs::read_dir(dir).map_err(|e| BundleError::Io(e.to_string()))? {
        let entry = entry.map_err(|e| BundleError::Io(e.to_string()))?;
        let kind = entry.file_type().map_err(|e| BundleError::Io(e.to_string()))?;
        if kind.is_symlink() {
            return Err(BundleError::Link(entry.path().display().to_string()));
        }
        if kind.is_dir() {
            reject_links(&entry.path())?;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn codesign_ok(app: &Path) -> bool {
    std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Other platforms have no bundle signature to check; the minisign signature already holds.
#[cfg(not(target_os = "macos"))]
fn codesign_ok(_: &Path) -> bool {
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Writes a minimal bundle of `version` at `<dir>/Foyer.app` and returns its path.
    pub fn fake_app(dir: &Path, version: &str, marker: &str) -> PathBuf {
        let app = dir.join(APP_NAME);
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        let exe = app.join(EXECUTABLE);
        std::fs::write(&exe, marker).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            format!("<plist><dict>\n<key>CFBundleName</key><string>Foyer</string>\n<key>FoyerReleaseVersion</key>\n  <string>{version}</string>\n</dict></plist>"),
        )
        .unwrap();
        app
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn finds_the_bundle_around_an_executable() {
        let dir = super::super::extract::tests::temp("bundle-of");
        let app = fake_app(&dir, "0.0.2", "x");
        assert_eq!(bundle_of(&app.join(EXECUTABLE)), Some(app));
        assert_eq!(bundle_of(&dir.join("target/debug/aether-foyer")), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn finds_the_app_at_the_top_or_one_folder_down() {
        let dir = super::super::extract::tests::temp("find-app");
        assert_eq!(find_app(&dir), None);
        let nested = dir.join("foyer-v0.0.2-macos-universal");
        let app = fake_app(&nested, "0.0.2", "x");
        assert_eq!(find_app(&dir), Some(app));
        let direct = fake_app(&dir, "0.0.2", "x");
        assert_eq!(find_app(&dir), Some(direct));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn accepts_only_the_announced_runnable_bundle() {
        let dir = super::super::extract::tests::temp("check-staged");
        let app = fake_app(&dir, "0.0.2-rc.1", "x");
        assert_eq!(check_staged(&app, &v("0.0.2-rc.1"), false), Ok(()));
        assert!(matches!(check_staged(&app, &v("0.0.2"), false), Err(BundleError::WrongVersion { .. })));
        std::fs::set_permissions(app.join(EXECUTABLE), std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(check_staged(&app, &v("0.0.2-rc.1"), false), Err(BundleError::NotExecutable));
        std::fs::remove_file(app.join(EXECUTABLE)).unwrap();
        assert_eq!(check_staged(&app, &v("0.0.2-rc.1"), false), Err(BundleError::Missing("executable")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refuses_a_bundle_that_contains_a_link() {
        let dir = super::super::extract::tests::temp("check-link");
        let app = fake_app(&dir, "0.0.2", "x");
        std::os::unix::fs::symlink("/etc/passwd", app.join("Contents/Resources-link")).unwrap();
        assert!(matches!(check_staged(&app, &v("0.0.2"), false), Err(BundleError::Link(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reads_plist_strings_across_whitespace() {
        let plist = "<key>A</key><string>1</string>\n<key>B</key>\n   <string> two </string>";
        assert_eq!(plist_string(plist, "B").as_deref(), Some("two"));
        assert_eq!(plist_string(plist, "C"), None);
    }
}
