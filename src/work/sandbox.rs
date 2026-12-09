//! Confines a work-session command so that approving it does not hand over the whole account.
//!
//! Free of GPUI. The policy: the command may *write* only inside its project folder, the
//! temporary folders and the usual package caches; it may not *read* credential stores
//! (SSH, cloud and registry tokens, keychains, agent logins) nor Foyer's own saved history
//! and configuration. Network stays open by default, because builds and package managers need it; a separate
//! setting closes it (IP connections only; local sockets keep working).
//! macOS uses Seatbelt (`sandbox-exec`), Linux uses `bwrap`. Where neither exists the command
//! is refused (fail closed) rather than run unconfined; Settings can turn the sandbox off.
//! The wrapper never builds shell text: paths travel as separate arguments.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(true);
static NETWORK: AtomicBool = AtomicBool::new(true);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Whether confined commands may use the network (on by default: builds need it).
pub fn network() -> bool {
    NETWORK.load(Ordering::Relaxed)
}

pub fn set_network(on: bool) {
    NETWORK.store(on, Ordering::Relaxed);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    /// Folders the command may write to (and read).
    pub writable: Vec<PathBuf>,
    /// Folders and files the command may neither read nor write.
    pub hidden: Vec<PathBuf>,
    /// Whether the command may open network connections (local sockets stay available).
    pub network: bool,
}

/// Home-relative credential stores that are always hidden.
const HIDDEN_HOME: [&str; 19] = [
    ".ssh", ".aws", ".azure", ".gnupg", ".kube", ".docker", ".netrc", ".npmrc", ".pypirc",
    ".git-credentials", ".config/gh", ".config/gcloud", ".cargo/credentials.toml",
    ".claude", ".codex", ".config/op", ".password-store", "Library/Keychains",
    "Library/Application Support/Claude",
];
/// Home-relative caches that builds write to.
const WRITABLE_HOME: [&str; 6] = [".cargo", ".rustup", ".npm", ".cache", "Library/Caches", ".bun"];

impl Policy {
    /// The project folder plus temporary and cache folders; `config_dir` is Foyer's own.
    /// A folder that is the home folder or `/` is never writable as a whole.
    pub fn for_project(cwd: &Path, home: Option<&Path>, config_dir: Option<&Path>) -> Self {
        let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let mut writable = Vec::new();
        let cwd = canon(cwd);
        if cwd.parent().is_some() && Some(cwd.as_path()) != home.map(canon).as_deref() {
            writable.push(cwd);
        }
        writable.push(canon(&std::env::temp_dir()));
        for t in ["/tmp", "/var/tmp", "/var/folders"] {
            writable.push(canon(Path::new(t)));
        }
        let mut hidden = Vec::new();
        if let Some(home) = home {
            let home = canon(home);
            writable.extend(WRITABLE_HOME.iter().map(|d| home.join(d)));
            hidden.extend(HIDDEN_HOME.iter().map(|d| home.join(d)));
        }
        hidden.extend(config_dir.map(canon));
        writable.dedup();
        Self {
            writable,
            hidden,
            network: true,
        }
    }

    /// The policy for the running app: real home and configuration folders.
    pub fn current(cwd: &Path) -> Self {
        let home = crate::home::home_dir();
        let config = crate::config::Config::default_path()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        Self {
            network: network(),
            ..Self::for_project(cwd, home.as_deref(), config.as_deref())
        }
    }
}

/// The program and arguments that run `program args…` under `policy`.
pub fn wrap(
    policy: &Policy,
    program: &Path,
    args: &[OsString],
) -> Result<(PathBuf, Vec<OsString>), String> {
    if cfg!(target_os = "macos") {
        Ok(seatbelt(policy, program, args))
    } else if cfg!(target_os = "linux") {
        bubblewrap(policy, program, args)
    } else {
        Err(unavailable("this platform has no sandbox support yet"))
    }
}

fn unavailable(why: &str) -> String {
    format!(
        "Not run: the sandbox is unavailable ({why}). Turn off \"Sandbox commands\" in Settings to run unconfined."
    )
}

const SEATBELT_RULES: &str = "(version 1)\n(allow default)\n(deny file-write*)\n";

/// Later rules win in Seatbelt, so: allow default, deny writes, re-allow the writable
/// folders (and `/dev/ptmx`, so commands such as test suites can open pseudo-terminals), then
/// deny the hidden ones. Paths are `-D` parameters, never profile text.
pub(crate) fn seatbelt(
    policy: &Policy,
    program: &Path,
    args: &[OsString],
) -> (PathBuf, Vec<OsString>) {
    let mut profile = String::from(SEATBELT_RULES);
    let mut out: Vec<OsString> = Vec::new();
    let mut allow = String::new();
    for (n, dir) in policy.writable.iter().enumerate() {
        out.push(format!("-DW{n}={}", dir.display()).into());
        allow.push_str(&format!(" (subpath (param \"W{n}\"))"));
    }
    allow.push_str(" (literal \"/dev/null\") (literal \"/dev/tty\") (literal \"/dev/ptmx\") (regex #\"^/dev/(fd|tty|pty)\")");
    profile.push_str(&format!("(allow file-write*{allow})\n"));
    let mut deny = String::new();
    for (n, dir) in policy.hidden.iter().enumerate() {
        out.push(format!("-DH{n}={}", dir.display()).into());
        deny.push_str(&format!(" (subpath (param \"H{n}\"))"));
    }
    if !deny.is_empty() {
        profile.push_str(&format!("(deny file-read* file-write*{deny})\n"));
    }
    if !policy.network {
        profile.push_str(
            "(deny network-outbound (remote ip))\n(deny network-inbound (local ip))\n(deny network-bind (local ip))\n",
        );
    }
    out.push("-p".into());
    out.push(profile.into());
    out.push(program.into());
    out.extend(args.iter().cloned());
    ("/usr/bin/sandbox-exec".into(), out)
}

fn bubblewrap(
    policy: &Policy,
    program: &Path,
    args: &[OsString],
) -> Result<(PathBuf, Vec<OsString>), String> {
    let bwrap = which("bwrap").ok_or_else(|| unavailable("bubblewrap (bwrap) is not installed"))?;
    let mut out: Vec<OsString> = ["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"]
        .map(OsString::from)
        .into();
    if !policy.network {
        out.push("--unshare-net".into());
    }
    for dir in policy.writable.iter().filter(|d| d.exists()) {
        out.extend(["--bind".into(), dir.into(), dir.into()]);
    }
    for path in policy.hidden.iter().filter(|p| p.exists()) {
        if path.is_dir() {
            out.extend(["--tmpfs".into(), path.into()]);
        } else {
            out.extend(["--ro-bind".into(), "/dev/null".into(), path.into()]);
        }
    }
    out.extend(["--die-with-parent".into(), "--".into()]);
    out.push(program.into());
    out.extend(args.iter().cloned());
    Ok((bwrap, out))
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file())
}

pub mod denial;

#[cfg(test)]
mod tests;
