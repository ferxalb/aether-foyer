//! Where attached images live: one immutable file per image, named by its SHA-256, under the
//! work store (`<work>/attachments/<sha256>`), owner-only. The session log records only the
//! hash and metadata, so the log stays small and a session file is never rewritten for a blob.
//!
//! Strict on both sides: `put` validates the bytes as an image before anything is written and
//! refuses a hash that does not match; `get` re-hashes what it read, so a file that was
//! edited, truncated or swapped is reported as damaged and never sent to a provider. Writes go
//! to a private temporary file and are renamed into place, so a crash leaves either nothing
//! or a complete blob. Blobs are not removed automatically: the log may still refer to them.

use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::image::{self, Info, MAX_BYTES};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blobs {
    dir: PathBuf,
}

#[derive(Debug)]
pub enum BlobError {
    /// Not a valid attachment; nothing was written.
    Refused(image::Refusal),
    /// The file's contents do not match its name or the recorded size.
    Damaged,
    Missing,
    Io(io::Error),
}

impl std::fmt::Display for BlobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(r) => r.fmt(f),
            Self::Damaged => f.write_str("the stored image does not match its record"),
            Self::Missing => f.write_str("the stored image is missing"),
            Self::Io(e) => write!(f, "the image store failed: {e}"),
        }
    }
}

impl Blobs {
    /// The store inside a work store's root.
    pub fn in_root(root: &Path) -> Self {
        Self {
            dir: root.join("attachments"),
        }
    }

    pub(crate) fn path(&self, sha256: &str) -> Option<PathBuf> {
        image::is_sha256(sha256).then(|| self.dir.join(sha256))
    }

    /// Stores `bytes` once and returns what was recorded about them.
    pub fn put(&self, bytes: &[u8]) -> Result<Info, BlobError> {
        let info = image::inspect(bytes).map_err(BlobError::Refused)?;
        let target = self.path(&info.sha256).ok_or(BlobError::Damaged)?;
        // The same image attached twice is one file, provided what is there is intact.
        if self.get(&info.sha256, info.bytes).is_ok() {
            return Ok(info);
        }
        create_private_dir(&self.dir).map_err(BlobError::Io)?;
        let temp = self.dir.join(format!(".{}.{}.tmp", info.sha256, std::process::id()));
        let written = write_private(&temp, bytes).and_then(|()| fs::rename(&temp, &target));
        if let Err(e) = written {
            let _ = fs::remove_file(&temp);
            return Err(BlobError::Io(e));
        }
        Ok(info)
    }

    /// The bytes of `sha256`, only if they still hash to it and have the recorded length.
    pub fn get(&self, sha256: &str, expected_len: usize) -> Result<Vec<u8>, BlobError> {
        let path = self.path(sha256).ok_or(BlobError::Damaged)?;
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(BlobError::Missing),
            Err(e) => return Err(BlobError::Io(e)),
        };
        let mut bytes = Vec::with_capacity(expected_len.min(MAX_BYTES));
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(BlobError::Io)?;
        let intact = bytes.len() == expected_len
            && image::hex(&Sha256::digest(&bytes)) == sha256;
        if intact { Ok(bytes) } else { Err(BlobError::Damaged) }
    }
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
#[path = "blobs_tests.rs"]
mod tests;
