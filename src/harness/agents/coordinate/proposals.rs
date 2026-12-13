//! Making, reading and applying proposals. Proposing changes nothing. Applying is not done here:
//! [`resolve_apply`] checks that a proposal is pending and fresh, and turns it into the ordinary
//! call, which the policy, the user's approval and the journal then handle exactly as they handle
//! the root agent's own edits and commands; [`note_outcome`] then learns what became of it.

use super::{DATA, Scope};
use crate::harness::agents::shared::disk;
use crate::harness::agents::shared::parse_id;
use crate::harness::agents::shared::parse_ids;
use crate::harness::agents::shared::proposals::{Body, Prints};
use crate::harness::tools::coord::{Op, ProposalOp, Submit};
use crate::harness::tools::paths::Root;
use crate::harness::tools::{self, Invocation, edit};
use crate::work::turn::Turn;

/// The current fingerprint of every file a pending edit names, read outside the tree's lock.
fn fresh(scope: &Scope, root: &Root) -> Prints {
    let paths = scope.tree.with_shared(|sh, _| sh.proposals.pending_paths());
    paths
        .into_iter()
        .map(|path| {
            let print = disk::print(root, &path);
            (path, print)
        })
        .collect()
}

pub(super) fn submit(scope: &Scope, submit: &Submit) -> Result<String, String> {
    let me = scope.me;
    let refused = |why: String| format!("Not proposed: {why}.");
    match submit {
        Submit::Edit {
            path,
            old_text,
            new_text,
            note,
        } => {
            let root = Root::new(&scope.tree.base.root)?;
            let prepared = edit::prepare(&root, path, old_text, new_text).map_err(refused)?;
            let (id, clash) = scope
                .tree
                .with_shared(|sh, _| -> Result<(u32, Vec<u32>), String> {
                    let text = (old_text.as_str(), new_text.as_str());
                    sh.proposals.submit_edit(me, note, &prepared, text)
                })
                .map_err(refused)?;
            let mut out = format!(
                "Proposed p{id}: edit {path}. Nothing was changed; the turn's own agent decides \
                 whether to apply it."
            );
            if !clash.is_empty() {
                let ids: Vec<String> = clash.iter().map(|c| format!("p{c}")).collect();
                out.push_str(&format!(
                    " It conflicts with {} (same file): only one of them can ever be applied.",
                    ids.join(", ")
                ));
            }
            Ok(out)
        }
        Submit::Command {
            command,
            timeout_secs,
            after,
            note,
        } => {
            let after = parse_ids('p', after).map_err(refused)?;
            let id = scope
                .tree
                .with_shared(|sh, _| -> Result<u32, String> {
                    let run = (command.as_str(), *timeout_secs);
                    sh.proposals.submit_command(me, note, run, &after)
                })
                .map_err(refused)?;
            Ok(format!(
                "Proposed p{id}: command. Nothing was run; the turn's own agent decides whether \
                 to apply it."
            ))
        }
    }
}

pub(super) fn run(scope: &Scope, op: &ProposalOp) -> Result<String, String> {
    let root = Root::new(&scope.tree.base.root)?;
    match op {
        ProposalOp::List => {
            let prints = fresh(scope, &root);
            let text = scope.tree.with_shared(|sh, _| sh.proposals.render(&prints));
            Ok(format!("{text}\n{DATA}"))
        }
        ProposalOp::Show { id } => {
            let id = parse_id('p', id)?;
            let prints = fresh(scope, &root);
            scope
                .tree
                .with_shared(|sh, _| -> Result<String, String> { sh.proposals.show(id, &prints) })
        }
        ProposalOp::Reject { id, reason } => {
            let id = parse_id('p', id)?;
            scope
                .tree
                .with_shared(|sh, _| -> Result<(), String> { sh.proposals.reject(id, reason) })
                .map_err(|why| format!("Not done: {why}."))?;
            Ok(format!("Rejected p{id}."))
        }
        ProposalOp::Apply { .. } => Err("Applying goes through the approval flow.".into()),
    }
}

/// The ordinary call that applying the proposal named by `invocation` means, if it is an
/// `apply` by the turn's own agent and the proposal is pending and fresh. `Ok(None)` for any
/// other call; `Err` is why nothing runs (a stale proposal is refused here).
pub(crate) fn resolve_apply(
    scope: Option<&Scope>,
    invocation: &Invocation,
) -> Result<Option<Invocation>, String> {
    let Invocation::Coord(Op::Proposals(ProposalOp::Apply { id })) = invocation else {
        return Ok(None);
    };
    let Some(scope) = scope.filter(|s| s.is_root()) else {
        return Err("Not run: only the turn's own agent applies proposals.".into());
    };
    let refused = |why: String| format!("Not run: {why}");
    let id = parse_id('p', id).map_err(refused)?;
    let root = Root::new(&scope.tree.base.root).map_err(refused)?;
    let prints = fresh(scope, &root);
    scope
        .tree
        .with_shared(|sh, _| -> Result<Option<Invocation>, String> {
            let p = sh.proposals.check(id, &prints).map_err(refused)?;
            Ok(Some(match &p.body {
                Body::Edit {
                    path,
                    old_text,
                    new_text,
                    ..
                } => Invocation::EditFile {
                    path: path.clone(),
                    old_text: old_text.clone(),
                    new_text: new_text.clone(),
                },
                Body::Command {
                    command,
                    timeout_secs,
                    ..
                } => Invocation::RunCommand {
                    command: command.clone(),
                    timeout_secs: *timeout_secs,
                    sandbox: true,
                },
            }))
        })
}

/// Learns what became of call `call` of the turn if it applied a proposal, so what was applied
/// is exactly what the root's journal recorded.
pub(crate) fn note_outcome(scope: Option<&Scope>, turn: &Turn, call: u32) {
    let Some(scope) = scope.filter(|s| s.is_root()) else {
        return;
    };
    let Some(c) = turn.call(call) else { return };
    let Ok(Invocation::Coord(Op::Proposals(ProposalOp::Apply { id }))) =
        tools::parse(&c.name, &c.input)
    else {
        return;
    };
    let Ok(id) = parse_id('p', &id) else { return };
    let state = c.state.clone();
    scope
        .tree
        .with_shared(|sh, _| sh.proposals.settle(id, &state));
}
