//! Where a work-session command runs, and with what authority.
//!
//! Only the local machine exists in this version: commands run as the user, in the project's
//! folder, through the user's login shell, with stdin closed (they cannot prompt) and no
//! terminal (`TERM=dumb`). Remote machines and sandboxes become further variants here; the
//! runtime and the UI only use this interface.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
pub enum Environment {
    Local { shell: PathBuf, cwd: PathBuf },
}

impl Environment {
    pub fn local(shell: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Self {
        Self::Local {
            shell: shell.into(),
            cwd: cwd.into(),
        }
    }

    /// Stable machine-readable name, recorded in events.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Local { .. } => "local",
        }
    }

    pub fn cwd(&self) -> &Path {
        match self {
            Self::Local { cwd, .. } => cwd,
        }
    }

    /// The process for one command line. The line is the shell's to interpret, unmodified.
    /// A login shell (`-l`) gives it the same `PATH` as a terminal on macOS, where apps start
    /// with a bare environment; `-i` is not used because there is no terminal to own.
    pub fn command(&self, line: &str) -> Command {
        let Self::Local { shell, cwd } = self;
        let mut command = Command::new(shell);
        command
            .args(["-l", "-c", line])
            .current_dir(cwd)
            .env("TERM", "dumb")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            // Own process group, so cancelling reaches the commands the shell started.
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        command
    }
}
