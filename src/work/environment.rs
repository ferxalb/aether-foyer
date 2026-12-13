//! Where a work-session command runs, and with what authority.
//!
//! Only the local machine exists in this version: commands run as the user, in the project's
//! folder, through the user's shell (login shell on Unix, PowerShell on Windows), with stdin
//! closed (they cannot prompt) and no terminal (`TERM=dumb`). [`Environment::for_project`]
//! confines them with [`sandbox`] unless the user turned that off; plain
//! [`Environment::local`] is unconfined. Remote machines become further variants here; the
//! runtime and the UI only use this interface.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::sandbox::{self, Policy};

#[derive(Clone, Debug, PartialEq)]
pub enum Environment {
    Local {
        shell: PathBuf,
        cwd: PathBuf,
        sandbox: Option<Policy>,
    },
}

impl Environment {
    pub fn local(shell: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Self {
        Self::Local {
            shell: shell.into(),
            cwd: cwd.into(),
            sandbox: None,
        }
    }

    /// The environment for a project's commands: sandboxed while the setting is on.
    pub fn for_project(shell: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Self {
        let cwd = cwd.into();
        let sandbox = sandbox::enabled().then(|| Policy::current(&cwd));
        Self::Local {
            shell: shell.into(),
            cwd,
            sandbox,
        }
    }

    /// Stable machine-readable name, recorded in events.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Local { sandbox: None, .. } => "local",
            Self::Local { .. } => "sandbox",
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
    ///
    /// `Err` when the sandbox is on but unavailable here: the command is then refused, never
    /// run unconfined.
    pub fn command(&self, line: &str) -> Result<Command, String> {
        let Self::Local { shell, cwd, sandbox } = self;
        let (program, args) = crate::terminal::run_line(shell, line, false);
        let mut args: Vec<std::ffi::OsString> = args.into_iter().map(Into::into).collect();
        let mut program = program;
        if let Some(policy) = sandbox {
            (program, args) = sandbox::wrap(policy, &program, &args)?;
        }
        let mut command = Command::new(program);
        command
            .args(args)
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
        #[cfg(windows)]
        {
            // No console window per command; `taskkill /T` reaches the tree on cancel.
            use std::os::windows::process::CommandExt;
            command.creation_flags(super::process_group::CREATE_NO_WINDOW);
        }
        Ok(command)
    }
}
