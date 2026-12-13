//! Safe unpacking of the (already signature-verified) update archive.
//!
//! The signature is the real gate; these checks are defense in depth and keep a malformed
//! archive from touching anything outside the staging directory: only regular files and
//! directories, relative paths without `..`, bounded entry count and size. Links of any kind
//! are refused (the app bundle has none).

use flate2::read::GzDecoder;
use std::path::{Component, Path};

pub const MAX_ENTRIES: usize = 20_000;
pub const MAX_UNPACKED_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtractError {
    Io(String),
    /// A link, device or other entry the bundle never contains.
    Unsupported(String),
    /// An absolute path, `..`, or a path that would land outside the destination.
    UnsafePath(String),
    TooLarge,
}

impl std::fmt::Display for ExtractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExtractError::Io(e) => write!(f, "could not unpack the update: {e}"),
            ExtractError::Unsupported(p) => write!(f, "the update contains an unsupported entry: {p}"),
            ExtractError::UnsafePath(p) => write!(f, "the update contains an unsafe path: {p}"),
            ExtractError::TooLarge => f.write_str("the update unpacks to more than allowed"),
        }
    }
}

impl std::error::Error for ExtractError {}

fn io(e: impl std::fmt::Display) -> ExtractError {
    ExtractError::Io(e.to_string())
}

/// Unpacks `archive` (a `.tar.gz`) into the existing directory `dest`.
pub fn extract(archive: &Path, dest: &Path) -> Result<(), ExtractError> {
    let file = std::fs::File::open(archive).map_err(io)?;
    let mut tar = tar::Archive::new(GzDecoder::new(file));
    tar.set_preserve_permissions(true);
    tar.set_unpack_xattrs(false);
    tar.set_overwrite(false);
    let (mut count, mut total) = (0usize, 0u64);
    for entry in tar.entries().map_err(io)? {
        let mut entry = entry.map_err(io)?;
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions() {
            continue;
        }
        let shown = entry.path().map_err(io)?.display().to_string();
        if !(kind.is_file() || kind.is_dir()) {
            return Err(ExtractError::Unsupported(shown));
        }
        count += 1;
        total = total.saturating_add(entry.size());
        if count > MAX_ENTRIES || total > MAX_UNPACKED_BYTES {
            return Err(ExtractError::TooLarge);
        }
        let relative = entry.path().map_err(io)?;
        if !relative.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
            return Err(ExtractError::UnsafePath(shown));
        }
        // `unpack_in` also refuses anything that would escape; `false` means it skipped one.
        if !entry.unpack_in(dest).map_err(io)? {
            return Err(ExtractError::UnsafePath(shown));
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::os::unix::fs::PermissionsExt;

    pub fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("foyer-update-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Builds a `.tar.gz` from `(path, mode, content)` files.
    pub fn archive(path: &Path, files: &[(&str, u32, &[u8])]) {
        let mut builder = tar::Builder::new(GzEncoder::new(std::fs::File::create(path).unwrap(), Compression::fast()));
        for (name, mode, content) in files {
            let mut header = tar::Header::new_gnu();
            // Write the name directly so tests can also create paths `set_path` would refuse.
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_size(content.len() as u64);
            header.set_mode(*mode);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            builder.append(&header, *content).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn unpacks_files_with_their_permissions() {
        let dir = temp("extract-ok");
        let tgz = dir.join("a.tar.gz");
        archive(&tgz, &[("App/bin/run", 0o755, &b"#!/bin/sh\n"[..]), ("App/data.txt", 0o644, &b"hi"[..])]);
        let out = dir.join("out");
        std::fs::create_dir(&out).unwrap();
        extract(&tgz, &out).unwrap();
        assert_eq!(std::fs::read(out.join("App/data.txt")).unwrap(), b"hi");
        let mode = std::fs::metadata(out.join("App/bin/run")).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refuses_paths_that_escape_the_destination() {
        let dir = temp("extract-escape");
        let tgz = dir.join("a.tar.gz");
        archive(&tgz, &[("../evil", 0o644, &b"x"[..])]);
        let out = dir.join("out");
        std::fs::create_dir(&out).unwrap();
        assert!(matches!(extract(&tgz, &out), Err(ExtractError::UnsafePath(_))));
        assert!(!dir.join("evil").exists());
        archive(&tgz, &[("/tmp/foyer-absolute", 0o644, &b"x"[..])]);
        assert!(matches!(extract(&tgz, &out), Err(ExtractError::UnsafePath(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refuses_links() {
        let dir = temp("extract-link");
        let tgz = dir.join("a.tar.gz");
        let mut builder = tar::Builder::new(GzEncoder::new(std::fs::File::create(&tgz).unwrap(), Compression::fast()));
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        builder.append_link(&mut header, "App/link", "/etc/passwd").unwrap();
        builder.into_inner().unwrap().finish().unwrap();
        let out = dir.join("out");
        std::fs::create_dir(&out).unwrap();
        assert!(matches!(extract(&tgz, &out), Err(ExtractError::Unsupported(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_truncated_archive_is_an_error_not_a_partial_success() {
        let dir = temp("extract-cut");
        let tgz = dir.join("a.tar.gz");
        archive(&tgz, &[("App/big", 0o644, &[7u8; 100_000][..])]);
        let bytes = std::fs::read(&tgz).unwrap();
        std::fs::write(&tgz, &bytes[..bytes.len() / 2]).unwrap();
        let out = dir.join("out");
        std::fs::create_dir(&out).unwrap();
        assert!(matches!(extract(&tgz, &out), Err(ExtractError::Io(_))));
        let _ = std::fs::remove_dir_all(dir);
    }
}
