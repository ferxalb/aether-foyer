//! Signalling and observing a command's process group, without `unsafe` (application code
//! forbids it, so there is no direct `kill(2)`): signals go through the POSIX `kill` utility and
//! membership is read from `ps`.
//!
//! A process group id stays reserved while any member is alive, so these calls cannot reach an
//! unrelated process while the group exists. Once the group is empty its number may be reused;
//! callers only act on a group they started and are still watching, and never on an id read
//! back from history.

/// Sends `signal` (a name such as `TERM` or `KILL`) to every process in group `pgid`.
pub fn signal(pgid: u32, signal: &str) {
    if cfg!(unix) {
        std::process::Command::new("/bin/sh")
            .args(["-c", r#"kill -s "$1" -- "-$2" 2>/dev/null"#, "sh", signal])
            .arg(pgid.to_string())
            .stdin(std::process::Stdio::null())
            .status()
            .ok();
    }
}

/// Whether group `pgid` still has a live member. Zombies do not count: they have ended and only
/// wait to be reaped, possibly by a reaper Foyer does not control.
pub fn alive(pgid: u32) -> bool {
    if !cfg!(unix) {
        return false;
    }
    let listed = std::process::Command::new("ps")
        .args(["-A", "-o", "pgid=", "-o", "stat="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match listed {
        Ok(out) if out.status.success() => {
            has_live_member(&String::from_utf8_lossy(&out.stdout), pgid)
        }
        // Without `ps`, fall back to `kill -0`, which also counts zombies (errs on "alive").
        _ => std::process::Command::new("/bin/sh")
            .args(["-c", r#"kill -0 -- "-$1" 2>/dev/null"#, "sh"])
            .arg(pgid.to_string())
            .stdin(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success()),
    }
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
}
