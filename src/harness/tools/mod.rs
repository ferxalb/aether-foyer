//! Foyer's native tools. The model proposes; [`parse`] validates the input against the tool's
//! schema (unknown fields, missing fields and wrong types are rejected, never guessed); the
//! policy decides; only then does an adapter here run.
//!
//! Every path is confined to the project root ([`paths`]). Results are bounded text the model
//! reads ([`RESULT_LIMIT`]); large content is cut with an explicit marker.

mod bound;
mod context;
pub mod coord;
mod coord_specs;
pub mod edit;
mod excerpt;
pub mod files;
pub mod git;
pub mod ordered;
mod parse;
pub mod paths;
pub mod search;
mod sensitive;
mod walked;

#[cfg(test)]
mod context_tests;
#[cfg(test)]
mod coord_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod tests;

use serde_json::json;

use super::provider::ToolSpec;
pub use bound::{RESULT_LIMIT, bounded};
pub use parse::parse;

/// What running a tool can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Reads project files or repository state; changes nothing.
    ReadOnly,
    /// Writes one project file.
    Edit,
    /// Runs a shell command with the user's permissions: anything is possible.
    Shell,
    /// Starts, observes or stops sub-agents of the turn (cut 005.4.1). It changes nothing
    /// itself; what a sub-agent may do is bounded by its own capability and budget.
    Delegate,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Invocation {
    RenderVisualization,
    ListFiles {
        path: String,
        depth: u32,
    },
    ReadFile {
        path: String,
        start: u32,
        lines: u32,
    },
    SearchText {
        query: String,
        path: String,
        options: search::Options,
    },
    EditFile {
        path: String,
        old_text: String,
        new_text: String,
    },
    RunCommand {
        command: String,
        timeout_secs: u32,
        /// `false` when the model asked to run outside the sandbox (the user is always asked).
        sandbox: bool,
    },
    GitStatus,
    GitDiff {
        path: Option<String>,
        staged: bool,
    },
    SpawnAgent {
        task: String,
        max_requests: Option<u32>,
        max_calls: Option<u32>,
        /// A configured route for the agent's model (cut 005.4.2); `None` inherits.
        route: Option<String>,
    },
    AgentStatus {
        agent: Option<String>,
    },
    AwaitAgent {
        agent: String,
        timeout_secs: u32,
    },
    CancelAgent {
        agent: String,
    },
    /// A coordination tool of an agent tree (cut 005.4.2).
    Coord(coord::Op),
}

impl Invocation {
    /// The project paths this call names (each must resolve inside the project).
    pub fn paths(&self) -> Vec<&str> {
        match self {
            Self::ListFiles { path, .. }
            | Self::ReadFile { path, .. }
            | Self::SearchText { path, .. }
            | Self::EditFile { path, .. } => vec![path],
            Self::GitDiff {
                path: Some(path), ..
            } => vec![path],
            Self::Coord(op) => op.paths(),
            _ => Vec::new(),
        }
    }

    /// Whether the call may run beside other such calls (cut 005.3.2). Like Codex's
    /// `supports_parallel_tool_calls`, this is fixed per tool: only reads of project files and
    /// repository state, which change nothing (git runs with optional locks off). Everything
    /// else, including `render_visualization`, is a serial barrier.
    pub fn parallel_safe(&self) -> bool {
        matches!(
            self,
            Self::ListFiles { .. }
                | Self::ReadFile { .. }
                | Self::SearchText { .. }
                | Self::GitStatus
                | Self::GitDiff { .. }
        )
    }

    /// Whether this is one of the agent tools (cut 005.4.1).
    pub fn delegation(&self) -> bool {
        matches!(
            self,
            Self::SpawnAgent { .. }
                | Self::AgentStatus { .. }
                | Self::AwaitAgent { .. }
                | Self::CancelAgent { .. }
        )
    }

    /// Whether this is a coordination tool (cut 005.4.2): messages, tasks, evidence, proposals.
    pub fn coordination(&self) -> bool {
        matches!(self, Self::Coord(_))
    }

    pub fn effect(&self) -> Effect {
        if self.delegation() || self.coordination() {
            return Effect::Delegate;
        }
        match self {
            Self::EditFile { .. } => Effect::Edit,
            Self::RunCommand { .. } => Effect::Shell,
            _ => Effect::ReadOnly,
        }
    }
}

pub fn specs() -> Vec<ToolSpec> {
    let object = |props: serde_json::Value, required: &[&str]| {
        json!({"type": "object", "properties": props, "required": required,
            "additionalProperties": false})
    };
    let path = json!({"type": "string", "description": "Relative to the project root."});
    vec![
        ToolSpec {
            name: "render_visualization",
            description: "Show an interactive native visualization inline. Version 1: flat Number controls bind to state paths (/name), Metric and Bar values bind to a state path or {multiply:[path,path]}. Number controls update dependent values locally without model requests. Bar max defines its scale. Only presentation: no code, tools, URLs or execution actions. Use at most 24 components and 16 numeric state values; all paths must exist. Example: state {\"/hours\":20,\"/rate\":75}, a Number bound to /hours and a Metric with value {\"multiply\":[\"/hours\",\"/rate\"]}.",
            schema: crate::work::universal::schema(),
        },
        ToolSpec {
            name: "list_files",
            description: "List files and folders under a project folder (default: the project root), up to `depth` levels (1-4, default 2). Skips .git and paths the repository excludes (.gitignore, .ignore, .git/info/exclude).",
            schema: object(json!({"path": path, "depth": {"type": "integer"}}), &[]),
        },
        ToolSpec {
            name: "read_file",
            description: "Read a UTF-8 text file of the project. Returns numbered lines starting at `start` (1-based, default 1), at most `lines` (default 400, max 2000) and at most 24 KiB.",
            schema: object(
                json!({"path": path, "start": {"type": "integer"}, "lines": {"type": "integer"}}),
                &["path"],
            ),
        },
        ToolSpec {
            name: "search_text",
            description: "Search the project's text files under `path` (default: the project root) for a literal, case-sensitive string, or a regular expression with `regex: true`. `ignore_case: true` ignores case. `glob` limits the files searched (gitignore syntax relative to `path`, e.g. `*.rs`; a leading `!` excludes). Follows the repository's exclusions (.gitignore, .ignore, .git/info/exclude) and skips .git, binary files, symlinks and files over 1 MiB. Returns up to 100 matching lines as path:line: text, then one status line: [complete: …] when every eligible file was searched, or [incomplete: …] with why (match, file, byte or result size limit; files too large or unreadable). `context_lines` (0-10, default 0) also shows that many lines before and after each match, as path-line- text, merging overlapping excerpts and separating the others with --; prefer it to reading files only to see the code around a match. `max_matches` (1-100, default 100) stops after fewer matches. A line over 300 characters is shown around its match, with … where it is cut.",
            schema: object(
                json!({"query": {"type": "string"}, "path": path,
                    "ignore_case": {"type": "boolean"}, "regex": {"type": "boolean"},
                    "glob": {"type": "string"}, "context_lines": {"type": "integer"},
                    "max_matches": {"type": "integer"}}),
                &["query"],
            ),
        },
        ToolSpec {
            name: "edit_file",
            description: "Replace `old_text` with `new_text` in one project file. `old_text` must occur exactly once. An empty `old_text` creates a new file that must not exist yet. The user sees the exact diff and must allow it; the file must not change in between.",
            schema: object(
                json!({"path": path, "old_text": {"type": "string"}, "new_text": {"type": "string"}}),
                &["path", "old_text", "new_text"],
            ),
        },
        ToolSpec {
            name: "run_command",
            description: "Run a shell command in the project root (no terminal, no input), in a sandbox unless the user turned it off. The user allows each command, or auto mode does. Returns the exit status and output (head and tail if long). `timeout_secs` defaults to 120 (max 600). If the sandbox blocked something the command needs, run it again with `sandbox: false`; the user is always asked for that.",
            schema: object(
                json!({"command": {"type": "string"}, "timeout_secs": {"type": "integer"}, "sandbox": {"type": "boolean"}}),
                &["command"],
            ),
        },
        ToolSpec {
            name: "git_status",
            description: "Show the repository's changed and untracked files (git status --short). Repository hooks and external programs are disabled.",
            schema: object(json!({}), &[]),
        },
        ToolSpec {
            name: "git_diff",
            description: "Show uncommitted changes (git diff), optionally for one path, or the staged changes. Repository hooks and external diff programs are disabled.",
            schema: object(json!({"path": path, "staged": {"type": "boolean"}}), &[]),
        },
    ]
}
