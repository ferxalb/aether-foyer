//! The user's home folder, on every platform.

use std::path::PathBuf;

/// `%USERPROFILE%` on Windows (`$HOME` there is only set inside MSYS/Git Bash and holds a
/// POSIX-style path), `$HOME` elsewhere. Empty values count as unset.
pub fn home_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        var("USERPROFILE").or_else(|| var("HOME"))
    } else {
        var("HOME")
    }
}
