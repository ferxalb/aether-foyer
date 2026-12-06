//! Posting and reading shared evidence. The quote and the cited lines are checked against the
//! file when it is posted, and the lines are compared with the file again whenever the evidence is
//! listed, so a reader sees what is still true of the code and who said so.

use std::collections::HashMap;

use super::{DATA, Scope};
use crate::harness::agents::shared::disk;
use crate::harness::agents::shared::evidence::{Item, Now, excerpt, key, render};
use crate::harness::tools::coord::EvidenceOp;
use crate::harness::tools::edit::fingerprint;
use crate::harness::tools::paths::Root;

pub(super) fn run(scope: &Scope, op: &EvidenceOp) -> Result<String, String> {
    let root = Root::new(&scope.tree.base.root)?;
    match op {
        EvidenceOp::Post {
            path,
            start,
            end,
            claim,
            quote,
        } => {
            let text = disk::text(&root, path).map_err(|e| format!("Not posted: {e}."))?;
            let cited = excerpt(&text, *start, *end).map_err(|e| format!("Not posted: {e}."))?;
            let quoted = match quote {
                Some(q) if cited.contains(q.as_str()) => true,
                Some(_) => {
                    return Err(format!(
                        "Not posted: the quote does not appear in {path} lines {start}-{end}."
                    ));
                }
                None => false,
            };
            let item = Item {
                author: scope.me,
                path: path.clone(),
                start: *start,
                end: *end,
                claim: claim.clone(),
                quoted,
                lines: fingerprint(cited.as_bytes()),
            };
            let id = scope
                .tree
                .with_shared(|sh, _| -> Result<u32, String> { sh.evidence.post(item) })
                .map_err(|why| format!("Not posted: {why}."))?;
            Ok(format!(
                "Posted e{id} ({path}:{start}-{end}{}).",
                if quoted { ", quote verified" } else { "" }
            ))
        }
        EvidenceOp::List => {
            let items = scope.tree.with_shared(|sh, _| sh.evidence.items());
            let mut now: HashMap<String, Now> = HashMap::new();
            for item in &items {
                now.entry(key(item)).or_insert_with(|| current(&root, item));
            }
            Ok(format!("{}\n{DATA}", render(&items, &now)))
        }
    }
}

/// The fingerprint of the cited lines as they are now.
fn current(root: &Root, item: &Item) -> Now {
    let text = disk::text(root, &item.path)?;
    let lines = excerpt(&text, item.start, item.end).map_err(|_| {
        format!(
            "{} no longer has lines {}-{}",
            item.path, item.start, item.end
        )
    })?;
    Ok(fingerprint(lines.as_bytes()))
}
