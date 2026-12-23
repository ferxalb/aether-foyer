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

use crate::harness::provider::Cancel;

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
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let hash = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in hash {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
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
            let fp = fingerprint(&bytes);
            let text =
                String::from_utf8(bytes).map_err(|_| format!("{path} is not UTF-8 text."))?;
            let Some(pos) = text.find(old) else {
                return Err(format!(
                    "old_text occurs 0 times in {path}; it must occur exactly once. Include more surrounding lines."
                ));
            };
            let rest = &text[pos + old.len()..];
            if rest.contains(old) {
                let count = 1 + rest.matches(old).count();
                return Err(format!(
                    "old_text occurs {count} times in {path}; it must occur exactly once. Include more surrounding lines."
                ));
            }
            let mut after = String::with_capacity(text.len() - old.len() + new.len());
            after.push_str(&text[..pos]);
            after.push_str(new);
            after.push_str(rest);
            (Some(fp), text, after)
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
pub fn apply(root: &Root, edit: &PreparedEdit, cancel: &Cancel) -> Result<String, String> {
    cancel.check()?;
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
    write_atomic(&file, edit.after.as_bytes(), || cancel.check())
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

fn write_atomic(
    file: &Path,
    bytes: &[u8],
    check: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let dir = file
        .parent()
        .ok_or_else(|| "Missing parent folder.".to_string())?;
    check()?;
    fs::create_dir_all(dir).map_err(io)?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let temp = dir.join(format!(".{name}.foyer-{}.tmp", std::process::id()));
    check()?;
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(io)?;
    let result = (|| {
        if let Ok(meta) = fs::metadata(file) {
            out.set_permissions(meta.permissions()).map_err(io)?;
        }
        check()?;
        out.write_all(bytes).map_err(io)?;
        out.sync_all().map_err(io)?;
        check()?;
        fs::rename(&temp, file).map_err(io)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::fixture_repo::{BUGGY, FixtureRepo};
    use std::cell::Cell;
    use std::time::Duration;

    #[test]
    fn expiry_after_staging_prevents_rename_and_removes_temp_file() {
        let repo = FixtureRepo::create(&std::env::temp_dir(), "edit-deadline").unwrap();
        let file = repo.root.join("lib/math.sh");
        let clock = Cancel::manual();
        let budget = Duration::from_secs(1);
        let cancel = clock.with_budget(budget);
        let checks = Cell::new(0);
        let result = write_atomic(&file, b"replacement", || {
            checks.set(checks.get() + 1);
            if checks.get() == 4 {
                clock.advance(budget);
            }
            cancel.check()
        });
        assert_eq!(result.unwrap_err(), crate::harness::deadline::EXPIRED);
        assert_eq!(repo.read("lib/math.sh"), BUGGY);
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        repo.remove();
    }
}
