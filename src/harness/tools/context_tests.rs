//! Contextual `search_text` (cut 005.3.3) through the path a model call takes (schema parse,
//! then the read-only executor): calls without the new inputs are unchanged, excerpts merge
//! and keep their line references, `max_matches` is reported, long lines keep their match,
//! and confinement, cancellation and parallel execution behave as before.

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::ordered::Window;
use super::paths::Root;
use super::{RESULT_LIMIT, parse, search};
use crate::harness::execute::read_only;
use crate::harness::provider::Cancel;

const CODE: &str = "use std::io;\n\nfn helper() -> u8 {\n    1\n}\n\nfn main() {\n    \
                    let a = target(1);\n    let b = target(2);\n    a + b\n}\n\n// one\n// two\n\
                    // three\nfn last() {\n    target(3)\n}\n";

fn repo(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("foyer-context-{name}-{}", std::process::id()));
    fs::remove_dir_all(&d).ok();
    let long = format!("{}target_key = 1{}\n", "x".repeat(2000), "y".repeat(2000));
    for (path, text) in [
        (".git/HEAD", "ref: refs/heads/main\n".to_string()),
        (".gitignore", "/out/\n".to_string()),
        ("src/main.rs", CODE.to_string()),
        ("src/other.rs", "// target\n".to_string()),
        ("src/crlf.txt", "a\r\nb target\r\nc\r\n".to_string()),
        ("data/long.txt", long),
        ("out/gen.rs", "target\n".to_string()),
    ] {
        let file = d.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    d
}

fn call(root: &Root, input: Value) -> Result<String, String> {
    read_only(root, &parse("search_text", &input)?, &Cancel::default())
}

#[test]
fn calls_without_the_new_inputs_are_unchanged() {
    let root = Root::new(&repo("compat")).unwrap();
    let plain = call(&root, json!({"query": "target", "path": "src"})).unwrap();
    assert_eq!(
        plain,
        "src/crlf.txt:2: b target\nsrc/main.rs:8:     let a = target(1);\n\
         src/main.rs:9:     let b = target(2);\nsrc/main.rs:17:     target(3)\n\
         src/other.rs:1: // target\n[complete: 5 matches in 3 files; 3 files searched]"
    );
    let explicit =
        json!({"query": "target", "path": "src", "context_lines": 0, "max_matches": 100});
    assert_eq!(call(&root, explicit).unwrap(), plain);
    assert_eq!(
        parse("search_text", &json!({"query": "q"})).unwrap(),
        parse(
            "search_text",
            &json!({"query": "q", "context_lines": 0, "max_matches": 100})
        )
        .unwrap()
    );
}

#[test]
fn excerpts_merge_keep_line_references_and_separate_files() {
    let root = Root::new(&repo("merge")).unwrap();
    let input = json!({"query": "target", "path": "src", "glob": "*.rs", "context_lines": 2});
    assert_eq!(
        call(&root, input).unwrap(),
        "src/main.rs-6- \nsrc/main.rs-7- fn main() {\nsrc/main.rs:8:     let a = target(1);\n\
         src/main.rs:9:     let b = target(2);\nsrc/main.rs-10-     a + b\n\
         src/main.rs-11- }\n--\nsrc/main.rs-15- // three\nsrc/main.rs-16- fn last() {\n\
         src/main.rs:17:     target(3)\nsrc/main.rs-18- }\n--\nsrc/other.rs:1: // target\n\
         [complete: 4 matches in 2 files; 2 files searched]"
    );
    // Wide context merges everything in a file into one excerpt; CRLF lines stay clean.
    let all = call(
        &root,
        json!({"query": "target", "path": "src/main.rs", "context_lines": 10}),
    )
    .unwrap();
    assert!(!all.contains("--\n"), "{all}");
    assert_eq!(all.lines().count(), CODE.lines().count() + 1, "{all}");
    let crlf = call(
        &root,
        json!({"query": "target", "path": "src/crlf.txt", "context_lines": 1}),
    )
    .unwrap();
    assert!(
        crlf.starts_with("src/crlf.txt-1- a\nsrc/crlf.txt:2: b target\nsrc/crlf.txt-3- c\n["),
        "{crlf}"
    );
}

#[test]
fn max_matches_is_reported_and_exact_limits_stay_complete() {
    let root = Root::new(&repo("max")).unwrap();
    let two = call(
        &root,
        json!({"query": "target", "path": "src", "max_matches": 2, "context_lines": 1}),
    )
    .unwrap();
    // The third match is not shown, not even as context of the second.
    assert!(
        two.starts_with(
            "src/crlf.txt-1- a\nsrc/crlf.txt:2: b target\nsrc/crlf.txt-3- c\n--\n\
                         src/main.rs-7- fn main() {\nsrc/main.rs:8:     let a = target(1);\n"
        ),
        "{two}"
    );
    assert!(
        two.ends_with(
            "[incomplete: 2 matches in 2 files; 2 files searched; stopped at max_matches (2); \
             raise it or narrow the query, path or glob]"
        ),
        "{two}"
    );
    let exact = call(
        &root,
        json!({"query": "target", "path": "src/main.rs", "max_matches": 3}),
    )
    .unwrap();
    assert!(
        exact.ends_with("[complete: 3 matches in 1 file; 1 file searched]"),
        "{exact}"
    );
}

#[test]
fn a_long_line_keeps_its_match() {
    let root = Root::new(&repo("long")).unwrap();
    let found = call(&root, json!({"query": "target_key", "path": "data"})).unwrap();
    let line = found.lines().next().unwrap();
    assert!(line.starts_with("data/long.txt:1: …x"), "{line}");
    assert!(
        line.contains("target_key = 1") && line.ends_with("y…"),
        "{line}"
    );
    assert!(line.chars().count() < 340, "{line}");
}

#[test]
fn inputs_are_validated_and_paths_stay_confined() {
    for bad in [
        json!({"query": "q", "context_lines": 11}),
        json!({"query": "q", "context_lines": -1}),
        json!({"query": "q", "context_lines": "2"}),
        json!({"query": "q", "max_matches": 0}),
        json!({"query": "q", "max_matches": 101}),
        json!({"query": "q", "max_matches": 1.5}),
    ] {
        assert!(parse("search_text", &bad).is_err(), "{bad}");
    }
    let root = Root::new(&repo("confined")).unwrap();
    for escape in ["..", "../x", "/etc"] {
        let input = json!({"query": "target", "path": escape, "context_lines": 3});
        assert!(call(&root, input).is_err(), "{escape}");
    }
    // Excluded files stay excluded with context.
    let found = call(&root, json!({"query": "target", "context_lines": 3})).unwrap();
    assert!(!found.contains("out/gen.rs"), "{found}");
}

#[test]
fn units_are_dropped_whole_at_the_result_limit() {
    let dir = repo("limit");
    // A match every fourth line: with three lines of context, units of four lines that touch.
    let text: String = (0..400)
        .map(|i| {
            let kind = if i % 4 == 0 { "hit" } else { "ctx" };
            format!("{kind} {i} {}\n", "z".repeat(250))
        })
        .collect();
    fs::write(dir.join("src/many.txt"), text).unwrap();
    let root = Root::new(&dir).unwrap();
    let input = json!({"query": "hit", "path": "src/many.txt", "context_lines": 3});
    let found = call(&root, input).unwrap();
    assert!(found.len() <= RESULT_LIMIT, "{}", found.len());
    assert!(found.ends_with("result limit; narrow the query, path or glob]"));
    let body: Vec<&str> = found.lines().filter(|l| !l.starts_with('[')).collect();
    let matches = body
        .iter()
        .filter(|l| l.starts_with("src/many.txt:"))
        .count();
    assert_eq!(body.len(), 4 * matches, "whole units only");
    assert!(
        body.last().unwrap().starts_with("src/many.txt-"),
        "trailing context kept"
    );
    let status = found.lines().last().unwrap();
    assert!(status.contains(&format!("{matches} matches")), "{status}");
}

#[test]
fn cancellation_and_parallel_execution_are_unchanged() {
    let root = Root::new(&repo("parallel")).unwrap();
    let cancel = Cancel::default();
    cancel.request();
    let options = search::Options {
        context_lines: 3,
        ..search::Options::default()
    };
    assert_eq!(
        search::search(&root, "target", ".", &options, &cancel).unwrap_err(),
        "Stopped."
    );
    let calls: Vec<Value> = (0..8)
        .map(|i| json!({"query": "target", "context_lines": i % 4, "max_matches": 1 + i}))
        .collect();
    let serial: Vec<_> = calls.iter().map(|c| call(&root, c.clone())).collect();
    let mut parallel = Vec::new();
    std::thread::scope(|s| {
        let mut window = Window::new(s, 8);
        for input in &calls {
            window
                .make_room(|r| {
                    parallel.push(r);
                    Ok::<(), ()>(())
                })
                .unwrap();
            let root = &root;
            window.submit(move || call(root, input.clone()));
        }
        while let Some(r) = window.next() {
            parallel.push(r);
        }
    });
    assert_eq!(parallel, serial);
}
