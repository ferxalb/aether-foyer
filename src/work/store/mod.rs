//! Durable work sessions: one JSON Lines file per session, written by a background thread and
//! read back by replaying it through the session reducer.
//!
//! Layout under the store root (`<config dir>/work`):
//! * `sessions/<16 hex>.jsonl`: the session header line, then its events, append-only;
//! * `state.json`: which session each project shows (written atomically).
//!
//! Policy (see `docs/ade/PERSISTENCE.md`):
//! * Privacy: the root and `sessions/` are created owner-only (0700) and files owner-only
//!   (0600); existing ones are tightened. Nothing is ever sent anywhere.
//! * Durability: every batch of events is written as soon as the UI applies it, so an
//!   application crash loses nothing already applied; `fsync` follows each step's end, each
//!   deletion and the flush at quit, so an operating-system crash or power loss can lose at
//!   most the output written since the last of those.
//! * Integrity: files are never rewritten. Records that cannot be read or applied are skipped
//!   on load, counted, and left on disk; a cut-off last line is terminated before the next
//!   append, so it stays a separate (skipped) record and never corrupts the next one.
//! * Replay never executes anything: commands that were running are restored as interrupted.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use super::ids::SessionId;

mod load;
mod scan;
mod state;
mod writer;

pub use load::{Loaded, load};
pub use state::State;
pub use writer::{Op, WriteFailure, Writer};

/// Lines longer than this are not parsed (they are skipped and kept on disk).
pub const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct StorePaths {
    pub root: PathBuf,
}

impl StorePaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The store beside a configuration file (`<dir of config>/work`).
    pub fn beside_config(config: &Path) -> Option<Self> {
        config.parent().map(|dir| Self::new(dir.join("work")))
    }

    pub fn sessions(&self) -> PathBuf {
        self.root.join("sessions")
    }

    pub fn session_file(&self, id: SessionId) -> PathBuf {
        self.sessions().join(format!("{}.jsonl", id.hex()))
    }

    pub fn state_file(&self) -> PathBuf {
        self.root.join("state.json")
    }

    /// Creates the directories owner-only, or tightens them if they exist.
    pub fn prepare(&self) -> io::Result<()> {
        for dir in [self.root.clone(), self.sessions()] {
            private_dir(&dir)?;
        }
        Ok(())
    }
}

fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    restrict(dir, 0o700)
}

/// Opens `path` for appending, creating it owner-only (0600).
fn open_private(path: &Path, create: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.append(true).create(create);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    restrict(path, 0o600)?;
    Ok(file)
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let current = fs::metadata(path)?.permissions().mode() & 0o777;
    if current != mode {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn restrict(_: &Path, _: u32) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_limits;
