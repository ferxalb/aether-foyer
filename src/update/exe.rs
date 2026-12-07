//! The single-executable install (Windows portable zip): finding and checking the staged
//! `aether-foyer.exe` before it replaces the running one.
//!
//! Windows lets a running `.exe` be renamed but not overwritten or deleted, so the update
//! switches files by rename ([`super::swap`]) and the new version starts at the next launch.

use super::bundle::BundleError;
use super::version::Version;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const EXE_NAME: &str = "aether-foyer.exe";
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Finds `aether-foyer.exe` at the top of `dir` or one folder down (the release layout).
pub fn find_exe(dir: &Path) -> Option<PathBuf> {
    let direct = dir.join(EXE_NAME);
    if direct.is_file() {
        return Some(direct);
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path().join(EXE_NAME))
        .find(|p| p.is_file())
}

/// How a staged executable reports its version: `Some("0.0.3")` for `aether-foyer 0.0.3`.
pub fn parse_version_output(out: &str) -> Option<String> {
    let version = out.trim().strip_prefix("aether-foyer ")?.trim();
    (!version.is_empty() && !version.contains(char::is_whitespace)).then(|| version.to_string())
}

/// Checks a staged executable: a plain, non-empty PE file that, when `probe` is given, reports
/// the announced version. The probe is the one place a staged file is ever run; production
/// passes [`probe_version`] and tests pass a stand-in.
pub fn check_staged_exe(
    exe: &Path,
    expected: &Version,
    probe: Option<&dyn Fn(&Path) -> Option<String>>,
) -> Result<(), BundleError> {
    let io = |e: std::io::Error| BundleError::Io(e.to_string());
    let meta = std::fs::symlink_metadata(exe).map_err(|_| BundleError::Missing("executable"))?;
    if meta.file_type().is_symlink() {
        return Err(BundleError::Link(exe.display().to_string()));
    }
    let mut magic = [0u8; 2];
    let is_pe = meta.is_file() && std::fs::File::open(exe).map_err(io)?.read_exact(&mut magic).is_ok() && &magic == b"MZ";
    if !is_pe {
        return Err(BundleError::NotExecutable);
    }
    if let Some(probe) = probe {
        let found = probe(exe).ok_or(BundleError::Missing("version"))?;
        if found != expected.to_string() {
            return Err(BundleError::WrongVersion { expected: expected.to_string(), found });
        }
    }
    Ok(())
}

/// Runs `exe --version` (stdin closed, output captured, hard timeout) and parses the answer.
pub fn probe_version(exe: &Path) -> Option<String> {
    let mut child = std::process::Command::new(exe)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(status) if status.success() => break,
            Some(_) => return None,
            None if start.elapsed() > PROBE_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    }
    let mut out = String::new();
    child.stdout.take()?.take(256).read_to_string(&mut out).ok()?;
    parse_version_output(&out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::test_support::temp;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn parses_what_the_binary_prints() {
        assert_eq!(parse_version_output("aether-foyer 0.0.3\r\n"), Some("0.0.3".into()));
        assert_eq!(parse_version_output("aether-foyer 0.0.3-rc.1"), Some("0.0.3-rc.1".into()));
        for bad in ["", "aether-foyer", "aether-foyer ", "other 0.0.3", "aether-foyer 0.0.3 extra"] {
            assert_eq!(parse_version_output(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn finds_the_exe_at_the_top_or_one_folder_down() {
        let dir = temp("exe-find");
        assert_eq!(find_exe(&dir), None);
        std::fs::create_dir(dir.join("pkg")).unwrap();
        std::fs::write(dir.join("pkg").join(EXE_NAME), "MZ").unwrap();
        assert_eq!(find_exe(&dir), Some(dir.join("pkg").join(EXE_NAME)));
        std::fs::write(dir.join(EXE_NAME), "MZ").unwrap();
        assert_eq!(find_exe(&dir), Some(dir.join(EXE_NAME)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn checks_the_staged_file_and_its_version() {
        let dir = temp("exe-check");
        let exe = dir.join(EXE_NAME);
        assert_eq!(check_staged_exe(&exe, &v("0.0.3"), None), Err(BundleError::Missing("executable")));
        std::fs::write(&exe, "").unwrap();
        assert_eq!(check_staged_exe(&exe, &v("0.0.3"), None), Err(BundleError::NotExecutable));
        std::fs::write(&exe, "#!/bin/sh").unwrap();
        assert_eq!(check_staged_exe(&exe, &v("0.0.3"), None), Err(BundleError::NotExecutable));
        std::fs::write(&exe, "MZ-fake").unwrap();
        assert_eq!(check_staged_exe(&exe, &v("0.0.3"), None), Ok(()));
        let says = |s: &'static str| move |_: &Path| Some(s.to_string());
        assert_eq!(check_staged_exe(&exe, &v("0.0.3"), Some(&says("0.0.3"))), Ok(()));
        let wrong = check_staged_exe(&exe, &v("0.0.3"), Some(&says("0.0.2")));
        assert_eq!(wrong, Err(BundleError::WrongVersion { expected: "0.0.3".into(), found: "0.0.2".into() }));
        assert_eq!(check_staged_exe(&exe, &v("0.0.3"), Some(&|_: &Path| None)), Err(BundleError::Missing("version")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
