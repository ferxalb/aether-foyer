//! What the pre-005.3.1 `search_text` read, replayed: it has no counters of its own. The
//! replay follows that algorithm step for step: a name-ordered, depth-first walk 32 levels
//! deep that skips only `.git` and never enters a symlinked folder; every file it meets
//! counts toward the 5,000-file limit and is read whole when it is at most 1 MiB; the search
//! stops at 100 matching lines. On Linux the report's `os_read_bytes` checks the replay
//! against the process's own read counter.

use std::fs;
use std::path::Path;

use crate::paths::Root;
use crate::report::Io;

const MAX_FILE: u64 = 1 << 20;
const MAX_MATCHES: usize = 100;
const MAX_VISITED: usize = 5000;

#[derive(Default)]
struct Replay<'a> {
    query: &'a str,
    entries: usize,
    visited: usize,
    files: usize,
    bytes: u64,
    matches: usize,
}

pub fn replay(root: &Root, query: &str, path: &str) -> Io {
    let base = root.resolve(path).expect("path");
    let mut r = Replay {
        query,
        ..Replay::default()
    };
    if base.is_file() {
        r.scan(&base);
    } else {
        r.walk(&base, 32);
    }
    Io {
        entries: r.entries,
        files: r.files,
        bytes: r.bytes,
        method: "replay of the baseline algorithm",
    }
}

impl Replay<'_> {
    fn walk(&mut self, dir: &Path, depth: u32) -> bool {
        let Ok(read) = fs::read_dir(dir) else {
            return true;
        };
        let mut entries: Vec<_> = read.flatten().map(|e| e.path()).collect();
        entries.sort();
        for entry in entries {
            if entry.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            self.entries += 1;
            let is_dir = entry.symlink_metadata().is_ok_and(|m| m.is_dir());
            if !is_dir && entry.is_file() && !self.scan(&entry) {
                return false;
            }
            if is_dir && depth > 1 && !self.walk(&entry, depth - 1) {
                return false;
            }
        }
        true
    }

    /// One file, as the old `scan` closure handled it; false stops the search.
    fn scan(&mut self, file: &Path) -> bool {
        self.visited += 1;
        let len = fs::metadata(file).map_or(u64::MAX, |m| m.len());
        if len <= MAX_FILE {
            self.files += 1;
            self.bytes += len;
            let bytes = fs::read(file).unwrap_or_default();
            if !bytes.contains(&0)
                && let Ok(text) = String::from_utf8(bytes)
            {
                for line in text.lines() {
                    if line.contains(self.query) {
                        self.matches += 1;
                        if self.matches >= MAX_MATCHES {
                            return false;
                        }
                    }
                }
            }
        }
        self.visited < MAX_VISITED
    }
}
