//! Read-only file tools: list, read a bounded range, literal text search. All bounded in
//! entries, bytes and files visited; none follows a symlink out of the project (symlinks are
//! listed with a trailing `@` and never entered).

use std::fs;
use std::path::Path;

use crate::harness::provider::Cancel;

use super::paths::Root;
use super::{RESULT_LIMIT, bounded};

const MAX_ENTRIES: usize = 500;
/// Files larger than this are not read or searched.
pub const MAX_FILE: u64 = 1 << 20;
const MAX_MATCHES: usize = 100;
const MAX_VISITED: usize = 5000;
const SKIP: [&str; 1] = [".git"];

pub fn list(root: &Root, path: &str, depth: u32, cancel: &Cancel) -> Result<String, String> {
    let dir = root.resolve(path)?;
    if !dir.is_dir() {
        return Err(format!("{path} is not a folder."));
    }
    let mut out = Vec::new();
    let mut truncated = false;
    walk(&dir, depth, cancel, &mut |entry, is_dir| {
        if out.len() >= MAX_ENTRIES {
            truncated = true;
            return false;
        }
        let shown = root.display(entry);
        let link = entry
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink());
        out.push(match (is_dir, link) {
            (_, true) => format!("{shown}@"),
            (true, _) => format!("{shown}/"),
            _ => shown,
        });
        true
    });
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

/// Visits entries in name order, depth-first, `depth` levels deep. `visit` returns false to
/// stop.
fn walk(
    dir: &Path,
    depth: u32,
    cancel: &Cancel,
    visit: &mut dyn FnMut(&Path, bool) -> bool,
) -> bool {
    if cancel.stop().is_some() {
        return false;
    }
    let Ok(read) = fs::read_dir(dir) else {
        return true;
    };
    let mut entries = Vec::new();
    for entry in read {
        if cancel.stop().is_some() {
            return false;
        }
        if let Ok(entry) = entry {
            entries.push(entry.path());
        }
    }
    entries.sort();
    for entry in entries {
        if cancel.stop().is_some() {
            return false;
        }
        let name = entry.file_name().unwrap_or_default().to_string_lossy();
        if SKIP.contains(&name.as_ref()) {
            continue;
        }
        // `symlink_metadata`: a symlinked folder is listed, never entered.
        let is_dir = entry.symlink_metadata().is_ok_and(|m| m.is_dir());
        if !visit(&entry, is_dir) {
            return false;
        }
        if is_dir && depth > 1 && !walk(&entry, depth - 1, cancel, visit) {
            return false;
        }
    }
    true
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

pub fn search(root: &Root, query: &str, path: &str, cancel: &Cancel) -> Result<String, String> {
    let base = root.resolve(path)?;
    let mut matches = Vec::new();
    let mut visited = 0;
    let mut scan = |file: &Path| {
        if cancel.stop().is_some() {
            return false;
        }
        visited += 1;
        let rel = root.display(file);
        if let Ok(text) = text_of(root, &rel, cancel) {
            for (n, line) in text.lines().enumerate() {
                if cancel.stop().is_some() {
                    return false;
                }
                if line.contains(query) {
                    let line: String = line.chars().take(300).collect();
                    matches.push(format!("{rel}:{}: {line}", n + 1));
                    if matches.len() >= MAX_MATCHES {
                        return false;
                    }
                }
            }
        }
        visited < MAX_VISITED
    };
    if base.is_file() {
        scan(&base);
    } else {
        walk(&base, 32, cancel, &mut |entry, is_dir| {
            is_dir || !entry.is_file() || scan(entry)
        });
    }
    cancel.check()?;
    let mut out = matches.join("\n");
    if matches.len() >= MAX_MATCHES {
        out.push_str(&format!(
            "\n[stopped at {MAX_MATCHES} matches; narrow the search]"
        ));
    } else if visited >= MAX_VISITED {
        out.push_str(&format!(
            "\n[stopped after {MAX_VISITED} files; search a subfolder]"
        ));
    }
    if matches.is_empty() {
        return Ok(format!("No matches for {query:?} in {path}."));
    }
    Ok(bounded(&out))
}
