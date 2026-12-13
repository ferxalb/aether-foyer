//! The agent tools the model sees (`spawn_agent`, `agent_status`, `await_agent`,
//! `cancel_agent`), and where they are authorized and run.

use std::time::Duration;

use serde_json::json;

use super::{ROOT, Scope, coordinate, name, parse_name, record, runner};
use crate::harness::journal::Recorder;
use crate::harness::provider::{Cancel, ToolSpec};
use crate::harness::tools::coord::{self, Op};
use crate::harness::tools::{self, Invocation};

fn object(props: serde_json::Value, required: &[&str]) -> serde_json::Value {
    json!({"type": "object", "properties": props, "required": required,
        "additionalProperties": false})
}

fn delegation_specs() -> Vec<ToolSpec> {
    let agent = json!({"type": "string", "description": "An agent's name, such as a1."});
    vec![
        ToolSpec {
            name: "spawn_agent",
            description: "Start a read-only sub-agent on one self-contained task and return at once with its name. It works in parallel in its own empty context (it sees none of this conversation: put everything it needs in `task`), may read and search the project, and can never edit files or run commands. Collect its answer with await_agent. Do small, sequential or quick tasks yourself: start an agent only for work that is independent of your next step, can run in parallel, or would fill your own context. Agents share this turn's budget, so give each a narrow task; `max_requests` and `max_calls` can only lower what it is given. A start that does not fit the limits is refused with the reason.",
            schema: object(
                json!({"task": {"type": "string"}, "max_requests": {"type": "integer"},
                    "max_calls": {"type": "integer"}}),
                &["task"],
            ),
        },
        ToolSpec {
            name: "agent_status",
            description: "Show the state and charged budget of one agent you started, or of all of them.",
            schema: object(json!({"agent": agent}), &[]),
        },
        ToolSpec {
            name: "await_agent",
            description: "Wait for an agent you started to end and return how it ended and its answer, or report that it still runs after `timeout_secs` (default 60, max 600).",
            schema: object(
                json!({"agent": agent, "timeout_secs": {"type": "integer"}}),
                &["agent"],
            ),
        },
        ToolSpec {
            name: "cancel_agent",
            description: "Stop an agent you started, and every agent it started.",
            schema: object(json!({"agent": agent}), &["agent"]),
        },
    ]
}

/// The tool schemas an agent is shown: without a tree, exactly Foyer's own tools; in a tree,
/// the ones its capability shows, plus the agent tools while its depth allows starting agents.
pub(crate) fn visible(scope: Option<&Scope>) -> Vec<ToolSpec> {
    let mut specs = tools::specs();
    if let Some(s) = scope {
        let capability = s.tree.capability(s.me);
        specs.retain(|t| capability.shows(t.name));
        if s.tree.limits.restricted {
            specs.retain(|t| !matches!(t.name, "git_status" | "git_diff"));
        }
        if s.tree.can_delegate(s.me) {
            let mut delegation = delegation_specs();
            offer_routes(&mut delegation, &s.tree.base.routing.names());
            specs.extend(delegation);
        }
        specs.extend(coord::specs(s.is_root()));
    }
    specs
}

/// Lets `spawn_agent` name one of the routes the caller configured. Without routes the schema is
/// the one it always was.
fn offer_routes(specs: &mut [ToolSpec], routes: &[&str]) {
    if routes.is_empty() {
        return;
    }
    if let Some(spawn) = specs.iter_mut().find(|s| s.name == "spawn_agent") {
        spawn.schema["properties"]["route"] = json!({"type": "string", "enum": routes,
            "description": "Optional. The model route for this agent; omit to inherit yours."});
    }
}

/// Whether the agent making a call may make it, checked when the call is made and again by
/// [`run`]. `Err` is what the model reads.
pub(crate) fn permits(scope: Option<&Scope>, tool: &str, call: &Invocation) -> Result<(), String> {
    let Some(s) = scope else {
        return if call.delegation() || call.coordination() {
            Err("Not run: agents are not enabled for this turn.".into())
        } else {
            Ok(())
        };
    };
    if s.tree.limits.restricted && matches!(call, Invocation::GitStatus | Invocation::GitDiff { .. }) {
        return Err("Not run: Git inspection requires project trust.".into());
    }
    if !s.tree.capability(s.me).permits(call) {
        return Err(match call {
            Invocation::Coord(op) if op.descendant_only() => "Not run: the turn's own agent edits \
                and runs commands directly; proposals are for its sub-agents."
                .into(),
            Invocation::Coord(op) if op.root_only() => format!(
                "Not run: only the turn's own agent applies or rejects proposals and verifies tasks; {} \
                 may only read them.",
                name(s.me)
            ),
            _ => format!(
                "Not run: agent {} is read-only and may not use `{tool}`.",
                name(s.me)
            ),
        });
    }
    if call.delegation() && !s.tree.can_delegate(s.me) {
        return Err(format!(
            "Not run: agent {} is at the tree's depth limit and cannot use agents.",
            name(s.me)
        ));
    }
    Ok(())
}

fn target(text: &str) -> Result<u32, String> {
    parse_name(text).ok_or_else(|| format!("`{text}` is not an agent name (use a1, a2, ...)."))
}

/// Runs an agent tool for the agent in `scope`; `call` is that agent's own call number. The
/// inner `Err` is a refusal the model reads; the outer one is a journal refusal.
pub(crate) fn run(
    scope: &Scope,
    call: u32,
    invocation: &Invocation,
    rec: &mut Recorder,
    cancel: &Cancel,
) -> Result<Result<String, String>, String> {
    if let Err(why) = permits(Some(scope), "agent tool", invocation) {
        return Ok(Err(why));
    }
    let (tree, me) = (&scope.tree, scope.me);
    let mut result = match invocation {
        Invocation::SpawnAgent {
            task,
            max_requests,
            max_calls,
            route,
        } => match tree.reserve_child(
            me,
            call,
            task,
            (*max_requests, *max_calls),
            route.as_deref(),
        ) {
            Err(why) => Err(format!("Not started: {why}.")),
            Ok(id) => match runner::start(tree, id) {
                Err(why) => Err(format!("Not started: {why}.")),
                Ok(()) => Ok(format!(
                    "Started agent {} (read-only). Collect its answer with await_agent.",
                    name(id)
                )),
            },
        },
        Invocation::AgentStatus { agent } => match agent.as_deref().map(target).transpose() {
            Ok(t) => tree.status(me, t),
            Err(e) => Err(e),
        },
        Invocation::AwaitAgent {
            agent,
            timeout_secs,
        } => target(agent).and_then(|t| {
            tree.await_agent(me, t, Duration::from_secs(u64::from(*timeout_secs)), cancel)
        }),
        Invocation::CancelAgent { agent } => target(agent).and_then(|t| tree.cancel_agent(me, t)),
        Invocation::Coord(op) => coordinate::run(scope, op),
        _ => Err("This is not an agent tool.".into()),
    };
    // Messages are never pushed into a conversation; the agent is told one is waiting and reads
    // it as a tool result of its own, appended like any other.
    if !matches!(invocation, Invocation::Coord(Op::Inbox))
        && let Ok(text) = &mut result
    {
        let waiting = coordinate::unread(scope);
        if waiting > 0 {
            text.push_str(&format!(
                "\n[{waiting} unread agent message(s): read them with agent_inbox.]"
            ));
        }
    }
    if me == ROOT {
        record::sync(scope, rec)?;
    }
    Ok(result)
}
