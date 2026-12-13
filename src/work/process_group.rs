//! Signalling and observing a command's process group (Unix) or process tree (Windows),
//! without `unsafe` (application code forbids it, so there is no direct `kill(2)` or Win32
//! call): Unix signals go through the POSIX `kill` utility and membership is read from `ps`;
//! Windows uses `taskkill /T` and `tasklist`.
//!
//! A process group id stays reserved while any member is alive, so these calls cannot reach an
//! unrelated process while the group exists. Once the group is empty its number may be reused;
//! callers only act on a group they started and are still watching, and never on an id read
//! back from history. Windows has no such reservation, which is why callers keep the same
//! discipline: only the pid of a process they spawned and still own.
//!
//! Windows limit: liveness is that of the leader process. A descendant that outlives its
//! parent is not noticed (no job object without `unsafe`), though `taskkill /T` still reaches
//! the whole tree while the leader is alive.

use std::process::{Command, Stdio};

/// `CREATE_NO_WINDOW`: helper and command processes never open a console window.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn quiet(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Sends `signal` (a name such as `TERM` or `KILL`) to every process in group `pgid`. On
/// Windows `KILL` is a forced `taskkill /T /F` and any other name asks the tree to close.
pub fn signal(pgid: u32, signal: &str) {
    if cfg!(unix) {
        quiet("/bin/sh")
            .args(["-c", r#"kill -s "$1" -- "-$2" 2>/dev/null"#, "sh", signal])
            .arg(pgid.to_string())
            .status()
            .ok();
    } else if cfg!(windows) {
        quiet("taskkill")
            .args(taskkill_args(pgid, signal))
            .status()
            .ok();
    }
}

fn taskkill_args(pid: u32, signal: &str) -> Vec<String> {
    let mut args = vec!["/PID".to_string(), pid.to_string(), "/T".to_string()];
    if signal == "KILL" {
        args.push("/F".into());
    }
    args
}

/// Whether group `pgid` still has a live member. Zombies do not count: they have ended and only
/// wait to be reaped, possibly by a reaper Foyer does not control.
pub fn alive(pgid: u32) -> bool {
    if cfg!(windows) {
        return windows_alive(pgid);
    }
    if !cfg!(unix) {
        return false;
    }
    let listed = Command::new("ps")
        .args(["-A", "-o", "pgid=", "-o", "stat="])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match listed {
        Ok(out) if out.status.success() => {
            has_live_member(&String::from_utf8_lossy(&out.stdout), pgid)
        }
        // Without `ps`, fall back to `kill -0`, which also counts zombies (errs on "alive").
        _ => quiet("/bin/sh")
            .args(["-c", r#"kill -0 -- "-$1" 2>/dev/null"#, "sh"])
            .arg(pgid.to_string())
            .status()
            .is_ok_and(|s| s.success()),
    }
}

fn windows_alive(pid: u32) -> bool {
    let out = quiet("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .stdout(Stdio::piped())
        .output();
    // If `tasklist` cannot run, err on "alive" so cancel still escalates to a forced kill.
    out.map_or(true, |o| pid_listed(&String::from_utf8_lossy(&o.stdout), pid))
}

/// Parses `tasklist /FO CSV /NH` output: `"image.exe","1234","Console","1","3,000 K"` per line,
/// or an `INFO: No tasks...` message when the filter matched nothing.
fn pid_listed(listing: &str, pid: u32) -> bool {
    let want = pid.to_string();
    listing.lines().any(|line| {
        line.trim()
            .strip_prefix('"')
            .and_then(|rest| rest.split("\",\"").nth(1))
            .is_some_and(|field| field.trim_matches('"') == want)
    })
}

/// Parses `ps -o pgid= -o stat=` output.
fn has_live_member(listing: &str, pgid: u32) -> bool {
    listing.lines().any(|line| {
        let mut fields = line.split_whitespace();
        let group = fields.next().and_then(|g| g.parse::<u32>().ok());
        let stat = fields.next().unwrap_or("Z");
        group == Some(pgid) && !stat.starts_with('Z')
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn zombies_and_other_groups_are_not_members() {
        let listing = "  10 Ss\n  42 Z+\n 420 R\n  42 S+\n";
        assert!(super::has_live_member(listing, 42));
        assert!(!super::has_live_member("  42 Z\n 420 S\n", 42));
        assert!(!super::has_live_member("", 42));
    }

    #[test]
    fn a_group_with_no_process_is_not_alive() {
        // Pids above the Linux and macOS maxima are never assigned.
        assert!(!super::alive(4_000_000_000));
    }

    #[test]
    fn tasklist_rows_match_only_the_exact_pid() {
        let row = "\"sh.exe\",\"1234\",\"Console\",\"1\",\"3,000 K\"\r\n";
        assert!(super::pid_listed(row, 1234));
        assert!(!super::pid_listed(row, 123));
        assert!(!super::pid_listed(row, 3));
        assert!(!super::pid_listed("INFO: No tasks are running which match the specified criteria.", 1234));
        assert!(!super::pid_listed("", 1234));
    }

    #[test]
    fn taskkill_forces_only_on_kill() {
        assert_eq!(super::taskkill_args(7, "TERM"), ["/PID", "7", "/T"]);
        assert_eq!(super::taskkill_args(7, "KILL"), ["/PID", "7", "/T", "/F"]);
    }
}
