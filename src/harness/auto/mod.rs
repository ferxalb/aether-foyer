//! Auto mode: who authorizes an edit or a command when the user chose not to approve each one.
//!
//! Free of GPUI and of the model. The policy ([`super::policy`]) still decides first: reads run
//! on its authority and anything outside the project is refused. Auto mode only answers the
//! calls the policy would ask about, with fixed local rules (no extra model request, so it
//! costs no tokens and nothing the model or a tool result says can change it):
//! * an edit inside the project runs, except edits to version-control internals, CI, secrets
//!   files and agent instruction files, which ask;
//! * a sandboxed command runs unless one of its parts has effects the sandbox does not contain
//!   (publishing, pushing, remote access, deleting recursively, history rewrites, process or
//!   system control, running downloaded code), which asks;
//! * with the sandbox off only read-only commands and the project's own build and test tools
//!   run on their own; everything else asks;
//! * a command that asks to leave the sandbox always asks.

mod command;
mod edit;

use std::cell::Cell;

use super::tools::Invocation;

thread_local! {
    /// The user's choice. Only the UI thread reads and writes it (settings, composer, turn
    /// start); a turn carries it in `Limits::auto`, so each GPUI test thread has its own.
    static ENABLED: Cell<bool> = const { Cell::new(false) };
}

/// Whether new turns start in auto mode (off unless the user turns it on).
pub fn enabled() -> bool {
    ENABLED.with(Cell::get)
}

pub fn set_enabled(on: bool) {
    ENABLED.with(|e| e.set(on));
}

/// What auto mode makes of a call the policy would ask about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Judgement {
    /// Runs without asking, recorded with authority `auto`.
    Run,
    /// The user is asked as usual; the reason, if any, is shown with the request. Empty when
    /// the call always asks whatever the mode (the preview already says why).
    Ask(String),
}

/// Judges one call. `sandboxed` is whether commands run confined right now.
pub fn judge(invocation: &Invocation, sandboxed: bool) -> Judgement {
    match invocation {
        Invocation::EditFile { path, .. } => edit::judge(path),
        Invocation::RunCommand { sandbox: false, .. } if sandboxed => {
            Judgement::Ask(String::new())
        }
        Invocation::RunCommand { command, .. } => command::judge(command, sandboxed),
        _ => Judgement::Ask("auto mode covers only edits and commands".into()),
    }
}

#[cfg(test)]
mod tests;
