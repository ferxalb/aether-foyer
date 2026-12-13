//! Recognizes output of a command the sandbox probably blocked, so the model is told why and
//! how to ask for more, instead of guessing at an "environment problem".

/// Phrases a blocked operation prints on macOS and Linux.
const SIGNS: [&str; 6] = [
    "operation not permitted",
    "sandbox_apply",
    "sandbox-exec",
    "permissiondenied",
    "permission denied",
    "read-only file system",
];

/// The note to append to a failed sandboxed command's result, if its output looks blocked.
pub fn hint(output: &str) -> Option<&'static str> {
    let lower = output.to_ascii_lowercase();
    SIGNS.iter().any(|s| lower.contains(s)).then_some(
        "\n[Foyer: this command ran in the sandbox, which may have blocked it. The sandbox denies \
         writes outside the project and temporary folders, reading credentials, and starting a \
         sandbox inside it. If the command needs that, call run_command again with \
         \"sandbox\": false; the user is asked first.]",
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn blocked_output_gets_a_hint_and_ordinary_failures_do_not() {
        assert!(super::hint("sandbox_apply: Operation not permitted").is_some());
        assert!(super::hint("Error: PermissionDenied").is_some());
        assert!(super::hint("error[E0425]: cannot find value `x`").is_none());
    }
}
