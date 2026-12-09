//! Who may authorize a proposed tool call. The model proposes; Foyer validates; this policy
//! decides whether Foyer may run it on its own authority, must ask the user, or must refuse.
//!
//! The policy is fixed and restrictive, and nothing the model or a tool result says changes
//! it: there is no "allow all". The user may turn on auto mode ([`super::auto`]), which answers
//! some of the requests this policy makes with fixed local rules; it never widens a refusal.
//! * Read-only tools inside the project run on Foyer's authority ([`Verdict::Allow`]).
//! * Edits and shell commands always ask, once per call ([`Verdict::Ask`]); the approval binds
//!   to a fingerprint of the session, turn, call, tool, exact input, environment, folder and
//!   (for an edit) the file's current content, so it cannot be reused for anything else.
//! * Paths that do not resolve inside the project, and a call identical to one the user declined earlier in the
//!   turn, are refused ([`Verdict::Deny`]); the reason goes back to the model.

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::tools::edit::{self, PreparedEdit};
use super::tools::paths::Root;
use super::tools::{Effect, Invocation};

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Allow,
    Ask {
        binding: String,
        /// What the user is shown: the exact command and folder, or the exact diff.
        preview: String,
        /// The change an approval allows, for edits.
        edit: Option<PreparedEdit>,
    },
    Deny(String),
}

/// What an approval is bound to besides the call itself.
#[derive(Clone, Debug)]
pub struct Scope<'a> {
    pub session: String,
    pub turn: u32,
    pub call: u32,
    pub environment: &'a str,
    pub root: &'a Root,
}

/// A stable key for "the same action": tool name and exact input.
pub fn action_key(tool: &str, input: &Value) -> String {
    format!("{tool}\n{input}")
}

pub fn decide(
    scope: &Scope,
    tool: &str,
    input: &Value,
    invocation: &Invocation,
    declined: &[String],
) -> Verdict {
    if declined.contains(&action_key(tool, input)) {
        return Verdict::Deny(
            "The user declined this exact action earlier in this turn. Do not propose it again; \
             continue without it or explain what you need."
                .into(),
        );
    }
    if let Some(reason) = invocation
        .paths()
        .into_iter()
        .find_map(|p| scope.root.resolve(p).err())
    {
        return Verdict::Deny(reason);
    }
    match invocation.effect() {
        // Whether the calling agent may delegate is checked where the call runs
        // (`agents::permits`), with the agent's own capability.
        Effect::ReadOnly | Effect::Delegate => Verdict::Allow,
        Effect::Edit => {
            let Invocation::EditFile {
                path,
                old_text,
                new_text,
            } = invocation
            else {
                unreachable!("only edit_file edits");
            };
            match edit::prepare(scope.root, path, old_text, new_text) {
                Ok(change) => {
                    let pre = change.before.clone().unwrap_or_else(|| "absent".into());
                    Verdict::Ask {
                        binding: binding(scope, tool, input, &pre),
                        preview: change.diff.clone(),
                        edit: Some(change),
                    }
                }
                Err(reason) => Verdict::Deny(reason),
            }
        }
        Effect::Shell => {
            let Invocation::RunCommand {
                command,
                timeout_secs,
                sandbox,
            } = invocation
            else {
                unreachable!("only run_command runs commands");
            };
            Verdict::Ask {
                binding: binding(scope, tool, input, ""),
                preview: format!(
                    "$ {command}\nin {} · {}{} · stops after {timeout_secs}s",
                    scope.root.path().display(),
                    scope.environment,
                    if *sandbox { "" } else { " · outside the sandbox" }
                ),
                edit: None,
            }
        }
    }
}

/// The fingerprint an approval must carry. Inputs are serialized with sorted keys, so the
/// same input always gives the same binding.
pub fn binding(scope: &Scope, tool: &str, input: &Value, precondition: &str) -> String {
    let text = format!(
        "foyer-approval-v1\n{}\n{}\n{}\n{tool}\n{input}\n{}\n{}\n{precondition}",
        scope.session,
        scope.turn,
        scope.call,
        scope.environment,
        scope.root.path().display()
    );
    let hash = Sha256::digest(text.as_bytes());
    hash.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::harness::tools::parse;

    #[test]
    fn reads_run_edits_and_commands_ask_and_declined_repeats_are_refused() {
        let dir = std::env::temp_dir().join(format!("foyer-policy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        let root = Root::new(&dir).unwrap();
        let scope = |call| Scope {
            session: "s".into(),
            turn: 1,
            call,
            environment: "local",
            root: &root,
        };
        let verdict = |tool: &str, input: Value, declined: &[String]| {
            let inv = parse(tool, &input).unwrap();
            decide(&scope(1), tool, &input, &inv, declined)
        };
        assert_eq!(
            verdict("read_file", json!({"path": "a.txt"}), &[]),
            Verdict::Allow
        );
        let Verdict::Ask {
            preview,
            binding: b1,
            ..
        } = verdict(
            "edit_file",
            json!({"path": "a.txt", "old_text": "one", "new_text": "two"}),
            &[],
        )
        else {
            panic!()
        };
        assert!(preview.contains("-one\n+two"));
        let cmd = json!({"command": "rm -rf build"});
        let Verdict::Ask {
            binding: b2,
            preview,
            ..
        } = verdict("run_command", cmd.clone(), &[])
        else {
            panic!()
        };
        assert!(preview.starts_with("$ rm -rf build\nin "));
        assert_ne!(b1, b2);
        let other_call = binding(&scope(2), "run_command", &cmd, "");
        assert_ne!(b2, other_call, "an approval is for one call only");
        let declined = [action_key("run_command", &cmd)];
        assert!(matches!(
            verdict("run_command", cmd, &declined),
            Verdict::Deny(_)
        ));
        assert!(matches!(
            verdict(
                "edit_file",
                json!({"path": "../x", "old_text": "", "new_text": "x"}),
                &[]
            ),
            Verdict::Deny(_)
        ));
        // The binding includes the file's content: a changed file is a different approval.
        std::fs::write(dir.join("a.txt"), "one\nmore\n").unwrap();
        let Verdict::Ask { binding: b3, .. } = verdict(
            "edit_file",
            json!({"path": "a.txt", "old_text": "one", "new_text": "two"}),
            &[],
        ) else {
            panic!()
        };
        assert_ne!(b1, b3);
    }
}
