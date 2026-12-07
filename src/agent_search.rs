//! Finding the agent CLIs (`claude`, `codex`, `agy`) on this machine.

use std::fs;
use std::path::{Path, PathBuf};

/// Extensions tried, in order, after the bare name. Only Windows has any: npm installs agent
/// CLIs as `.cmd` shims (and sometimes `.ps1`), native installers as `.exe`.
#[cfg(windows)]
const EXTENSIONS: &[&str] = &["exe", "cmd", "bat", "ps1"];
#[cfg(not(windows))]
const EXTENSIONS: &[&str] = &[];

/// `$PATH` plus the usual install locations: apps started from Finder or Explorer get a
/// minimal `PATH`.
pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = crate::home::home_dir() {
        for rel in [
            ".local/bin",
            ".claude/local",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            ".cargo/bin",
        ] {
            dirs.push(home.join(rel));
        }
    }
    if cfg!(windows) {
        // npm's global prefix and the per-user program folder.
        for var in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                dirs.push(base.join("npm"));
                dirs.push(base.join("Programs"));
            }
        }
    } else {
        dirs.push("/opt/homebrew/bin".into());
        dirs.push("/usr/local/bin".into());
    }
    dirs
}

pub fn find_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().find_map(|dir| {
        let bare = dir.join(name);
        // On Windows the extensionless file beside an npm `.cmd` shim is a POSIX script that
        // cannot run, so only names with an extension count there.
        let plain = (!cfg!(windows)).then(|| bare.clone());
        plain
            .into_iter()
            .chain(EXTENSIONS.iter().map(|e| bare.with_extension(e)))
            .find(|p| is_executable(p))
    })
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}
