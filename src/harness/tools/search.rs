//! `search_text`: a bounded search of the project's text files, built on ripgrep's crates.
//! [`super::files::walker`] (the `ignore` walker) yields only the files the repository does
//! not exclude, in name order, without following symlinks; each file is read once and the
//! `regex` matcher runs over its bytes (a literal query is escaped, so it takes the same
//! memchr/Teddy literal paths ripgrep does). Lines are only located around a match.
//!
//! `context_lines` adds lines around each match and `max_matches` lowers the match limit (cut
//! 005.3.3; `context.rs` merges the excerpts). A long line is shown around its match
//! (`excerpt.rs`).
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
use super::context::{self, GAP, Hit};
use super::files::{MAX_FILE, walker};
use super::paths::Root;
use super::walked::{self, Skipped};

/// The default and largest `max_matches`.
pub const MAX_MATCHES: usize = 100;
/// The largest `context_lines`.
pub const MAX_CONTEXT: usize = 10;
/// Files read in one search.
const MAX_FILES: usize = 5000;
/// Bytes read in one search.
const MAX_BYTES: u64 = 64 << 20;
const MAX_DEPTH: usize = 32;
/// Room kept for the status line.
const BODY_LIMIT: usize = RESULT_LIMIT - 1024;

/// How `search_text` matches and what it shows, beyond the query and path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub ignore_case: bool,
    /// The query is a regular expression (Rust `regex` syntax), not a literal.
    pub regex: bool,
    /// A gitignore-style glob, relative to the searched path, that limits the files searched.
    pub glob: Option<String>,
    /// Lines shown before and after each match, up to [`MAX_CONTEXT`].
    pub context_lines: usize,
    /// Matches shown before the search stops, from 1 to [`MAX_MATCHES`].
    pub max_matches: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ignore_case: false,
            regex: false,
            glob: None,
            context_lines: 0,
            max_matches: MAX_MATCHES,
        }
    }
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
    /// Context lines shown.
    pub context_lines: usize,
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
    let mut scan = Scan::new(root, &matcher, options);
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
    context: usize,
    max: usize,
    /// The last line shown from the file being searched; 0 before its first match.
    shown_to: usize,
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
    fn new(root: &'a Root, matcher: &'a Regex, options: &Options) -> Self {
        Self {
            root,
            matcher,
            context: options.context_lines.min(MAX_CONTEXT),
            max: options.max_matches.clamp(1, MAX_MATCHES),
            shown_to: 0,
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

    /// Shows the lines of `bytes` the matcher matches on its own, up to the match limit;
    /// false at a limit.
    fn lines(&mut self, shown: &str, bytes: &[u8]) -> bool {
        let room = self.max - self.stats.matches;
        // One more than fits: it decides whether the limit stopped the search.
        let hits = self.hits(bytes, room + 1);
        let shown_before = self.stats.matches;
        let go_on = self.show(shown, bytes, &hits, hits.len().min(room));
        self.files_with_matches += usize::from(self.stats.matches > shown_before);
        if go_on && hits.len() > room {
            self.stop = Some(if self.max == MAX_MATCHES {
                format!("stopped at {MAX_MATCHES} matches; narrow the query, path or glob")
            } else {
                format!(
                    "stopped at max_matches ({}); raise it or narrow the query, path or glob",
                    self.max
                )
            });
            return false;
        }
        go_on
    }

    /// Up to `limit` lines the matcher matches on their own, in order.
    fn hits(&self, bytes: &[u8], limit: usize) -> Vec<Hit> {
        let mut hits = Vec::new();
        let mut at = 0;
        // Line number of the line that starts at `counted`.
        let (mut number, mut counted) = (1, 0);
        while at < bytes.len() && hits.len() < limit {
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
            // A match that runs past the line (a pattern that can match a newline) counts
            // only if the line matches by itself; the line's own match is the one shown.
            let found = if hit.end() <= end {
                Some(hit.start() - start..hit.end() - start)
            } else {
                self.matcher.find(&bytes[start..end]).map(|m| m.range())
            };
            if let Some(found) = found {
                number += memchr::memchr_iter(b'\n', &bytes[counted..start]).count();
                counted = start;
                hits.push(Hit {
                    number,
                    line: start..end,
                    at: found,
                });
            }
            at = end + 1;
        }
        hits
    }

    /// Adds the first `admitted` hits with their context, each whole or not at all; false
    /// at the result size limit.
    fn show(&mut self, shown: &str, bytes: &[u8], hits: &[Hit], admitted: usize) -> bool {
        self.shown_to = 0;
        for i in 0..admitted {
            let unit = context::unit(shown, bytes, hits, i, self.context, self.shown_to);
            // With context, `--` separates excerpts that are not contiguous, files included.
            let gap = self.context > 0
                && !self.out.is_empty()
                && (self.shown_to == 0 || unit.first > self.shown_to + 1);
            let gap = if gap { GAP } else { "" };
            if self.out.len() + gap.len() + unit.text.len() > BODY_LIMIT {
                self.stop = Some(format!(
                    "stopped at the {RESULT_LIMIT}-byte result limit; narrow the query, path or glob"
                ));
                return false;
            }
            self.out.push_str(gap);
            self.out.push_str(&unit.text);
            self.shown_to = unit.last;
            self.stats.matches += 1;
            self.stats.context_lines += unit.context;
        }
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
