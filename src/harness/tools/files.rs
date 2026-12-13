//! Read-only file tools: list and read a bounded range ([`super::search`] searches). All
//! bounded in entries and bytes; none follows a symlink (symlinks are listed with a trailing
//! `@` and never entered).
//!
//! Folders are walked with the `ignore` crate (ripgrep's walker), so the repository's own
//! exclusions (.gitignore, .ignore, .git/info/exclude and the user's global git excludes)
//! keep build output and dependencies out of every listing and search.

use std::fs;
use std::path::Path;

use ignore::WalkBuilder;
use ignore::overrides::Override;

use crate::harness::provider::Cancel;

use super::paths::Root;
use super::{RESULT_LIMIT, bounded};

const MAX_ENTRIES: usize = 500;
/// Files larger than this are not read or searched.
pub const MAX_FILE: u64 = 1 << 20;

/// Read only a regular instruction file, up to one byte past the limit to detect truncation.
pub(crate) fn instruction(path: &Path, limit: usize) -> Option<(String, bool)> {
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    let mut bytes = super::walked::read(path, &metadata, limit as u64)?;
    let truncated = bytes.len() > limit;
    bytes.truncate(limit);
    if let Err(error) = std::str::from_utf8(&bytes) {
        if !truncated || error.error_len().is_some() {
            return None;
        }
        bytes.truncate(error.valid_up_to());
    }
    Some((String::from_utf8(bytes).ok()?, truncated))
}

/// A depth-first walk under `base` in name order, `depth` levels deep, that applies the
/// repository's exclusions the way ripgrep does (a .gitignore only inside a git repository)
/// but keeps dotfiles. It never follows a symlink and never enters `.git`. The base itself is
/// yielded first, at depth 0, and is never filtered: an explicitly named path is always used.
///
/// `only` narrows the walk further (a `search_text` glob). It is checked after the
/// repository's exclusions, so unlike ripgrep's `--glob` it never brings an excluded file back.
pub(super) fn walker(base: &Path, depth: usize, only: Option<Override>) -> WalkBuilder {
    let mut builder = WalkBuilder::new(base);
    builder
        .hidden(false)
        .follow_links(false)
        .max_depth(Some(depth))
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(move |entry| {
            let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
            entry.file_name() != ".git"
                && !super::sensitive::protected(entry.file_name())
                && only
                    .as_ref()
                    .is_none_or(|only| !only.matched(entry.path(), is_dir).is_ignore())
        });
    builder
}

pub fn list(root: &Root, path: &str, depth: u32, cancel: &Cancel) -> Result<String, String> {
    let dir = root.resolve(path)?;
    if !dir.is_dir() {
        return Err(format!("{path} is not a folder."));
    }
    let mut out = Vec::new();
    let mut truncated = false;
    for entry in walker(&dir, depth as usize, None).build() {
        cancel.check()?;
        // An unreadable folder is skipped, as before.
        let Ok(entry) = entry else { continue };
        if entry.depth() == 0 {
            continue;
        }
        if out.len() >= MAX_ENTRIES {
            truncated = true;
            break;
        }
        let shown = root.display(entry.path());
        // The entry's own type: a symlinked folder is listed, never entered.
        out.push(match entry.file_type() {
            Some(kind) if kind.is_symlink() => format!("{shown}@"),
            Some(kind) if kind.is_dir() => format!("{shown}/"),
            _ => shown,
        });
    }
    cancel.check()?;
    if truncated {
        out.push(format!(
            "[… more than {MAX_ENTRIES} entries; list a subfolder …]"
        ));
    }
    if out.is_empty() {
        return Ok(format!("{path} is empty."));
    }
    Ok(bounded(&out.join("\n")))
}

fn text_of(root: &Root, path: &str, cancel: &Cancel) -> Result<String, String> {
    cancel.check()?;
    let file = root.resolve(path)?;
    let meta = fs::metadata(&file).map_err(|_| format!("{path} does not exist."))?;
    if !meta.is_file() {
        return Err(format!("{path} is not a file."));
    }
    if meta.len() > MAX_FILE {
        return Err(format!(
            "{path} is {} bytes; files over {MAX_FILE} bytes are not read. Search it instead.",
            meta.len()
        ));
    }
    cancel.check()?;
    let bytes = fs::read(&file).map_err(|e| format!("{path}: {e}"))?;
    cancel.check()?;
    if bytes.contains(&0) {
        return Err(format!("{path} is a binary file."));
    }
    String::from_utf8(bytes).map_err(|_| format!("{path} is not UTF-8 text."))
}

pub fn read(
    root: &Root,
    path: &str,
    start: u32,
    lines: u32,
    cancel: &Cancel,
) -> Result<String, String> {
    let text = text_of(root, path, cancel)?;
    let total = text.lines().count();
    let first = start as usize;
    if first > total.max(1) {
        return Err(format!(
            "{path} has {total} lines; start {first} is past the end."
        ));
    }
    let mut out = String::new();
    let mut last = first.saturating_sub(1);
    for (n, line) in text
        .lines()
        .enumerate()
        .skip(first - 1)
        .take(lines as usize)
    {
        let numbered = format!("{:>5}\t{line}\n", n + 1);
        if out.len() + numbered.len() > RESULT_LIMIT - 200 {
            break;
        }
        out.push_str(&numbered);
        last = n + 1;
    }
    if last < total {
        out.push_str(&format!(
            "[lines {first}-{last} of {total}; read from line {} for more]\n",
            last + 1
        ));
    }
    Ok(out)
}
