//! Read-only git inspection with repository-defined programs disabled.
//!
//! A repository's own configuration and attributes can name programs git would run: hooks,
//! an fsmonitor, external diff and textconv drivers, a pager, clean/smudge filters. A model
//! reading repository state must not start any of them, so every call:
//! * runs `git` directly (no shell), with `GIT_OPTIONAL_LOCKS=0` (no index refresh writes),
//!   no pager, `core.fsmonitor=false`, `core.hooksPath=/dev/null`;
//! * passes `--no-ext-diff --no-textconv` to diff;
//! * neutralizes every filter driver named in the repository's attribute files
//!   (`.gitattributes` in the root, `.git/info/attributes`) with `cat`, which only copies.
//!
//! Known limit: a filter named only in a nested `.gitattributes` is not neutralized. Inspection
//! is bounded in time and output.

use std::fs;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::harness::provider::Cancel;

use super::bounded;
use super::paths::Root;

const TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(20);
const KEEP: usize = 4 << 20;

fn filters(root: &Root, turn: &Cancel, cancel: &Cancel) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for file in [".gitattributes", ".git/info/attributes"] {
        git_budget(turn, cancel)?;
        let Ok(text) = fs::read_to_string(root.path().join(file)) else {
            continue;
        };
        for word in text.split_whitespace() {
            if let Some(name) = word.strip_prefix("filter=")
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
                && !names.iter().any(|n| n == name)
            {
                names.push(name.to_string());
            }
        }
    }
    Ok(names)
}

fn git(root: &Root, args: &[&str], turn: &Cancel) -> Result<String, String> {
    let cancel = &turn.with_budget(TIMEOUT);
    let mut command = Command::new("git");
    command
        .current_dir(root.path())
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(["-c", "core.pager=cat", "-c", "diff.external="]);
    for name in filters(root, turn, cancel)? {
        for key in ["clean", "smudge"] {
            command.arg("-c").arg(format!("filter.{name}.{key}=cat"));
        }
        command.arg("-c").arg(format!("filter.{name}.process="));
        command
            .arg("-c")
            .arg(format!("filter.{name}.required=false"));
    }
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    git_budget(turn, cancel)?;
    let mut child = command
        .spawn()
        .map_err(|e| format!("git could not start: {e}"))?;
    // Read both pipes while waiting, so a large output cannot block git on a full pipe.
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let status = loop {
        if let Err(error) = git_budget(turn, cancel) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(cancel.wait_at_most(POLL)),
            Err(e) => return Err(e.to_string()),
        }
    };
    while !stdout.is_finished() || !stderr.is_finished() {
        git_budget(turn, cancel)?;
        std::thread::sleep(cancel.wait_at_most(POLL));
    }
    let stdout = stdout.join().unwrap_or_default();
    if !status.success() {
        let stderr = stderr.join().unwrap_or_default();
        return Err(bounded(String::from_utf8_lossy(&stderr).trim()));
    }
    Ok(bounded(&String::from_utf8_lossy(&stdout)))
}

fn git_budget(turn: &Cancel, tool: &Cancel) -> Result<(), String> {
    turn.check()?;
    if tool.stop().is_some() {
        return Err(format!(
            "git did not finish within {} seconds.",
            TIMEOUT.as_secs()
        ));
    }
    Ok(())
}

/// Reads a pipe to its end on a thread, keeping at most [`KEEP`] bytes.
fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        if let Some(mut pipe) = pipe {
            let mut buf = [0; 16 * 1024];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let room = KEEP.saturating_sub(kept.len());
                kept.extend_from_slice(&buf[..n.min(room)]);
            }
        }
        kept
    })
}

pub fn status(root: &Root, cancel: &Cancel) -> Result<String, String> {
    let out = git(
        root,
        &["status", "--short", "--branch", "--untracked-files=normal"],
        cancel,
    )?;
    Ok(if out.trim().is_empty() {
        "No changes.".into()
    } else {
        out
    })
}

pub fn diff(
    root: &Root,
    path: Option<&str>,
    staged: bool,
    cancel: &Cancel,
) -> Result<String, String> {
    let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color"];
    if staged {
        args.push("--cached");
    }
    // Keep a rename from exposing the old contents of an excluded file.
    args.extend(["--no-renames", "--"]);
    let rel;
    if let Some(p) = path {
        let full = root.resolve(p)?;
        rel = format!(":(literal){}", root.display(&full));
        args.push(&rel);
    }
    let exclusions: Vec<_> = super::sensitive::git_exclusions().collect();
    args.extend(exclusions.iter().map(String::as_str));
    let out = git(root, &args, cancel)?;
    Ok(if out.trim().is_empty() {
        "No differences.".into()
    } else {
        out
    })
}
