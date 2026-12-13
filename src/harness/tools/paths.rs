//! Confinement of tool paths to the project root.
//!
//! A path must be relative, may not contain `..`, and must resolve (following every symlink
//! of the part that exists) to a place inside the canonical project root. A path that does not
//! exist yet (a file to create) is checked through its deepest existing ancestor, and its
//! remaining components must be plain names. The check is repeated right before a write, so a
//! symlink swapped in after the approval is still caught; a race inside that window is
//! possible and documented (commands are confined by `work::sandbox`, but file edits run with the user's permissions).
//!
//! On Windows the root is a verbatim (`\\?\`) path, so every component is pushed as a
//! plain name: drive-relative (`C:x`), rooted (`\x`) and UNC paths are rejected as prefixes
//! or roots, device names are not special, and a `:` (an NTFS stream) is refused.

use std::path::{Component, Path, PathBuf};

/// The project root, canonicalized once.
#[derive(Clone, Debug)]
pub struct Root(PathBuf);

impl Root {
    pub fn new(path: &Path) -> Result<Self, String> {
        let canonical = path.canonicalize().map_err(|e| {
            format!(
                "The project folder {} is not available: {e}",
                path.display()
            )
        })?;
        Ok(Self(canonical))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The absolute path for `relative`, or why it is not allowed.
    pub fn resolve(&self, relative: &str) -> Result<PathBuf, String> {
        let rel = Path::new(relative);
        if relative.is_empty() || relative.contains('\0') {
            return Err("The path is empty.".into());
        }
        if rel.is_absolute() {
            return Err(format!(
                "{relative} is absolute; paths are relative to the project root."
            ));
        }
        let mut joined = self.0.clone();
        for part in rel.components() {
            match part {
                // Windows: `name:stream` would open an NTFS alternate data stream.
                Component::Normal(name)
                    if cfg!(windows) && name.to_string_lossy().contains(':') =>
                {
                    return Err(format!("{relative} names a file stream; use a plain path."));
                }
                Component::Normal(name) => joined.push(name),
                Component::CurDir => {}
                _ => return Err(format!("{relative} leaves the project folder.")),
            }
        }
        super::sensitive::check(rel)?;
        let mut existing = joined.as_path();
        let mut rest = Vec::new();
        while !existing.exists() && existing.symlink_metadata().is_err() {
            rest.push(existing.file_name().map(PathBuf::from).unwrap_or_default());
            existing = existing
                .parent()
                .ok_or("The path has no existing folder.")?;
        }
        let real = existing
            .canonicalize()
            .map_err(|_| format!("{relative} points to something that does not exist."))?;
        if !real.starts_with(&self.0) {
            return Err(format!("{relative} resolves outside the project folder."));
        }
        let mut full = real;
        for name in rest.into_iter().rev() {
            full.push(name);
        }
        // Check the resolved destination too, including aliases inside the project.
        super::sensitive::check(full.strip_prefix(&self.0).expect("checked project root"))?;
        Ok(full)
    }

    /// `path` relative to the root, for display, with `/` separators on every platform (a
    /// Windows path is accepted back either way, since `resolve` splits on both).
    pub fn display(&self, path: &Path) -> String {
        let rel = path.strip_prefix(&self.0).unwrap_or(path);
        let s = rel.to_string_lossy();
        if s.is_empty() {
            ".".into()
        } else if cfg!(windows) {
            s.replace('\\', "/")
        } else {
            s.into_owned()
        }
    }
}
