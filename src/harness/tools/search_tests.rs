//! `search_text` and `list_files` through the same path a model call takes (schema parse, then
//! the read-only executor): repository exclusions, exhaustive versus incomplete results, the
//! precise options, confinement and cancellation.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::paths::Root;
use super::{Invocation, parse, search};
use crate::harness::execute::read_only;
use crate::harness::provider::Cancel;

fn repo(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("foyer-search-{name}-{}", std::process::id()));
    fs::remove_dir_all(&d).ok();
    for (path, text) in [
        (".git/HEAD", "ref: refs/heads/main\nneedle in git\n"),
        (".git/info/exclude", "local.txt\n"),
        (".gitignore", "/target/\nnode_modules/\n*.log\n"),
        (".github/ci.yml", "needle: hidden files are searched\n"),
        ("src/lib.rs", "fn needle() {}\n// Needle\n"),
        ("src/gen/.gitignore", "out.rs\n"),
        ("src/gen/out.rs", "needle generated\n"),
        ("vendor/.ignore", "big/\n"),
        ("vendor/big/x.rs", "needle vendored\n"),
        ("target/debug/a.rs", "needle built\n"),
        ("node_modules/m/index.js", "needle dependency\n"),
        ("run.log", "needle log\n"),
        ("local.txt", "needle local\n"),
    ] {
        let file = d.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    d
}

fn call(root: &Root, tool: &str, input: Value) -> Result<String, String> {
    read_only(root, &parse(tool, &input)?, &Cancel::default())
}

fn matched_files(result: &str) -> Vec<&str> {
    result
        .lines()
        .filter(|l| !l.starts_with('['))
        .map(|l| l.split(':').next().unwrap())
        .collect()
}

#[test]
fn search_and_list_follow_repository_exclusions() {
    let root = Root::new(&repo("exclude")).unwrap();
    let found = call(&root, "search_text", json!({"query": "needle"})).unwrap();
    assert_eq!(
        matched_files(&found),
        [".github/ci.yml", "src/lib.rs"],
        "{found}"
    );
    assert!(
        found.ends_with("[complete: 2 matches in 2 files; 5 files searched]"),
        "{found}"
    );
    let listed = call(&root, "list_files", json!({"depth": 4})).unwrap();
    for hidden in [
        "target",
        "node_modules",
        "run.log",
        "local.txt",
        "out.rs",
        "big",
        ".git/",
    ] {
        assert!(!listed.contains(hidden), "{hidden} listed:\n{listed}");
    }
    assert!(
        listed.contains(".github/ci.yml") && listed.contains("src/gen/"),
        "{listed}"
    );
    // A path named explicitly is searched even when the repository excludes it.
    let built = call(
        &root,
        "search_text",
        json!({"query": "needle", "path": "target"}),
    )
    .unwrap();
    assert!(
        built.starts_with("target/debug/a.rs:1: needle built\n"),
        "{built}"
    );
}

#[test]
fn precise_options_select_lines_exactly() {
    let dir = repo("precise");
    fs::write(dir.join("src/crlf.txt"), "one\r\nTwo needle\r\nthree\n").unwrap();
    fs::write(dir.join("src/span.txt"), "a\nb\n").unwrap();
    let root = Root::new(&dir).unwrap();
    let search = |input: Value| call(&root, "search_text", input).unwrap();
    let crlf = search(json!({"query": "needle$", "regex": true, "path": "src"}));
    assert!(crlf.starts_with("src/crlf.txt:2: Two needle\n"), "{crlf}");
    let folded = search(json!({"query": "NEEDLE", "ignore_case": true, "glob": "*.rs"}));
    assert_eq!(
        folded,
        "src/lib.rs:1: fn needle() {}\nsrc/lib.rs:2: // Needle\n\
         [complete: 2 matches in 1 file; 1 file searched]"
    );
    let excluded = search(json!({"query": "needle", "glob": "!*.yml"}));
    assert_eq!(
        matched_files(&excluded),
        ["src/crlf.txt", "src/lib.rs"],
        "{excluded}"
    );
    // A pattern that could only match across a newline matches no line.
    assert!(search(json!({"query": "a\\nb", "regex": true})).starts_with("No matches"));
    assert!(search(json!({"query": "a.b", "path": "src/span.txt"})).starts_with("No matches"));
    assert!(call(&root, "search_text", json!({"query": "(", "regex": true})).is_err());
    assert!(call(&root, "search_text", json!({"query": "x", "glob": "a[b"})).is_err());
    assert!(parse("search_text", &json!({"query": "x", "regex": "yes"})).is_err());
    assert!(
        call(
            &root,
            "search_text",
            json!({"query": "x", "path": "missing"})
        )
        .is_err()
    );
}

#[test]
fn results_say_whether_the_search_was_exhaustive() {
    let dir = repo("complete");
    let lines = |n: usize, width: usize| -> String {
        (1..=n)
            .map(|i| format!("hit {i} {}\n", "x".repeat(width)))
            .collect()
    };
    fs::write(dir.join("src/exact.txt"), lines(100, 0)).unwrap();
    let root = Root::new(&dir).unwrap();
    let exact = call(&root, "search_text", json!({"query": "hit", "path": "src"})).unwrap();
    assert!(
        exact.ends_with("[complete: 100 matches in 1 file; 3 files searched]"),
        "{exact}"
    );
    fs::write(dir.join("src/more.txt"), "hit 101\n").unwrap();
    let over = call(&root, "search_text", json!({"query": "hit", "path": "src"})).unwrap();
    assert!(
        over.contains("[incomplete: 100 matches in 1 file;"),
        "{over}"
    );
    assert!(over.ends_with("stopped at 100 matches; narrow the query, path or glob]"));
    fs::write(dir.join("src/wide.txt"), lines(90, 400)).unwrap();
    let wide = call(
        &root,
        "search_text",
        json!({"query": "hit", "glob": "wide.txt"}),
    )
    .unwrap();
    assert!(wide.len() <= super::RESULT_LIMIT, "{}", wide.len());
    assert!(
        wide.ends_with("result limit; narrow the query, path or glob]"),
        "{wide}"
    );
    let big = format!("needle\n{}", "y".repeat(super::files::MAX_FILE as usize));
    fs::write(dir.join("src/huge.txt"), big).unwrap();
    let skipped = call(
        &root,
        "search_text",
        json!({"query": "needle", "path": "src"}),
    )
    .unwrap();
    assert!(
        skipped.contains("[incomplete: 1 match in 1 file;"),
        "{skipped}"
    );
    assert!(skipped.ends_with("1 file over 1048576 bytes not searched (src/huge.txt)]"));
}

#[test]
fn search_counts_only_what_it_reads_and_stops_when_cancelled() {
    let dir = repo("stats");
    let root = Root::new(&dir).unwrap();
    let options = search::Options::default();
    let (_, stats) = search::run(&root, "needle", ".", &options, &Cancel::default()).unwrap();
    // .gitignore, .github/ci.yml, src/lib.rs, src/gen/.gitignore, vendor/.ignore
    assert_eq!((stats.files, stats.matches, stats.complete), (5, 2, true));
    assert_eq!(
        stats.bytes,
        dir_bytes(
            &dir,
            &[
                ".gitignore",
                ".github/ci.yml",
                "src/lib.rs",
                "src/gen/.gitignore",
                "vendor/.ignore"
            ]
        )
    );
    let cancel = Cancel::default();
    cancel.request();
    assert_eq!(
        search::run(&root, "needle", ".", &options, &cancel).unwrap_err(),
        "Stopped."
    );
}

fn dir_bytes(dir: &Path, files: &[&str]) -> u64 {
    files
        .iter()
        .map(|f| fs::metadata(dir.join(f)).unwrap().len())
        .sum()
}

#[cfg(unix)]
#[test]
fn search_never_follows_a_symlink() {
    let dir = repo("links");
    let outside = repo("links-outside");
    std::os::unix::fs::symlink(&outside, dir.join("out")).unwrap();
    std::os::unix::fs::symlink(outside.join("src/lib.rs"), dir.join("leak.rs")).unwrap();
    std::os::unix::fs::symlink(dir.join("src/lib.rs"), dir.join("alias.rs")).unwrap();
    let root = Root::new(&dir).unwrap();
    let found = call(&root, "search_text", json!({"query": "needle"})).unwrap();
    assert_eq!(
        matched_files(&found),
        [".github/ci.yml", "src/lib.rs"],
        "{found}"
    );
    for escape in ["out", "leak.rs", "../x"] {
        assert!(
            call(
                &root,
                "search_text",
                json!({"query": "needle", "path": escape})
            )
            .is_err()
        );
    }
    assert_eq!(
        parse("search_text", &json!({"query": "q"})).unwrap(),
        Invocation::SearchText {
            query: "q".into(),
            path: ".".into(),
            options: search::Options::default(),
        }
    );
}
