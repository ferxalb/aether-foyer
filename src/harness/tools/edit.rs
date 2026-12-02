//! File modification, in two steps. [`prepare`] computes the exact change (the diff the user
//! approves) and fingerprints the file as it was; [`apply`] writes only if the file is still
//! byte-identical to that fingerprint (otherwise the change is stale and nothing is written),
//! then replaces it atomically: a temporary file in the same folder, flushed to disk, renamed
//! over the original (permissions kept). A failure leaves the original untouched.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use similar::TextDiff;

use super::files::MAX_FILE;
use super::paths::Root;
use super::{RESULT_LIMIT, bounded};

#[derive(Clone, Debug, PartialEq)]
pub struct PreparedEdit {
    pub path: String,
    pub file: PathBuf,
    /// Fingerprint of the file the change was computed from (`None`: it must not exist).
    pub before: Option<String>,
    pub after: String,
    /// Unified diff the user approves.
    pub diff: String,
}

pub fn fingerprint(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

fn current(file: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::symlink_metadata(file) {
        Err(_) => Ok(None),
        Ok(m) if m.file_type().is_symlink() => {
            Err("The file is a symbolic link; edit its target.".into())
        }
        Ok(m) if !m.is_file() => Err("The path is not a regular file.".into()),
        Ok(m) if m.len() > MAX_FILE => Err(format!("Files over {MAX_FILE} bytes are not edited.")),
        Ok(_) => fs::read(file).map(Some).map_err(|e| e.to_string()),
    }
}

pub fn prepare(root: &Root, path: &str, old: &str, new: &str) -> Result<PreparedEdit, String> {
    let file = root.resolve(path)?;
    let existing = current(&file).map_err(|e| format!("{path}: {e}"))?;
    let (before, text, after) = match (existing, old.is_empty()) {
        (None, true) => (None, String::new(), new.to_string()),
        (None, false) => {
            return Err(format!(
                "{path} does not exist. Use an empty old_text to create it."
            ));
        }
        (Some(_), true) => {
            return Err(format!(
                "{path} already exists; old_text must name the text to replace."
            ));
        }
        (Some(bytes), false) => {
            let text = String::from_utf8(bytes.clone())
                .map_err(|_| format!("{path} is not UTF-8 text."))?;
            let count = text.matches(old).count();
            if count != 1 {
                return Err(format!(
                    "old_text occurs {count} times in {path}; it must occur exactly once. Include more surrounding lines."
                ));
            }
            let after = text.replacen(old, new, 1);
            (Some(fingerprint(&bytes)), text, after)
        }
    };
    if after.len() as u64 > MAX_FILE {
        return Err(format!("The result would exceed {MAX_FILE} bytes."));
    }
    if before.is_some() && after == text {
        return Err("old_text and new_text are identical; nothing would change.".into());
    }
    let diff = TextDiff::from_lines(&text, &after)
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{path}"), &format!("b/{path}"))
        .to_string();
    Ok(PreparedEdit {
        path: path.to_string(),
        file,
        before,
        after,
        diff,
    })
}

/// Writes an approved edit. `Ok` is the result the model reads.
pub fn apply(root: &Root, edit: &PreparedEdit) -> Result<String, String> {
    let file = root.resolve(&edit.path)?;
    if file != edit.file {
        return Err(format!(
            "{} now resolves elsewhere; nothing was written.",
            edit.path
        ));
    }
    let now = current(&file).map_err(|e| format!("{}: {e}", edit.path))?;
    if now.as_deref().map(fingerprint) != edit.before {
        return Err(format!(
            "{} changed after the edit was proposed; nothing was written. Read it again.",
            edit.path
        ));
    }
    write_atomic(&file, edit.after.as_bytes())
        .map_err(|e| format!("{}: {e}; nothing was written.", edit.path))?;
    let verb = if edit.before.is_some() {
        "Edited"
    } else {
        "Created"
    };
    let summary = format!("{verb} {}.\n{}", edit.path, edit.diff);
    Ok(if summary.len() > RESULT_LIMIT {
        bounded(&summary)
    } else {
        summary
    })
}

fn write_atomic(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = file.parent().ok_or(std::io::ErrorKind::NotFound)?;
    fs::create_dir_all(dir)?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let temp = dir.join(format!(".{name}.foyer-{}.tmp", std::process::id()));
    let result = (|| {
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        if let Ok(meta) = fs::metadata(file) {
            out.set_permissions(meta.permissions())?;
        }
        out.write_all(bytes)?;
        out.sync_all()?;
        fs::rename(&temp, file)?;
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all(); // Persist the rename where the platform allows it.
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
