//! `search_text`: a bounded search of the project's text files, built on ripgrep's crates.
//! [`super::files::walker`] (the `ignore` walker) yields only the files the repository does
//! not exclude, in name order, without following symlinks; each file is read once and the
//! `regex` matcher runs over its bytes (a literal query is escaped, so it takes the same
//! memchr/Teddy literal paths ripgrep does). Lines are only located around a match.
//!
//! Every result ends with one status line saying whether the search was exhaustive
//! (`[complete: …]`) or why it was not (`[incomplete: …]`): the match, file, byte or result
//! size limit, files too large to search, folders past the depth limit, or entries that could
//! not be read (including a file replaced by a symlink after it was walked: see [`walked`]).

use std::path::Path;

use ignore::DirEntry;
use ignore::overrides::{Override, OverrideBuilder};
use regex::bytes::{Regex, RegexBuilder};

use crate::harness::provider::Cancel;

use super::RESULT_LIMIT;
use super::files::{MAX_FILE, walker};
use super::paths::Root;
use super::walked::{self, Skipped};

const MAX_MATCHES: usize = 100;
/// Files read in one search.
const MAX_FILES: usize = 5000;
/// Bytes read in one search.
const MAX_BYTES: u64 = 64 << 20;
const MAX_DEPTH: usize = 32;
const LINE_CHARS: usize = 300;
/// Room kept for the status line.
const BODY_LIMIT: usize = RESULT_LIMIT - 1024;

/// How `search_text` matches, beyond the query and path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub ignore_case: bool,
    /// The query is a regular expression (Rust `regex` syntax), not a literal.
    pub regex: bool,
    /// A gitignore-style glob, relative to the searched path, that limits the files searched.
    pub glob: Option<String>,
}

/// What a search did, for tests and the retrieval benchmark.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Entries the walker yielded (excluded paths are never yielded).
    pub entries: usize,
    /// Files opened and read.
    pub files: usize,
    pub bytes: u64,
    pub matches: usize,
    pub result_bytes: usize,
    pub complete: bool,
}

pub fn search(
    root: &Root,
    query: &str,
    path: &str,
    options: &Options,
    cancel: &Cancel,
) -> Result<String, String> {
    run(root, query, path, options, cancel).map(|(text, _)| text)
}

/// [`search`], with what it did.
pub fn run(
    root: &Root,
    query: &str,
    path: &str,
    options: &Options,
    cancel: &Cancel,
) -> Result<(String, Stats), String> {
    let base = root.resolve(path)?;
    if base.symlink_metadata().is_err() {
        return Err(format!("{path} does not exist."));
    }
    let matcher = matcher(query, options)?;
    let only = match &options.glob {
        Some(glob) => Some(overrides(&base, glob)?),
        None => None,
    };
    let mut scan = Scan::new(root, &matcher);
    for entry in walker(&base, MAX_DEPTH, only).build() {
        cancel.check()?;
        let go_on = match entry {
            Ok(entry) => scan.entry(&entry, cancel)?,
            Err(error) => {
                // A malformed ignore file still leaves its folder searched; I/O errors do not.
                scan.unreadable += usize::from(error.is_io());
                true
            }
        };
        if !go_on {
            break;
        }
    }
    cancel.check()?;
    Ok(scan.finish(query, path))
}

fn matcher(query: &str, options: &Options) -> Result<Regex, String> {
    let pattern = if options.regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(options.ignore_case)
        .multi_line(true)
        .crlf(true)
        .size_limit(1 << 20)
        .dfa_size_limit(4 << 20)
        .build()
        .map_err(|e| format!("search_text: `query` is not a usable regular expression: {e}"))
}

fn overrides(base: &Path, glob: &str) -> Result<Override, String> {
    let dir = if base.is_dir() {
        base
    } else {
        base.parent().unwrap_or(base)
    };
    let invalid = |e: ignore::Error| format!("search_text: `glob` is not valid: {e}");
    let mut builder = OverrideBuilder::new(dir);
    builder.add(glob).map_err(invalid)?;
    builder.build().map_err(invalid)
}

struct Scan<'a> {
    root: &'a Root,
    matcher: &'a Regex,
    out: String,
    stats: Stats,
    /// Why the search stopped before the walk ended.
    stop: Option<String>,
    large: Skipped,
    /// Non-empty folders at [`MAX_DEPTH`], whose contents were not walked.
    deep: Skipped,
    unreadable: usize,
    binary: usize,
    files_with_matches: usize,
}

impl<'a> Scan<'a> {
    fn new(root: &'a Root, matcher: &'a Regex) -> Self {
        Self {
            root,
            matcher,
            out: String::new(),
            stats: Stats::default(),
            stop: None,
            large: Skipped::default(),
            deep: Skipped::default(),
            unreadable: 0,
            binary: 0,
            files_with_matches: 0,
        }
    }

    /// Searches one walked entry; false once a limit stops the search.
    fn entry(&mut self, entry: &DirEntry, cancel: &Cancel) -> Result<bool, String> {
        self.stats.entries += 1;
        let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
        if is_dir && entry.depth() == MAX_DEPTH && walked::has_entries(entry.path()) {
            self.deep.push(self.root.display(entry.path()));
        }
        // The entry's own type: a symlink, even to a file inside the project, is not followed.
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            return Ok(true);
        }
        let shown = self.root.display(entry.path());
        let Ok(meta) = entry.metadata() else {
            self.unreadable += 1;
            return Ok(true);
        };
        if meta.len() > MAX_FILE {
            self.large.push(shown);
            return Ok(true);
        }
        if self.stats.files == MAX_FILES {
            self.stop = Some(format!(
                "stopped at the {MAX_FILES}-file limit; search a subfolder or add a glob"
            ));
            return Ok(false);
        }
        if self.stats.bytes + meta.len() > MAX_BYTES {
            self.stop = Some(format!(
                "stopped at the {MAX_BYTES}-byte read limit; search a subfolder or add a glob"
            ));
            return Ok(false);
        }
        let Some(bytes) = walked::read(entry.path(), &meta, MAX_FILE) else {
            self.unreadable += 1;
            return Ok(true);
        };
        cancel.check()?;
        self.stats.files += 1;
        self.stats.bytes += bytes.len() as u64;
        if bytes.len() as u64 > MAX_FILE {
            // It grew after it was listed.
            self.large.push(shown);
            return Ok(true);
        }
        if memchr::memchr(0, &bytes).is_some() {
            self.binary += 1;
            return Ok(true);
        }
        Ok(self.lines(&shown, &bytes))
    }

    /// Records each line of `bytes` the matcher matches on its own; false at a limit.
    fn lines(&mut self, shown: &str, bytes: &[u8]) -> bool {
        let mut at = 0;
        // Line number of the line that starts at `counted`.
        let (mut number, mut counted) = (1, 0);
        let mut found = false;
        while at < bytes.len() {
            let Some(hit) = self.matcher.find_at(bytes, at) else {
                break;
            };
            let start = memchr::memrchr(b'\n', &bytes[..hit.start()]).map_or(0, |i| i + 1);
            if start == bytes.len() {
                // An empty match after the final newline: not a line.
                break;
            }
            let end = memchr::memchr(b'\n', &bytes[hit.start()..])
                .map_or(bytes.len(), |i| hit.start() + i);
            let line = &bytes[start..end];
            // A match that runs past the line (a pattern that can match a newline) counts
            // only if the line matches by itself.
            if hit.end() <= end || self.matcher.is_match(line) {
                number += memchr::memchr_iter(b'\n', &bytes[counted..start]).count();
                counted = start;
                if !self.record(shown, number, line) {
                    self.files_with_matches += usize::from(found);
                    return false;
                }
                found = true;
            }
            at = end + 1;
        }
        self.files_with_matches += usize::from(found);
        true
    }

    fn record(&mut self, shown: &str, number: usize, line: &[u8]) -> bool {
        if self.stats.matches == MAX_MATCHES {
            self.stop = Some(format!(
                "stopped at {MAX_MATCHES} matches; narrow the query, path or glob"
            ));
            return false;
        }
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        // 300 characters never take more than 1200 bytes.
        let head = &line[..line.len().min(LINE_CHARS * 4)];
        let text: String = String::from_utf8_lossy(head)
            .chars()
            .take(LINE_CHARS)
            .collect();
        let entry = format!("{shown}:{number}: {text}\n");
        if self.out.len() + entry.len() > BODY_LIMIT {
            self.stop = Some(format!(
                "stopped at the {RESULT_LIMIT}-byte result limit; narrow the query, path or glob"
            ));
            return false;
        }
        self.out.push_str(&entry);
        self.stats.matches += 1;
        true
    }

    fn finish(mut self, query: &str, path: &str) -> (String, Stats) {
        let (status, complete) = self.status();
        let mut text = if self.stats.matches == 0 {
            format!("No matches for {query:?} in {path}.\n")
        } else {
            std::mem::take(&mut self.out)
        };
        text.push_str(&status);
        self.stats.complete = complete;
        self.stats.result_bytes = text.len();
        (text, self.stats)
    }

    /// The status line, and whether the search was exhaustive.
    fn status(&self) -> (String, bool) {
        let found = format!(
            "{} in {}",
            count(self.stats.matches, "match", "matches"),
            count(self.files_with_matches, "file", "files")
        );
        let searched = count(self.stats.files - self.binary, "file", "files");
        let binary = match self.binary {
            0 => String::new(),
            n => format!("; {} skipped", count(n, "binary file", "binary files")),
        };
        let mut gaps: Vec<String> = self.stop.iter().cloned().collect();
        let too_large = format!("over {MAX_FILE} bytes not searched");
        gaps.extend(self.large.describe("file", "files", &too_large));
        let too_deep = format!("past the {MAX_DEPTH}-level depth limit not searched");
        gaps.extend(self.deep.describe("folder", "folders", &too_deep));
        if self.unreadable > 0 {
            gaps.push(format!(
                "{} could not be read",
                count(self.unreadable, "entry", "entries")
            ));
        }
        if gaps.is_empty() {
            (
                format!("[complete: {found}; {searched} searched{binary}]"),
                true,
            )
        } else {
            let gaps = gaps.join("; ");
            (
                format!("[incomplete: {found}; {searched} searched{binary}; {gaps}]"),
                false,
            )
        }
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
