//! What an agent may do. Checked when a call runs ([`super::permits`]), not only through the
//! schemas the agent is shown.

use crate::harness::tools::Invocation;

/// The tools a read-only agent may use (their names, for the schemas it is shown). It must
/// agree with [`Capability::permits`]; a test holds them together.
pub(super) const READ_TOOLS: [&str; 5] = [
    "list_files",
    "read_file",
    "search_text",
    "git_status",
    "git_diff",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// The turn's own agent: everything the policy allows, asking the user where it says so.
    Full,
    /// Reads of the project and repository state, and the agent tools. No edits, no commands,
    /// no visualizations. Every descendant has exactly this, whatever its parent has.
    ReadOnly,
}

impl Capability {
    pub fn permits(self, invocation: &Invocation) -> bool {
        match (self, invocation) {
            // The turn's own agent edits directly; it has no use for proposing.
            (Self::Full, Invocation::Coord(op)) => !op.descendant_only(),
            (Self::Full, _) => true,
            // Descendants coordinate and propose, but never apply or reject a proposal.
            (Self::ReadOnly, Invocation::Coord(op)) => !op.root_only(),
            (Self::ReadOnly, _) => invocation.parallel_safe() || invocation.delegation(),
        }
    }

    pub fn shows(self, tool: &str) -> bool {
        match self {
            Self::Full => true,
            Self::ReadOnly => READ_TOOLS.contains(&tool),
        }
    }

    /// The capability of an agent this one starts: never more than read-only (for now).
    pub fn for_child(self) -> Self {
        Self::ReadOnly
    }
}
