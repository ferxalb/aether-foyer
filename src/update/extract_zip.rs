//! Safe unpacking of the (already signature-verified) Windows update zip.
//!
//! Same rules as the tar extractor in [`super::extract`]: only regular files and directories,
//! relative names made of plain components, a bounded entry count and unpacked size, and no
//! links of any kind. Zip adds Windows-specific traps, so names are also refused when they
//! contain `\` or `:` (drive letters, alternate data streams), end in a dot or space, or name a
//! reserved device (`NUL`, `COM1`, ...). Files are created with `create_new`, so nothing is
//! overwritten, and the unpacked size is counted from the bytes actually written.

use super::extract::{ExtractError, MAX_ENTRIES, MAX_UNPACKED_BYTES};
use std::io::Read;
use std::path::{Path, PathBuf};

const S_IFMT: u32 = 0o170000;
const S_IFREG: u32 = 0o100000;
const S_IFDIR: u32 = 0o040000;
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn io(e: impl std::fmt::Display) -> ExtractError {
    ExtractError::Io(e.to_string())
}

/// The relative path for an entry name, or `None` when any part of it is unsafe.
pub(crate) fn safe_relative(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['\\', ':', '\0']) || name.starts_with('/') {
        return None;
    }
    let mut path = PathBuf::new();
    for part in name.trim_end_matches('/').split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        let bad = part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with(['.', ' '])
            || part.chars().any(char::is_control)
            || RESERVED.contains(&stem.as_str());
        if bad {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// Unpacks `archive` (a `.zip`) into the existing directory `dest`.
pub fn extract_zip(archive: &Path, dest: &Path) -> Result<(), ExtractError> {
    let file = std::fs::File::open(archive).map_err(io)?;
    let mut zip = zip::ZipArchive::new(file).map_err(io)?;
    if zip.len() > MAX_ENTRIES {
        return Err(ExtractError::TooLarge);
    }
    let mut total = 0u64;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(io)?;
        let shown = entry.name().map(|n| n.into_owned()).unwrap_or_else(|_| format!("entry {index}"));
        let kind = entry.unix_mode().map(|m| m & S_IFMT).filter(|k| *k != 0);
        let plain = !entry.is_symlink() && kind.is_none_or(|k| k == S_IFREG || k == S_IFDIR);
        if !plain {
            return Err(ExtractError::Unsupported(shown));
        }
        let relative = safe_relative(&shown).ok_or_else(|| ExtractError::UnsafePath(shown.clone()))?;
        let target = dest.join(&relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(io)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(io)?;
        let room = MAX_UNPACKED_BYTES - total;
        let written = std::io::copy(&mut (&mut entry).take(room + 1), &mut out).map_err(io)?;
        total += written;
        if total > MAX_UNPACKED_BYTES {
            return Err(ExtractError::TooLarge);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::test_support::{release_zip, temp, zip_of, zip_with_link};

    #[test]
    fn unpacks_files_and_folders() {
        let dir = temp("zip-ok");
        let (zip, out) = (dir.join("a.zip"), dir.join("out"));
        std::fs::create_dir(&out).unwrap();
        release_zip(&zip, b"MZ-exe");
        extract_zip(&zip, &out).unwrap();
        assert_eq!(std::fs::read(out.join("pkg/aether-foyer.exe")).unwrap(), b"MZ-exe");
        assert_eq!(std::fs::read(out.join("pkg/README.md")).unwrap(), b"readme");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refuses_links() {
        let dir = temp("zip-link");
        let (zip, out) = (dir.join("a.zip"), dir.join("out"));
        std::fs::create_dir(&out).unwrap();
        zip_with_link(&zip);
        assert!(matches!(extract_zip(&zip, &out), Err(ExtractError::Unsupported(p)) if p.ends_with("link")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refuses_paths_that_escape_or_hide() {
        for name in [
            "../evil.exe",
            "pkg/../../evil.exe",
            "/abs/evil.exe",
            "C:/evil.exe",
            "C:evil.exe",
            "pkg\\..\\evil.exe",
            "pkg/a.exe:stream",
            "pkg/nul",
            "pkg/AUX.txt",
            "pkg/trailing.",
            "pkg/space ",
            "pkg//double",
        ] {
            let dir = temp("zip-bad");
            let (zip, out) = (dir.join("a.zip"), dir.join("out"));
            std::fs::create_dir(&out).unwrap();
            zip_of(&zip, &[(name, &b"x"[..])]);
            let result = extract_zip(&zip, &out);
            assert!(matches!(result, Err(ExtractError::UnsafePath(_))), "{name} was accepted: {result:?}");
            assert!(!dir.join("evil.exe").exists());
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_truncated_or_foreign_file_is_an_error() {
        let dir = temp("zip-trunc");
        let (zip, out) = (dir.join("a.zip"), dir.join("out"));
        std::fs::create_dir(&out).unwrap();
        release_zip(&zip, &[b'M'; 4096]);
        let bytes = std::fs::read(&zip).unwrap();
        std::fs::write(&zip, &bytes[..bytes.len() / 2]).unwrap();
        assert!(matches!(extract_zip(&zip, &out), Err(ExtractError::Io(_))));
        std::fs::write(&zip, b"not a zip at all").unwrap();
        assert!(matches!(extract_zip(&zip, &out), Err(ExtractError::Io(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn never_overwrites_an_existing_file() {
        let dir = temp("zip-exists");
        let (zip, out) = (dir.join("a.zip"), dir.join("out"));
        std::fs::create_dir_all(out.join("pkg")).unwrap();
        std::fs::write(out.join("pkg/aether-foyer.exe"), "existing").unwrap();
        release_zip(&zip, b"MZ");
        assert!(extract_zip(&zip, &out).is_err());
        assert_eq!(std::fs::read_to_string(out.join("pkg/aether-foyer.exe")).unwrap(), "existing");
        let _ = std::fs::remove_dir_all(dir);
    }
}
