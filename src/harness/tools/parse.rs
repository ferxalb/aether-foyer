//! Tool input validation against each tool's schema. Strict: an unknown tool, an unknown field,
//! a missing required field, a wrong type or a value out of range is an error the model reads,
//! and nothing runs.

use serde_json::{Map, Value};

use super::{Invocation, coord, search};

struct Input<'a> {
    tool: &'a str,
    map: &'a Map<String, Value>,
}

impl Input<'_> {
    fn only(&self, allowed: &[&str]) -> Result<(), String> {
        match self.map.keys().find(|k| !allowed.contains(&k.as_str())) {
            Some(k) => Err(format!("{}: unknown field `{k}`", self.tool)),
            None => Ok(()),
        }
    }

    fn string(&self, key: &str) -> Result<Option<String>, String> {
        match self.map.get(key) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(format!("{}: `{key}` must be a string", self.tool)),
        }
    }

    fn required(&self, key: &str) -> Result<String, String> {
        self.string(key)?
            .ok_or_else(|| format!("{}: `{key}` is required", self.tool))
    }

    fn int(&self, key: &str, default: u32, range: (u32, u32)) -> Result<u32, String> {
        let value = match self.map.get(key) {
            None => return Ok(default),
            Some(v) => v.as_u64().and_then(|n| u32::try_from(n).ok()),
        };
        value
            .filter(|n| (range.0..=range.1).contains(n))
            .ok_or_else(|| {
                format!(
                    "{}: `{key}` must be an integer from {} to {}",
                    self.tool, range.0, range.1
                )
            })
    }

    fn bool(&self, key: &str) -> Result<bool, String> {
        match self.map.get(key) {
            None => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(format!("{}: `{key}` must be true or false", self.tool)),
        }
    }
}

/// Validates a proposed call. `Err` is what the model is told.
pub fn parse(tool: &str, input: &Value) -> Result<Invocation, String> {
    let Value::Object(map) = input else {
        return Err(format!("{tool}: the input must be a JSON object"));
    };
    let i = Input { tool, map };
    let path = || Ok::<_, String>(i.string("path")?.unwrap_or_else(|| ".".into()));
    Ok(match tool {
        "render_visualization" => {
            crate::work::universal::Surface::parse(input)?;
            Invocation::RenderVisualization
        }
        "list_files" => {
            i.only(&["path", "depth"])?;
            Invocation::ListFiles {
                path: path()?,
                depth: i.int("depth", 2, (1, 4))?,
            }
        }
        "read_file" => {
            i.only(&["path", "start", "lines"])?;
            Invocation::ReadFile {
                path: i.required("path")?,
                start: i.int("start", 1, (1, u32::MAX))?,
                lines: i.int("lines", 400, (1, 2000))?,
            }
        }
        "search_text" => {
            i.only(&[
                "query",
                "path",
                "ignore_case",
                "regex",
                "glob",
                "context_lines",
                "max_matches",
            ])?;
            let query = i.required("query")?;
            if query.is_empty() || query.contains('\n') {
                return Err("search_text: `query` must be one non-empty line".into());
            }
            let glob = i.string("glob")?;
            if glob
                .as_deref()
                .is_some_and(|g| g.trim().is_empty() || g.contains('\n'))
            {
                return Err("search_text: `glob` must be one non-empty line".into());
            }
            Invocation::SearchText {
                query,
                path: path()?,
                options: search::Options {
                    ignore_case: i.bool("ignore_case")?,
                    regex: i.bool("regex")?,
                    glob,
                    context_lines: i.int("context_lines", 0, (0, search::MAX_CONTEXT as u32))?
                        as usize,
                    max_matches: i.int(
                        "max_matches",
                        search::MAX_MATCHES as u32,
                        (1, search::MAX_MATCHES as u32),
                    )? as usize,
                },
            }
        }
        "edit_file" => {
            i.only(&["path", "old_text", "new_text"])?;
            Invocation::EditFile {
                path: i.required("path")?,
                old_text: i.required("old_text")?,
                new_text: i.required("new_text")?,
            }
        }
        "run_command" => {
            i.only(&["command", "timeout_secs", "sandbox"])?;
            let command = i.required("command")?;
            if command.trim().is_empty() || command.contains('\0') {
                return Err("run_command: `command` must not be empty".into());
            }
            Invocation::RunCommand {
                command,
                timeout_secs: i.int("timeout_secs", 120, (1, 600))?,
                sandbox: i.map.get("sandbox").is_none() || i.bool("sandbox")?,
            }
        }
        "git_status" => {
            i.only(&[])?;
            Invocation::GitStatus
        }
        "git_diff" => {
            i.only(&["path", "staged"])?;
            Invocation::GitDiff {
                path: i.string("path")?,
                staged: i.bool("staged")?,
            }
        }
        "spawn_agent" => {
            i.only(&["task", "max_requests", "max_calls", "route"])?;
            let task = i.required("task")?;
            if task.trim().is_empty() || task.len() > 8000 {
                return Err("spawn_agent: `task` must be 1 to 8000 bytes".into());
            }
            let optional = |key: &str| {
                i.map
                    .contains_key(key)
                    .then(|| i.int(key, 1, (1, 1000)))
                    .transpose()
            };
            Invocation::SpawnAgent {
                task,
                max_requests: optional("max_requests")?,
                max_calls: optional("max_calls")?,
                route: i.string("route")?,
            }
        }
        "agent_status" => {
            i.only(&["agent"])?;
            Invocation::AgentStatus {
                agent: i.string("agent")?,
            }
        }
        "await_agent" => {
            i.only(&["agent", "timeout_secs"])?;
            Invocation::AwaitAgent {
                agent: i.required("agent")?,
                timeout_secs: i.int("timeout_secs", 60, (1, 600))?,
            }
        }
        "cancel_agent" => {
            i.only(&["agent"])?;
            Invocation::CancelAgent {
                agent: i.required("agent")?,
            }
        }
        other => {
            return coord::parse(other, input)
                .unwrap_or_else(|| Err(format!("There is no tool named `{other}`.")))
                .map(Invocation::Coord);
        }
    })
}
