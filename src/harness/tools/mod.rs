//! Foyer's native tools. The model proposes; [`parse`] validates the input against the tool's
//! schema (unknown fields, missing fields and wrong types are rejected, never guessed); the
//! policy decides; only then does an adapter here run.
//!
//! Every path is confined to the project root ([`paths`]). Results are bounded text the model
//! reads ([`RESULT_LIMIT`]); large content is cut with an explicit marker.

pub mod edit;
pub mod files;
pub mod git;
mod parse;
pub mod paths;

#[cfg(test)]
mod tests;

use serde_json::json;

use super::provider::ToolSpec;
pub use parse::parse;

/// Largest tool result sent to the model, in bytes.
pub const RESULT_LIMIT: usize = 24 * 1024;

/// What running a tool can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Reads project files or repository state; changes nothing.
    ReadOnly,
    /// Writes one project file.
    Edit,
    /// Runs a shell command with the user's permissions: anything is possible.
    Shell,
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
    },
    EditFile {
        path: String,
        old_text: String,
        new_text: String,
    },
    RunCommand {
        command: String,
        timeout_secs: u32,
    },
    GitStatus,
    GitDiff {
        path: Option<String>,
        staged: bool,
    },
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
            _ => Vec::new(),
        }
    }

    pub fn effect(&self) -> Effect {
        match self {
            Self::EditFile { .. } => Effect::Edit,
            Self::RunCommand { .. } => Effect::Shell,
            _ => Effect::ReadOnly,
        }
    }
}

/// Bounds `text` to [`RESULT_LIMIT`], keeping its head and tail with a marker between.
pub fn bounded(text: &str) -> String {
    if text.len() <= RESULT_LIMIT {
        return text.to_string();
    }
    let half = RESULT_LIMIT / 2;
    let mut head = half;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - half;
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    let cut = tail - head;
    format!(
        "{}\n[… {cut} bytes not shown …]\n{}",
        &text[..head],
        &text[tail..]
    )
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
            description: "List files and folders under a project folder (default: the project root), up to `depth` levels (1-4, default 2). Skips .git.",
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
            description: "Search project text files for a literal, case-sensitive string. Returns up to 100 matches as path:line: text. Skips .git, binary and large files.",
            schema: object(
                json!({"query": {"type": "string"}, "path": path}),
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
            description: "Run a shell command in the project root with the user's permissions (no terminal, no input). The user must allow each command. Returns the exit status and output (head and tail if long). `timeout_secs` defaults to 120 (max 600).",
            schema: object(
                json!({"command": {"type": "string"}, "timeout_secs": {"type": "integer"}}),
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
