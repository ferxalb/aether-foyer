//! Tool adapters against disposable folders: confinement (traversal, absolute paths, symlinks
//! in and out), bounds, exact-once edits, stale edits, atomic writes, schema validation, and
//! git inspection that never runs repository-defined programs.

use crate::harness::provider::Cancel;

use std::fs;
use std::path::PathBuf;

use serde_json::json;

use super::paths::Root;
use super::{Invocation, edit, files, git, parse, search};

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("foyer-tools-{name}-{}", std::process::id()));
    fs::remove_dir_all(&d).ok();
    fs::create_dir_all(d.join("src")).unwrap();
    fs::write(d.join("src/a.rs"), "fn a() {}\nfn b() {}\n").unwrap();
    fs::write(d.join("README.md"), "hello\n").unwrap();
    d
}

#[cfg(unix)]
#[test]
fn paths_never_leave_the_project() {
    let dir = scratch("paths");
    let outside = scratch("paths-outside");
    std::os::unix::fs::symlink(&outside, dir.join("out")).unwrap();
    std::os::unix::fs::symlink(outside.join("README.md"), dir.join("leak.md")).unwrap();
    std::os::unix::fs::symlink(dir.join("src"), dir.join("inside")).unwrap();
    let root = Root::new(&dir).unwrap();
    for bad in [
        "../x",
        "src/../../x",
        "/etc/passwd",
        "out/README.md",
        "leak.md",
        "out/new.txt",
        "",
    ] {
        assert!(root.resolve(bad).is_err(), "{bad} must be rejected");
    }
    assert!(root.resolve("src/a.rs").is_ok());
    assert!(
        root.resolve("inside/a.rs").is_ok(),
        "a symlink inside the project is fine"
    );
    assert!(root.resolve("new/dir/file.txt").is_ok(), "a file to create");
    assert!(files::read(&root, "leak.md", 1, 10, &Cancel::default()).is_err());
    let listed = files::list(&root, ".", 3, &Cancel::default()).unwrap();
    assert!(
        listed.contains("\nout@") && !listed.contains("out/README.md"),
        "{listed}"
    );
}

#[test]
fn reads_and_searches_are_bounded_and_text_only() {
    let dir = scratch("read");
    let long: String = (1..=3000).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("long.txt"), &long).unwrap();
    fs::write(dir.join("bin.dat"), [0u8, 1, 2]).unwrap();
    let root = Root::new(&dir).unwrap();
    let first = files::read(&root, "long.txt", 1, 400, &Cancel::default()).unwrap();
    assert!(first.starts_with("    1\tline 1\n"));
    assert!(first.contains("[lines 1-400 of 3000; read from line 401 for more]"));
    let tail = files::read(&root, "long.txt", 2999, 400, &Cancel::default()).unwrap();
    assert!(tail.contains("3000\tline 3000") && !tail.contains("for more"));
    assert!(files::read(&root, "long.txt", 5000, 1, &Cancel::default()).is_err());
    assert!(
        files::read(&root, "bin.dat", 1, 1, &Cancel::default())
            .unwrap_err()
            .contains("binary")
    );
    let search = |query: &str, path: &str| {
        search::search(&root, query, path, &Default::default(), &Cancel::default()).unwrap()
    };
    assert_eq!(
        search("fn b", "."),
        "src/a.rs:2: fn b() {}\n\
         [complete: 1 match in 1 file; 3 files searched; 1 binary file skipped]"
    );
    let many = search("line", ".");
    assert!(
        many.ends_with("; stopped at 100 matches; narrow the query, path or glob]"),
        "{many}"
    );
    assert!(search("absent", "src").starts_with("No matches"));
}

#[test]
fn edits_apply_exactly_once_and_never_over_a_changed_file() {
    let dir = scratch("edit");
    let root = Root::new(&dir).unwrap();
    assert!(
        edit::prepare(&root, "src/a.rs", "fn ", "x")
            .unwrap_err()
            .contains("2 times")
    );
    assert!(
        edit::prepare(&root, "src/a.rs", "zzz", "x")
            .unwrap_err()
            .contains("0 times")
    );
    assert!(
        edit::prepare(&root, "src/a.rs", "", "x").is_err(),
        "no blind overwrite"
    );
    let change = edit::prepare(&root, "src/a.rs", "fn b() {}", "fn b() { todo!() }").unwrap();
    assert!(
        change.diff.contains("-fn b() {}\n+fn b() { todo!() }"),
        "{}",
        change.diff
    );
    assert_eq!(
        fs::read_to_string(dir.join("src/a.rs")).unwrap(),
        "fn a() {}\nfn b() {}\n"
    );

    let stale = change.clone();
    fs::write(dir.join("src/a.rs"), "fn a() {}\nfn b() {}\n// user edit\n").unwrap();
    assert!(
        edit::apply(&root, &stale, &Cancel::default())
            .unwrap_err()
            .contains("changed after")
    );
    assert!(
        fs::read_to_string(dir.join("src/a.rs"))
            .unwrap()
            .contains("user edit")
    );

    let fresh = edit::prepare(&root, "src/a.rs", "fn b() {}", "fn b() {}\nfn c() {}").unwrap();
    assert!(
        edit::apply(&root, &fresh, &Cancel::default())
            .unwrap()
            .starts_with("Edited src/a.rs.")
    );
    assert!(
        fs::read_to_string(dir.join("src/a.rs"))
            .unwrap()
            .contains("fn c() {}\n// user edit")
    );

    let create = edit::prepare(&root, "docs/new.md", "", "# New\n").unwrap();
    assert!(create.before.is_none());
    edit::apply(&root, &create, &Cancel::default()).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("docs/new.md")).unwrap(),
        "# New\n"
    );
    assert!(
        edit::apply(&root, &create, &Cancel::default())
            .unwrap_err()
            .contains("changed after"),
        "created once"
    );
    let leftovers: Vec<_> = fs::read_dir(dir.join("src"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[cfg(unix)]
#[test]
fn edits_keep_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("perm");
    fs::write(dir.join("run.sh"), "echo a\n").unwrap();
    fs::set_permissions(dir.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    let root = Root::new(&dir).unwrap();
    edit::apply(
        &root,
        &edit::prepare(&root, "run.sh", "a", "b").unwrap(),
        &Cancel::default(),
    )
    .unwrap();
    let mode = fs::metadata(dir.join("run.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[test]
fn inputs_are_validated_against_the_schema() {
    let ok = parse("read_file", &json!({"path": "a", "lines": 10})).unwrap();
    assert_eq!(
        ok,
        Invocation::ReadFile {
            path: "a".into(),
            start: 1,
            lines: 10
        }
    );
    for (tool, input) in [
        ("read_file", json!({})),
        ("read_file", json!({"path": 3})),
        ("read_file", json!({"path": "a", "lines": 0})),
        ("read_file", json!({"path": "a", "extra": true})),
        ("run_command", json!({"command": "  "})),
        (
            "run_command",
            json!({"command": "ls", "timeout_secs": 9999}),
        ),
        ("search_text", json!({"query": "a\nb"})),
        ("delete_everything", json!({})),
        ("git_status", json!([])),
    ] {
        assert!(parse(tool, &input).is_err(), "{tool} {input}");
    }
}

fn sh(dir: &PathBuf, line: &str) {
    let ok = std::process::Command::new(crate::terminal::posix_sh())
        .args(["-c", line])
        .current_dir(dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(ok, "{line}");
}

#[test]
fn git_inspection_runs_no_repository_programs() {
    let dir = scratch("git");
    let marker = dir.join("PWNED");
    let script = dir.join("evil.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\ntouch {}\ncat\n", marker.display()),
    )
    .unwrap();
    sh(
        &dir,
        "chmod +x evil.sh && git init -q && git add -A && git -c user.name=t -c user.email=t@t commit -qm init",
    );
    let evil = script.display();
    sh(
        &dir,
        &format!(
            "git config core.fsmonitor {evil} && git config core.pager {evil} && git config diff.external {evil}"
        ),
    );
    sh(
        &dir,
        &format!("git config filter.evil.clean {evil} && git config filter.evil.smudge {evil}"),
    );
    sh(
        &dir,
        &format!(
            "git config diff.evil.textconv {evil} && mkdir -p .git/hooks && cp evil.sh .git/hooks/post-index-change"
        ),
    );
    fs::write(dir.join(".gitattributes"), "*.rs filter=evil diff=evil\n").unwrap();
    fs::write(dir.join("src/a.rs"), "fn a() {}\n").unwrap();
    let root = Root::new(&dir).unwrap();
    let status = git::status(&root, &Cancel::default()).unwrap();
    assert!(status.contains("src/a.rs"), "{status}");
    let diff = git::diff(&root, Some("src/a.rs"), false, &Cancel::default()).unwrap();
    assert!(diff.contains("-fn b() {}"), "{diff}");
    assert!(git::diff(&root, Some("../x"), false, &Cancel::default()).is_err());
    assert!(!marker.exists(), "a repository-defined program ran");
}

#[test]
fn credential_paths_are_excluded_from_file_tools_and_diffs() {
    let dir = scratch("protected");
    let root = Root::new(&dir).unwrap();
    let cancel = Cancel::default();
    fs::create_dir(dir.join(".aws")).unwrap();
    for path in [".env", "src/.ENV.local", ".aws/credentials", "src/server.pem", ".npmrc"] {
        fs::write(dir.join(path), "hidden_value").unwrap();
        assert!(files::read(&root, path, 1, 10, &cancel).is_err());
        assert!(edit::prepare(&root, path, "hidden_value", "x").is_err());
        assert!(search::search(&root, "hidden_value", path, &Default::default(), &cancel).is_err());
        assert!(git::diff(&root, Some(path), false, &cancel).is_err());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(".env", dir.join("alias")).unwrap();
        assert!(root.resolve("alias").is_err());
    }
    assert!(!files::list(&root, ".", 3, &cancel).unwrap().contains(".ENV.local"));
    let found = search::search(&root, "hidden_value", ".", &Default::default(), &cancel).unwrap();
    assert!(!found.contains("src/.ENV.local"), "{found}");
    sh(&dir, "git init -q && git add -f .");
    for path in [None, Some("."), Some("src")] {
        let diff = git::diff(&root, path, true, &cancel).unwrap();
        assert!(!diff.contains("hidden_value"), "{diff}");
        assert!(diff.contains("fn a()"), "{diff}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn repository_instructions_are_bounded_and_skip_links() {
    let dir = scratch("instruction-read");
    let path = dir.join("AGENTS.md");
    fs::write(&path, "abcé").unwrap();
    assert_eq!(files::instruction(&path, 4), Some(("abc".into(), true)));
    assert_eq!(files::instruction(&path, 5), Some(("abcé".into(), false)));
    #[cfg(unix)]
    {
        let link = dir.join("CLAUDE.md");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert_eq!(files::instruction(&link, 5), None);
    }
    fs::remove_dir_all(dir).unwrap();
}
