//! Reading what the walker found, and remembering what it skipped, within fixed bounds.
//!
//! The walker never follows a symlink, but a path it yielded can be replaced by one before the
//! file is opened. [`read`] therefore opens without following a final symlink where the
//! platform allows it (Windows: `FILE_FLAG_OPEN_REPARSE_POINT`), and on Unix it checks that
//! the opened file is the very file the walker saw (same device and inode). A file that fails
//! either check is reported as unreadable, never read through the link. A folder swapped
//! higher up the path is the race `paths.rs` documents: Local runs with the user's
//! permissions and is not a sandbox.

use std::fs::{File, Metadata, OpenOptions};
use std::io::Read;
use std::path::Path;

/// Names kept per kind of skipped entry; the rest are only counted.
const NAMED: usize = 3;

/// A count of skipped entries and the first [`NAMED`] of their paths.
#[derive(Debug, Default)]
pub struct Skipped {
    count: usize,
    names: Vec<String>,
}

impl Skipped {
    pub fn push(&mut self, name: String) {
        self.count += 1;
        if self.names.len() < NAMED {
            self.names.push(name);
        }
    }

    /// For example `2 files over 1048576 bytes not searched (a, b)`.
    pub fn describe(&self, one: &str, many: &str, why: &str) -> Option<String> {
        if self.count == 0 {
            return None;
        }
        let kind = if self.count == 1 { one } else { many };
        let mut names = self.names.join(", ");
        if self.count > self.names.len() {
            names.push_str(", …");
        }
        Some(format!("{} {kind} {why} ({names})", self.count))
    }
}

/// The bytes of the regular file the walker saw at `path` (`walked` is its own metadata),
/// at most `limit + 1` of them; `None` if it cannot be read or is no longer that file.
pub fn read(path: &Path, walked: &Metadata, limit: u64) -> Option<Vec<u8>> {
    let file = open_no_follow(path).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file() || !same_file(walked, &opened) {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Whether `dir` has any entry (for a folder the depth limit keeps the walk out of).
pub fn has_entries(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
}

#[cfg(windows)]
fn open_no_follow(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_FLAG_OPEN_REPARSE_POINT: open a symlink or junction itself, not its target.
    OpenOptions::new()
        .read(true)
        .custom_flags(0x0020_0000)
        .open(path)
}

#[cfg(not(windows))]
fn open_no_follow(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).open(path)
}

#[cfg(unix)]
fn same_file(walked: &Metadata, opened: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    walked.dev() == opened.dev() && walked.ino() == opened.ino()
}

/// A swapped-in link is opened as itself (not a regular file) on Windows; no file id is
/// available on stable Rust to compare further.
#[cfg(not(unix))]
fn same_file(_: &Metadata, _: &Metadata) -> bool {
    true
}
