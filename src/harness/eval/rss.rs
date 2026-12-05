//! The process's peak resident set size, as the operating system counts it. Std only (the
//! file is compiled by the portable benchmark too, and `unsafe` is forbidden), so it reads
//! what each system exposes to a plain process:
//!
//! * Linux: `VmHWM` of `/proc/self/status`, the kernel's own high-water mark.
//! * Windows: `PeakWorkingSet64` of this process, asked of PowerShell.
//! * macOS: nothing a process can read of itself without `unsafe`; `scripts/perf/accounting.sh`
//!   measures the whole benchmark run with `/usr/bin/time -l` instead.
//!
//! A system without a source returns `None`. A current-RSS sample is never passed off as a peak.

use std::process::Command;

/// Peak RSS in bytes and where it came from.
pub fn peak() -> Option<(u64, &'static str)> {
    if cfg!(target_os = "linux") {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let kib = parse_vm_hwm(&status)?;
        return Some((kib * 1024, "proc VmHWM"));
    }
    if cfg!(windows) {
        let script = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
        let out = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
            .ok()?;
        let bytes = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        return Some((bytes, "PeakWorkingSet64"));
    }
    None
}

/// The `VmHWM` line's value in KiB.
pub(crate) fn parse_vm_hwm(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// The report fragment: the bytes and source, or `null` with the reason.
pub fn report() -> serde_json::Value {
    match peak() {
        Some((bytes, source)) => serde_json::json!({"peak_rss_bytes": bytes, "source": source}),
        None => {
            serde_json::json!({"peak_rss_bytes": null, "source": "unavailable in-process on this system"})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_high_water_mark_line_is_read_in_kib() {
        let status = "Name:\tx\nVmPeak:\t 9 kB\nVmHWM:\t   12345 kB\nVmRSS:\t 100 kB\n";
        assert_eq!(parse_vm_hwm(status), Some(12345));
        assert_eq!(parse_vm_hwm("VmRSS: 1 kB"), None);
        assert_eq!(parse_vm_hwm("VmHWM: lots kB"), None);
    }

    #[test]
    fn this_process_reports_a_peak_where_the_system_offers_one() {
        if cfg!(any(target_os = "linux", windows)) {
            assert!(peak().is_some_and(|(bytes, _)| bytes > 1 << 20));
        } else {
            assert_eq!(peak(), None);
        }
    }
}
