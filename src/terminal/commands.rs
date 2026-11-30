use std::path::{Path, PathBuf};

// ---- what to run ---------------------------------------------------------

/// The user's login shell, falling back to the platform default.
pub fn default_shell() -> PathBuf {
    std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.exists())
        .unwrap_or_else(fallback_shell)
}

/// Used when `$SHELL` is unset or stale (apps started from a launcher, containers, Windows).
fn fallback_shell() -> PathBuf {
    if cfg!(windows) {
        return std::env::var_os("COMSPEC")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("cmd.exe"));
    }
    if cfg!(target_os = "macos") {
        return PathBuf::from("/bin/zsh");
    }
    // Linux and other Unix: prefer bash for a usable interactive shell, but every system has sh.
    ["/bin/bash", "/usr/bin/bash"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("/bin/sh"))
}

fn posix_like(shell: &Path) -> bool {
    matches!(
        shell.file_name().and_then(|n| n.to_str()),
        Some("zsh" | "bash" | "sh" | "dash" | "ksh")
    )
}

/// Program and arguments for an interactive login shell.
pub fn shell_command(shell: &Path) -> (PathBuf, Vec<String>) {
    // `-l` is a POSIX-family convention; cmd.exe and PowerShell reject or misread it.
    if cfg!(windows) && !posix_like(shell) {
        return (shell.to_path_buf(), Vec::new());
    }
    (shell.to_path_buf(), vec!["-l".into()])
}

/// Program and arguments to run an agent CLI unmodified, `exec`'d by the user's login shell
/// so it sees the same `PATH`, node version managers and credentials helpers as it would in
/// a normal terminal (apps started from Finder get a bare environment). The binary replaces
/// the shell, so it owns the PTY directly. Shells with other syntax run the binary directly.
pub fn agent_command(shell: &Path, exe: &Path, args: &[String]) -> (PathBuf, Vec<String>) {
    if !posix_like(shell) {
        return (exe.to_path_buf(), args.to_vec());
    }
    let mut a: Vec<String> = ["-l", "-i", "-c", r#"exec "$0" "$@""#]
        .into_iter()
        .map(String::from)
        .collect();
    a.push(exe.to_string_lossy().into_owned());
    a.extend(args.iter().cloned());
    (shell.to_path_buf(), a)
}

/// Program and arguments to run a user-written command line through the login shell. The
/// line is the shell's to interpret (pipes, `&&`, quoting); nothing is rewritten or added.
pub fn custom_command(shell: &Path, line: &str) -> (PathBuf, Vec<String>) {
    let args = ["-l", "-i", "-c", line]
        .into_iter()
        .map(String::from)
        .collect();
    (shell.to_path_buf(), args)
}
