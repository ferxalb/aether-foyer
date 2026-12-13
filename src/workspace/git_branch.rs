//! Pure-Rust Git branch reader (no GPUI, no subprocesses).
//! Reads `.git/HEAD` directly, supporting regular repositories, nested subdirectories,
//! detached HEADs, and Git worktrees (`.git` files pointing to `gitdir: ...`).

use std::fs;
use std::path::{Path, PathBuf};

const MAX_ANCESTORS: usize = 32;

/// Returns the current Git branch name (or short 7-char SHA for detached HEAD) for `dir`,
/// or `None` if `dir` is not inside a Git repository.
pub fn read_branch(dir: &Path) -> Option<String> {
    let git_dir = find_git_dir(dir)?;
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    parse_head(&head)
}

fn find_git_dir(start: &Path) -> Option<PathBuf> {
    let mut current = Some(start);
    for _ in 0..MAX_ANCESTORS {
        let dir = current?;
        let dot_git = dir.join(".git");
        if dot_git.is_dir() {
            return Some(dot_git);
        }
        if dot_git.is_file() {
            let content = fs::read_to_string(&dot_git).ok()?;
            let raw = content.lines().next()?.trim().strip_prefix("gitdir:")?.trim();
            if raw.is_empty() {
                return None;
            }
            let path = PathBuf::from(raw);
            return Some(if path.is_absolute() {
                path
            } else {
                dir.join(path)
            });
        }
        current = dir.parent();
    }
    None
}

fn parse_head(head: &str) -> Option<String> {
    let line = head.lines().next()?.trim();
    if let Some(rest) = line.strip_prefix("ref:") {
        let reference = rest.trim();
        let branch = reference
            .strip_prefix("refs/heads/")
            .unwrap_or(reference)
            .trim();
        if branch.is_empty() {
            None
        } else {
            Some(branch.to_string())
        }
    } else if line.len() >= 7 && line.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(line[..7].to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("foyer-git-branch-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_branch_from_repo_and_nested_subdir() {
        let root = tmp_dir("repo");
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/feat/fast-ui\n").unwrap();
        let nested = root.join("src/deep/dir");
        fs::create_dir_all(&nested).unwrap();

        assert_eq!(read_branch(&root).as_deref(), Some("feat/fast-ui"));
        assert_eq!(read_branch(&nested).as_deref(), Some("feat/fast-ui"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_detached_head_as_short_sha() {
        let root = tmp_dir("detached");
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(
            root.join(".git/HEAD"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();

        assert_eq!(read_branch(&root).as_deref(), Some("0123456"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_branch_from_git_worktree_file() {
        let root = tmp_dir("worktree");
        let gitdir = root.join("main/.git/worktrees/wt-1");
        let wt = root.join("wt-1");
        fs::create_dir_all(&gitdir).unwrap();
        fs::create_dir_all(&wt).unwrap();
        fs::write(gitdir.join("HEAD"), "ref: refs/heads/agent-task-1\n").unwrap();
        fs::write(
            wt.join(".git"),
            format!("gitdir: {}\n", gitdir.display()),
        )
        .unwrap();

        assert_eq!(read_branch(&wt).as_deref(), Some("agent-task-1"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn returns_none_outside_git_repo() {
        let root = tmp_dir("nogit");
        assert_eq!(read_branch(&root), None);
        let _ = fs::remove_dir_all(&root);
    }
}
