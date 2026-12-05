//! Portable conformance tests for contextual `search_text` (cut 005.3.3), run on macOS,
//! Windows and Linux: `/` paths and line references on context lines, CRLF files, merged
//! excerpts, `max_matches`, a long line that keeps its match, and the parallel window.

use std::fs;
use std::path::PathBuf;

use crate::harness::provider::Cancel;
use crate::ordered::Window;
use crate::paths::Root;
use crate::search::{Options, search};

fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("foyer-ctx-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let long = format!("{}needle_key{}\r\n", "a".repeat(3000), "b".repeat(3000));
    for (path, text) in [
        (
            "src/deep/a.rs".to_string(),
            "one\r\ntwo needle\r\nthree\r\nfour\r\nfive needle\r\n".to_string(),
        ),
        ("src/deep/b.rs".to_string(), "needle\n".to_string()),
        ("src/long.txt".to_string(), long),
    ] {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    dir
}

fn find(root: &Root, query: &str, path: &str, context_lines: usize, max_matches: usize) -> String {
    let options = Options {
        context_lines,
        max_matches,
        ..Options::default()
    };
    search(root, query, path, &options, &Cancel::default()).unwrap()
}

#[test]
fn context_lines_keep_slashes_and_references_and_merge() {
    let root = Root::new(&repo("merge")).unwrap();
    assert_eq!(
        find(&root, "needle", "src", 1, 100)
            .lines()
            .take(7)
            .collect::<Vec<_>>(),
        [
            "src/deep/a.rs-1- one",
            "src/deep/a.rs:2: two needle",
            "src/deep/a.rs-3- three",
            "src/deep/a.rs-4- four",
            "src/deep/a.rs:5: five needle",
            "--",
            "src/deep/b.rs:1: needle",
        ]
    );
    if cfg!(windows) {
        let nested = find(&root, "needle", "src\\deep", 1, 100);
        assert!(nested.starts_with("src/deep/a.rs-1- one\n"), "{nested}");
    }
    // Without context, the result is what it was before this cut.
    assert_eq!(
        find(&root, "needle", "src/deep", 0, 100),
        "src/deep/a.rs:2: two needle\nsrc/deep/a.rs:5: five needle\nsrc/deep/b.rs:1: needle\n\
         [complete: 3 matches in 2 files; 2 files searched]"
    );
}

#[test]
fn max_matches_stops_and_says_so() {
    let root = Root::new(&repo("max")).unwrap();
    let one = find(&root, "needle", "src/deep", 2, 1);
    assert!(
        one.starts_with("src/deep/a.rs-1- one\nsrc/deep/a.rs:2: two needle\n"),
        "{one}"
    );
    assert!(!one.contains(":5:") && !one.contains("-5-"), "{one}");
    assert!(
        one.ends_with("stopped at max_matches (1); raise it or narrow the query, path or glob]"),
        "{one}"
    );
}

#[test]
fn a_long_line_keeps_its_match() {
    let root = Root::new(&repo("long")).unwrap();
    let found = find(&root, "needle_key", "src/long.txt", 0, 100);
    let line = found.lines().next().unwrap();
    assert!(
        line.starts_with("src/long.txt:1: …a") && line.ends_with("b…"),
        "{line}"
    );
    assert!(
        line.contains("needle_key") && !line.contains('\r'),
        "{line}"
    );
}

#[test]
fn contextual_searches_in_parallel_match_serial() {
    let root = Root::new(&repo("parallel")).unwrap();
    let cancel = Cancel::default();
    let inputs: Vec<(usize, usize)> = (0..8).map(|i| (i % 3, 1 + i % 4)).collect();
    let run = |(context_lines, max_matches): (usize, usize)| {
        let options = Options {
            context_lines,
            max_matches,
            ..Options::default()
        };
        search(&root, "needle", ".", &options, &cancel)
    };
    let serial: Vec<_> = inputs.iter().map(|i| run(*i)).collect();
    let mut parallel = Vec::new();
    std::thread::scope(|s| {
        let mut window = Window::new(s, 8);
        for input in &inputs {
            window
                .make_room(|r| {
                    parallel.push(r);
                    Ok::<(), ()>(())
                })
                .unwrap();
            let run = &run;
            window.submit(move || run(*input));
        }
        while let Some(r) = window.next() {
            parallel.push(r);
        }
    });
    assert_eq!(parallel, serial);
}
