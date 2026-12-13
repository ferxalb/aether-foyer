use std::path::{Path, PathBuf};

// ---- what to run ---------------------------------------------------------

/// The family a shell belongs to, which decides its flags and quoting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    /// zsh, bash, sh, dash, ksh (also under Git Bash on Windows, as `bash.exe`).
    Posix,
    /// `pwsh` (PowerShell 7) and Windows PowerShell.
    PowerShell,
    /// `cmd.exe`.
    Cmd,
    /// Anything else (fish, nushell): treated like a POSIX shell on Unix, launched bare on Windows.
    Other,
}

pub fn shell_kind(shell: &Path) -> ShellKind {
    let stem = shell
        .file_stem()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase);
    match stem.as_deref() {
        Some("zsh" | "bash" | "sh" | "dash" | "ksh") => ShellKind::Posix,
        Some("pwsh" | "powershell") => ShellKind::PowerShell,
        Some("cmd") => ShellKind::Cmd,
        _ => ShellKind::Other,
    }
}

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
        return windows_shell();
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

/// PowerShell 7 (`pwsh`) if installed, else the Windows PowerShell every Windows ships, else
/// `cmd.exe`.
fn windows_shell() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut candidates: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).map(|d| d.join("pwsh.exe")).collect())
        .unwrap_or_default();
    if let Some(files) = var("ProgramFiles") {
        candidates.push(files.join("PowerShell").join("7").join("pwsh.exe"));
    }
    if let Some(root) = var("SystemRoot") {
        let dir = root.join("System32").join("WindowsPowerShell").join("v1.0");
        candidates.push(dir.join("powershell.exe"));
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| var("COMSPEC"))
        .unwrap_or_else(|| PathBuf::from("cmd.exe"))
}

/// A POSIX `sh` for tests and the evaluator, whose scripts are written in POSIX syntax:
/// `/bin/sh` on Unix, Git for Windows' `sh.exe` (found on `PATH`) on Windows.
pub fn posix_sh() -> &'static str {
    if cfg!(windows) { "sh" } else { "/bin/sh" }
}

fn strings<const N: usize>(items: [&str; N]) -> Vec<String> {
    items.into_iter().map(String::from).collect()
}

/// Program and arguments for an interactive login shell.
pub fn shell_command(shell: &Path) -> (PathBuf, Vec<String>) {
    let args = match shell_kind(shell) {
        ShellKind::Posix => strings(["-l"]),
        ShellKind::PowerShell => strings(["-NoLogo"]),
        ShellKind::Cmd => Vec::new(),
        // `-l` is a POSIX-family convention; Windows shells reject or misread it.
        ShellKind::Other if cfg!(windows) => Vec::new(),
        ShellKind::Other => strings(["-l"]),
    };
    (shell.to_path_buf(), args)
}

/// Program and arguments to run an agent CLI unmodified. POSIX shells `exec` it from a login
/// shell so it sees the same `PATH`, node version managers and credentials helpers as it
/// would in a normal terminal (apps started from Finder get a bare environment); the binary
/// replaces the shell, so it owns the PTY directly. Elsewhere the binary runs directly:
/// PowerShell scripts (`.ps1`, one of the shapes npm installs a CLI in) go through a
/// PowerShell host, everything else (`.exe`, `.cmd`) is started as is.
pub fn agent_command(shell: &Path, exe: &Path, args: &[String]) -> (PathBuf, Vec<String>) {
    if shell_kind(shell) == ShellKind::Posix {
        let mut a = strings(["-l", "-i", "-c", r#"exec "$0" "$@""#]);
        a.push(exe.to_string_lossy().into_owned());
        a.extend(args.iter().cloned());
        return (shell.to_path_buf(), a);
    }
    if exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("ps1")) {
        let host = if shell_kind(shell) == ShellKind::PowerShell {
            shell.to_path_buf()
        } else {
            windows_shell()
        };
        let mut a = strings(["-NoLogo", "-File"]);
        a.push(exe.to_string_lossy().into_owned());
        a.extend(args.iter().cloned());
        return (host, a);
    }
    (exe.to_path_buf(), args.to_vec())
}

/// Program and arguments to run a user-written command line through the shell. The line is
/// the shell's to interpret (pipes, `&&`, quoting); nothing is rewritten or added.
/// `interactive` adds `-i` where the shell family has it (a terminal owns the session).
pub fn run_line(shell: &Path, line: &str, interactive: bool) -> (PathBuf, Vec<String>) {
    let mut args = match shell_kind(shell) {
        ShellKind::PowerShell => strings(["-NoLogo", "-Command"]),
        ShellKind::Cmd => strings(["/D", "/C"]),
        ShellKind::Other if cfg!(windows) => strings(["-c"]),
        ShellKind::Posix | ShellKind::Other => {
            let mut a = strings(["-l"]);
            if interactive {
                a.push("-i".into());
            }
            a.push("-c".into());
            a
        }
    };
    args.push(line.to_string());
    (shell.to_path_buf(), args)
}

/// [`run_line`] for a terminal tab.
pub fn custom_command(shell: &Path, line: &str) -> (PathBuf, Vec<String>) {
    run_line(shell, line, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_are_recognised_by_name_not_extension_or_case() {
        assert_eq!(shell_kind(Path::new("/bin/zsh")), ShellKind::Posix);
        assert_eq!(shell_kind(Path::new("C:/Program Files/Git/bin/bash.exe")), ShellKind::Posix);
        assert_eq!(shell_kind(Path::new("C:/x/PWSH.EXE")), ShellKind::PowerShell);
        assert_eq!(shell_kind(Path::new("powershell.exe")), ShellKind::PowerShell);
        assert_eq!(shell_kind(Path::new("C:/Windows/System32/cmd.exe")), ShellKind::Cmd);
        assert_eq!(shell_kind(Path::new("/usr/bin/fish")), ShellKind::Other);
    }

    #[test]
    fn powershell_and_cmd_get_their_own_flags() {
        let ps = Path::new("pwsh.exe");
        assert_eq!(shell_command(ps).1, ["-NoLogo"]);
        assert_eq!(run_line(ps, "dir", true).1, ["-NoLogo", "-Command", "dir"]);
        let cmd = Path::new("cmd.exe");
        assert!(shell_command(cmd).1.is_empty());
        assert_eq!(run_line(cmd, "dir", false).1, ["/D", "/C", "dir"]);
    }

    #[test]
    fn posix_lines_keep_login_flags_and_interactive_is_opt_in() {
        let sh = Path::new("/bin/sh");
        assert_eq!(run_line(sh, "ls", false).1, ["-l", "-c", "ls"]);
        assert_eq!(custom_command(sh, "ls").1, ["-l", "-i", "-c", "ls"]);
    }

    #[test]
    fn agents_run_directly_under_windows_shells_and_ps1_goes_through_powershell() {
        let ps = Path::new("pwsh.exe");
        let args = vec!["--x".to_string()];
        let (p, a) = agent_command(ps, Path::new("C:/n/claude.cmd"), &args);
        assert_eq!((p, a), (PathBuf::from("C:/n/claude.cmd"), args.clone()));
        let (p, a) = agent_command(ps, Path::new("C:/n/claude.ps1"), &args);
        assert_eq!(p, PathBuf::from("pwsh.exe"));
        assert_eq!(a, ["-NoLogo", "-File", "C:/n/claude.ps1", "--x"]);
    }
}
