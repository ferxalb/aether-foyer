//! Portable conformance tests for the retrieval adapters, run by `cargo test` on macOS, Windows
//! and Linux (the application's own tests do not build on Windows): `/` paths everywhere,
//! repository exclusions, the depth limit and skipped-file reporting, path confinement
//! (Windows prefixes, streams and junctions; Unix symlinks) and a file swapped for a link.

use std::fs;
use std::path::{Path, PathBuf};

use crate::files::{MAX_FILE, list};
use crate::harness::provider::Cancel;
use crate::paths::Root;
use crate::search::{Options, search};
use crate::walked;

const EXCLUDED_AND_FOUND: &str = "src/gen/x.rs:1: needle\nsrc/lib.rs:1: fn needle() {}\n\
                                  [complete: 2 matches in 2 files; 3 files searched]";

fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("foyer-conf-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for (path, text) in [
        (".git/HEAD", "ref: refs/heads/main\n"),
        (".gitignore", "/target/\n"),
        ("src/lib.rs", "fn needle() {}\n"),
        ("src/gen/x.rs", "needle\n"),
        ("target/a.rs", "needle\n"),
    ] {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    dir
}

fn find(root: &Root, query: &str, path: &str) -> Result<String, String> {
    search(root, query, path, &Options::default(), &Cancel::default())
}

#[test]
fn results_use_slashes_and_skip_exclusions() {
    let root = Root::new(&repo("slashes")).unwrap();
    assert_eq!(find(&root, "needle", ".").unwrap(), EXCLUDED_AND_FOUND);
    let listed = list(&root, ".", 3, &Cancel::default()).unwrap();
    assert!(
        listed.contains("src/gen/x.rs") && listed.contains("src/gen/"),
        "{listed}"
    );
    assert!(
        !listed.contains("target") && !listed.contains('\\'),
        "{listed}"
    );
    if cfg!(windows) {
        let nested = find(&root, "needle", "src\\gen").unwrap();
        assert!(nested.starts_with("src/gen/x.rs:1: needle\n"), "{nested}");
    }
}

#[test]
fn folders_past_the_depth_limit_make_a_search_incomplete() {
    let dir = repo("depth");
    let chain = |n: usize| vec!["d"; n].join("/");
    let deep = dir.join(chain(34));
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("f.txt"), "needle deep\n").unwrap();
    let root = Root::new(&dir).unwrap();
    let all = find(&root, "needle", ".").unwrap();
    let limit = format!(
        "1 folder past the 32-level depth limit not searched ({})]",
        chain(32)
    );
    assert!(all.starts_with("src/gen/x.rs:1: needle\n"), "{all}");
    assert!(
        all.contains("[incomplete: 2 matches in 2 files;") && all.ends_with(&limit),
        "{all}"
    );
    let closer = find(&root, "needle", &chain(10)).unwrap();
    assert!(
        closer.starts_with(&format!("{}/f.txt:1: needle deep\n", chain(34))),
        "{closer}"
    );
    assert!(closer.contains("[complete:"), "{closer}");
}

#[test]
fn skipped_files_are_counted_and_only_a_few_named() {
    let dir = repo("large");
    fs::create_dir_all(dir.join("big")).unwrap();
    let big = vec![b'x'; MAX_FILE as usize + 1];
    for i in 0..5 {
        fs::write(dir.join(format!("big/f{i}.txt")), &big).unwrap();
    }
    let root = Root::new(&dir).unwrap();
    let text = find(&root, "needle", "big").unwrap();
    let skipped = format!(
        "5 files over {MAX_FILE} bytes not searched (big/f0.txt, big/f1.txt, big/f2.txt, …)]"
    );
    assert!(
        text.starts_with("No matches") && text.ends_with(&skipped),
        "{text}"
    );
}

#[test]
fn paths_stay_inside_the_project() {
    let dir = repo("confine");
    let outside = repo("confine-outside");
    let root = Root::new(&dir).unwrap();
    let mut bad = vec!["../x", "src/../../x", ""];
    if cfg!(windows) {
        bad.extend([
            "C:\\Windows",
            "C:x",
            "\\x",
            "\\\\server\\share\\x",
            "src\\lib.rs:s",
        ]);
    } else {
        bad.push("/etc");
    }
    for path in bad {
        assert!(root.resolve(path).is_err(), "{path} must be rejected");
        assert!(find(&root, "needle", path).is_err(), "{path} searched");
    }
    if link_dir(&outside, &dir.join("out")) {
        assert!(
            root.resolve("out").is_err(),
            "a link out of the project resolved"
        );
        assert_eq!(find(&root, "needle", ".").unwrap(), EXCLUDED_AND_FOUND);
        let listed = list(&root, ".", 3, &Cancel::default()).unwrap();
        assert!(
            listed.contains("\nout@") && !listed.contains("out/"),
            "{listed}"
        );
    }
}

#[test]
fn a_file_swapped_for_a_link_after_the_walk_is_not_read() {
    let dir = repo("swap");
    let file = dir.join("src/lib.rs");
    let walked = fs::symlink_metadata(&file).unwrap();
    assert!(walked::read(&file, &walked, MAX_FILE).is_some());
    fs::remove_file(&file).unwrap();
    if link_file(&dir.join("src/gen/x.rs"), &file) {
        assert!(walked::read(&file, &walked, MAX_FILE).is_none());
    }
}

/// A folder link (a junction on Windows); false where the platform refuses.
fn link_dir(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
    #[cfg(windows)]
    return std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .output()
        .is_ok_and(|out| out.status.success());
}

/// A file symlink; false where the platform refuses (Windows without the privilege).
fn link_file(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
    #[cfg(windows)]
    return std::os::windows::fs::symlink_file(target, link).is_ok();
}
