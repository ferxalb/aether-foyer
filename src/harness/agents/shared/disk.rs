//! Reading project files for evidence and proposals: confined to the project root, regular
//! files only, bounded. Never holds a lock of the tree.

use std::fs;

use crate::harness::tools::edit::fingerprint;
use crate::harness::tools::files::MAX_FILE;
use crate::harness::tools::paths::Root;

/// The fingerprint of the file at `rel`; `None` if it does not exist.
pub fn print(root: &Root, rel: &str) -> Result<Option<String>, String> {
    let file = root.resolve(rel)?;
    match fs::symlink_metadata(&file) {
        Err(_) => Ok(None),
        Ok(m) if m.file_type().is_symlink() => Err(format!("{rel} is a symbolic link")),
        Ok(m) if !m.is_file() => Err(format!("{rel} is not a regular file")),
        Ok(m) if m.len() > MAX_FILE => Err(format!("{rel} is over {MAX_FILE} bytes")),
        Ok(_) => fs::read(&file)
            .map(|bytes| Some(fingerprint(&bytes)))
            .map_err(|e| format!("{rel}: {e}")),
    }
}

/// The UTF-8 text of an existing regular file of the project.
pub fn text(root: &Root, rel: &str) -> Result<String, String> {
    let file = root.resolve(rel)?;
    let meta = fs::symlink_metadata(&file).map_err(|_| format!("{rel} does not exist"))?;
    if !meta.is_file() {
        return Err(format!("{rel} is not a regular file"));
    }
    if meta.len() > MAX_FILE {
        return Err(format!("{rel} is over {MAX_FILE} bytes"));
    }
    let bytes = fs::read(&file).map_err(|e| format!("{rel}: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{rel} is not UTF-8 text"))
}
