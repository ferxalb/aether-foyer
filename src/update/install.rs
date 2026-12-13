//! What an update replaces: the macOS app bundle or the Windows executable.

use super::bundle::{self, APP_NAME, BundleError};
use super::exe::EXE_NAME;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// `Foyer.app`, delivered as a `.tar.gz`.
    Bundle(PathBuf),
    /// `aether-foyer.exe`, delivered as a `.zip`.
    Exe(PathBuf),
}

impl Install {
    pub fn path(&self) -> &Path {
        match self {
            Install::Bundle(p) | Install::Exe(p) => p,
        }
    }

    /// The name this install keeps inside the retained-version folders.
    pub fn item(&self) -> &'static str {
        match self {
            Install::Bundle(_) => APP_NAME,
            Install::Exe(_) => EXE_NAME,
        }
    }

    /// Whether `dir` holds a retained copy of this kind (a folder for bundles, a file for exes).
    pub fn is_kept_in(&self, dir: &Path) -> bool {
        let kept = dir.join(self.item());
        match self {
            Install::Bundle(_) => kept.is_dir(),
            Install::Exe(_) => kept.is_file(),
        }
    }
}

/// The install this process runs from, when it can be replaced in place.
pub fn running_install() -> Result<Install, BundleError> {
    if std::env::current_exe().is_ok_and(|exe| installed_by_cargo(&exe)) {
        return Err(BundleError::CargoInstall);
    }
    let bundle = bundle::running_bundle();
    if cfg!(windows) && bundle.is_err() {
        let exe = std::env::current_exe().map_err(|e| BundleError::Io(e.to_string()))?;
        return replaceable_exe(&exe).map(Install::Exe);
    }
    // Elsewhere the bundle lookup's refusal (not an app bundle) is the answer.
    bundle.map(Install::Bundle)
}

/// Whether `exe` is `<root>/bin/<name>` of a `cargo install` (cargo records those installs in
/// `<root>/.crates.toml` and `.crates2.json`, wherever the root is).
pub fn installed_by_cargo(exe: &Path) -> bool {
    let Some(bin) = exe.parent().filter(|p| p.file_name().is_some_and(|n| n == "bin")) else {
        return false;
    };
    bin.parent().is_some_and(|root| root.join(".crates2.json").is_file() || root.join(".crates.toml").is_file())
}

/// `exe` when it is an installed `aether-foyer.exe`, not a development build: those sit under
/// `target\<profile>\` of a checkout, which has a `Cargo.toml` within three levels.
pub fn replaceable_exe(exe: &Path) -> Result<PathBuf, BundleError> {
    let named = exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case(EXE_NAME));
    let in_checkout = exe.ancestors().skip(1).take(3).any(|dir| dir.join("Cargo.toml").is_file());
    if !named || in_checkout {
        return Err(BundleError::NotABundle);
    }
    Ok(exe.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::test_support::temp;

    #[test]
    fn an_installed_exe_is_replaceable() {
        let dir = temp("install-ok");
        let exe = dir.join("Foyer").join(EXE_NAME);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "MZ").unwrap();
        assert_eq!(replaceable_exe(&exe), Ok(exe.clone()));
        let upper = exe.with_file_name("AETHER-FOYER.EXE");
        assert_eq!(replaceable_exe(&upper), Ok(upper));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn development_builds_and_other_programs_are_not() {
        let dir = temp("install-dev");
        let release = dir.join("target").join("release");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        assert_eq!(replaceable_exe(&release.join(EXE_NAME)), Err(BundleError::NotABundle));
        assert_eq!(replaceable_exe(&dir.join("other.exe")), Err(BundleError::NotABundle));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cargo_installs_are_recognised_by_their_records() {
        let dir = temp("install-cargo");
        let exe = dir.join("root").join("bin").join(EXE_NAME);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "MZ").unwrap();
        assert!(!installed_by_cargo(&exe), "a bin folder alone is not enough");
        std::fs::write(dir.join("root").join(".crates2.json"), "{}").unwrap();
        assert!(installed_by_cargo(&exe));
        assert!(!installed_by_cargo(&dir.join("root").join(EXE_NAME)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn kept_copies_are_found_by_kind() {
        let dir = temp("install-kept");
        let exe = Install::Exe(dir.join("a.exe"));
        let app = Install::Bundle(dir.join("Foyer.app"));
        assert!(!exe.is_kept_in(&dir) && !app.is_kept_in(&dir));
        std::fs::write(dir.join(EXE_NAME), "MZ").unwrap();
        std::fs::create_dir(dir.join(APP_NAME)).unwrap();
        assert!(exe.is_kept_in(&dir) && app.is_kept_in(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }
}
