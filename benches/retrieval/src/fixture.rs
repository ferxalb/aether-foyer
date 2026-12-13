//! The benchmark repository. Deterministic: every run regenerates the same contents in
//! memory (for the ground truth) and writes them only once, so the baseline and the candidate
//! search the very same files on disk.
//!
//! Layout, in the name order every walker uses: `.git` (object blobs), `.gitignore`,
//! `app.min.js` (excluded), `assets` (binary), `docs`, `node_modules` (excluded, 2,000 files
//! that mention the symbol), `src` (300 source files: the relevant code), `target` (excluded,
//! 4,000 generated sources and four blobs over 1 MiB), `tests` (30 tracked files after it).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const SYMBOL: &str = "resolve_handle";
pub const COMMON: &str = "pub fn";
pub const ABSENT: &str = "zq_absent_symbol_qz";
/// Only in `tests/`, which sorts after the excluded `target/`: a walk that spends its file
/// budget on excluded files never reaches it.
pub const TAIL: &str = "late_bound_marker";
/// A source module that contains the symbol, for the scoped search.
pub const SCOPE: &str = "src/module_9";

pub struct File {
    /// Relative, `/`-separated.
    pub path: String,
    pub bytes: Vec<u8>,
    /// Excluded by the repository (.git, .gitignore rules) or binary: never relevant.
    pub excluded: bool,
}

pub struct Repo {
    pub root: PathBuf,
    pub files: Vec<File>,
}

impl Repo {
    /// Every `(path, line)` of a non-excluded text file under `scope` with a line containing
    /// `query`: what an ideal search returns.
    pub fn truth(&self, query: &str, scope: &str) -> Vec<(String, usize)> {
        let prefix = if scope == "." {
            String::new()
        } else {
            format!("{scope}/")
        };
        let mut out = Vec::new();
        for file in self
            .files
            .iter()
            .filter(|f| !f.excluded && f.path.starts_with(&prefix))
        {
            let text = String::from_utf8_lossy(&file.bytes);
            for (n, line) in text.lines().enumerate() {
                if line.contains(query) {
                    out.push((file.path.clone(), n + 1));
                }
            }
        }
        out
    }

    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes.len() as u64).sum()
    }
}

/// The fixture under `dir/repo`, written on first use.
pub fn ensure(dir: &Path) -> io::Result<Repo> {
    let root = dir.join("repo");
    let files = generate();
    let done = dir.join("written-2");
    if !done.exists() {
        let _ = fs::remove_dir_all(&root);
        for file in &files {
            let path = root.join(&file.path);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, &file.bytes)?;
        }
        fs::write(done, "")?;
    }
    Ok(Repo { root, files })
}

/// A small deterministic generator (64-bit LCG).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn generate() -> Vec<File> {
    let mut rng = Lcg(5_003_001);
    let mut files = Vec::new();
    let mut add = |path: String, bytes: Vec<u8>, excluded: bool| {
        files.push(File {
            path,
            bytes,
            excluded,
        })
    };
    for i in 0..300 {
        let blob = (0..8192).map(|_| rng.next() as u8).collect();
        add(format!(".git/objects/{:02x}/obj_{i}", i % 64), blob, true);
    }
    add(".git/HEAD".into(), b"ref: refs/heads/main\n".to_vec(), true);
    let ignore = "/target/\nnode_modules/\n*.min.js\n";
    add(".gitignore".into(), ignore.into(), false);
    let minified = format!(
        "var a=1;{}",
        "function x(){return resolve_handle(a)};".repeat(10_000)
    );
    add("app.min.js".into(), minified.into_bytes(), true);
    for i in 0..5 {
        let mut png = vec![0x89, b'P', b'N', b'G', 0, 0];
        png.extend((0..65_536).map(|_| rng.next() as u8));
        add(format!("assets/icon_{i}.png"), png, true);
    }
    for i in 0..20 {
        let mention = if i == 3 {
            "Call `resolve_handle` before use.\n"
        } else {
            ""
        };
        let text = format!(
            "# Guide {i}\n\n{}{mention}",
            "Prose about the project.\n".repeat(40)
        );
        add(format!("docs/guide_{i}.md"), text.into_bytes(), false);
    }
    for p in 0..40 {
        for f in 0..50 {
            add(
                format!("node_modules/pkg_{p}/lib/file_{f}.js"),
                js(&mut rng),
                true,
            );
        }
    }
    for m in 0..20 {
        for f in 0..15 {
            let symbol = (m * 15 + f) % 37 == 0 || m == 9 && f == 4;
            let text = rust(&mut rng, &format!("{m}_{f}"), symbol, 60);
            add(format!("src/module_{m}/file_{f}.rs"), text, false);
        }
    }
    for i in 0..4000 {
        let text = rust(&mut rng, &format!("gen_{i}"), true, 40);
        add(format!("target/debug/deps/gen_{i}.rs"), text, true);
    }
    for i in 0..30 {
        let marker = if i % 3 == 0 {
            "    // late_bound_marker\n"
        } else {
            ""
        };
        let text = format!("#[test]\nfn case_{i}() {{\n{marker}    assert!(true);\n}}\n");
        add(format!("tests/case_{i}.rs"), text.into_bytes(), false);
    }
    for i in 0..4 {
        let blob = (0..(2 << 20)).map(|_| rng.next() as u8).collect();
        add(format!("target/debug/blob_{i}.bin"), blob, true);
    }
    files
}

fn rust(rng: &mut Lcg, name: &str, symbol: bool, functions: usize) -> Vec<u8> {
    let mut text = format!("//! Module {name}.\n\nuse std::collections::HashMap;\n\n");
    for k in 0..functions / 4 {
        let factor = rng.next() % 1000;
        text.push_str(&format!(
            "pub fn item_{name}_{k}(value: u64) -> u64 {{\n    value.wrapping_mul({factor})\n}}\n\n"
        ));
        if symbol && k == 3 {
            text.push_str("fn lookup(map: &HashMap<u64, u64>) -> u64 {\n");
            text.push_str("    let handle = resolve_handle(map);\n    handle\n}\n\n");
        }
    }
    text.into_bytes()
}

fn js(rng: &mut Lcg) -> Vec<u8> {
    let mut text = String::from("'use strict';\n");
    for k in 0..12 {
        let factor = rng.next() % 1000;
        text.push_str(&format!(
            "function f{k}(v) {{\n  return v * {factor};\n}}\n"
        ));
    }
    text.push_str("module.exports = (x) => resolve_handle(x);\n");
    text.into_bytes()
}
