//! Presentation rows of a session, derived from its steps (no GPUI). A row is what the
//! virtualized list measures and draws as one item. Its key is built from the session's own
//! identifiers (step, request, item, call), never from list positions, and its revision changes
//! whenever what it draws may change height. Rows are derived per step, only for the steps that
//! new records touched.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::work::markdown::{Block, Doc};
use crate::work::event::StepId;
use crate::work::session::Step;
use crate::work::turn::{Item, Turn};

/// Output lines per row: a long expanded output is several rows, never one huge element.
pub const OUTPUT_CHUNK: usize = 50;
/// Code lines per row of a long code block.
pub const CODE_CHUNK: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    /// A command or recorded instruction: its line, state and explanation.
    StepHead(StepId),
    /// Lines `chunk * OUTPUT_CHUNK ..` of the step's shown output.
    StepOutput(StepId, u32),
    StepActions(StepId),
    TurnHead(StepId),
    /// Block `block` (and code chunk `part`) of text item `item` of model request `request`.
    TurnBlock { step: StepId, request: u32, item: u32, block: u32, part: u32 },
    TurnCall(StepId, u32),
    /// A failed model request.
    TurnFailure(StepId, u32),
    /// The turn's ending note and usage footer.
    TurnEnd(StepId),
}

impl RowKey {
    pub fn step(self) -> StepId {
        match self {
            Self::StepHead(s)
            | Self::StepOutput(s, _)
            | Self::StepActions(s)
            | Self::TurnHead(s)
            | Self::TurnCall(s, _)
            | Self::TurnFailure(s, _)
            | Self::TurnEnd(s) => s,
            Self::TurnBlock { step, .. } => step,
        }
    }

    /// The first row of a step is set apart from the previous step.
    pub fn starts_step(self) -> bool {
        matches!(self, Self::StepHead(_) | Self::TurnHead(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: RowKey,
    pub rev: u64,
}

/// Parsed Markdown of a turn's text items, by (request, item). Text only grows while a turn
/// streams, so each update parses from the item's last block.
pub type Docs = HashMap<(u32, u32), Doc>;

fn rev(parts: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// Lines a step shows in the log (a collapsed tail, or the expanded bound).
pub fn shown_lines(step: &Step, expanded: bool) -> usize {
    let limit = if expanded { super::super::steps::EXPANDED_LINES } else { super::super::steps::PREVIEW_LINES };
    step.output.len().min(limit)
}

/// The rows of a command or instruction step.
pub fn command_rows(step: &Step, expanded: bool) -> Vec<Row> {
    let id = step.id;
    let state = format!("{:?}", step.state);
    let head = rev((&state, step.cancel_requested, step.elided_bytes, step.exit.map(|e| (e.forced, e.lingering))));
    let mut rows = vec![Row { key: RowKey::StepHead(id), rev: head }];
    let shown = shown_lines(step, expanded);
    let total = step.output.len() + step.output.dropped();
    for chunk in 0..shown.div_ceil(OUTPUT_CHUNK) {
        rows.push(Row { key: RowKey::StepOutput(id, chunk as u32), rev: rev((total, shown, chunk)) });
    }
    let actions = rev((&state, expanded, shown > 0, total > shown));
    rows.push(Row { key: RowKey::StepActions(id), rev: actions });
    rows
}

/// The rows of an agent turn. `output_of` gives a command step's shown-output fingerprint,
/// since a call row previews the output of the command it ran.
pub fn turn_rows(step: StepId, turn: &Turn, docs: &mut Docs, output_of: impl Fn(StepId) -> u64) -> Vec<Row> {
    let mut rows = vec![Row { key: RowKey::TurnHead(step), rev: rev(format!("{:?}", turn.state())) }];
    for request in &turn.requests {
        for (i, item) in request.items.iter().enumerate() {
            match item {
                Item::Text { text, .. } => {
                    let doc = docs.entry((request.request, i as u32)).or_default();
                    let before = doc.parsed_bytes;
                    doc.update(text);
                    super::super::frame_stats::add(
                        super::super::frame_stats::Counter::MarkdownBytes,
                        (doc.parsed_bytes - before) as u64,
                    );
                    block_rows(step, request.request, i as u32, doc, &mut rows);
                }
                Item::Call(id) => {
                    let Some(call) = turn.call(*id) else { continue };
                    let output = call.command.map(&output_of).unwrap_or(0);
                    let r = rev((format!("{:?}", call.state), call.result.as_ref().map(|r| r.len()), output));
                    rows.push(Row { key: RowKey::TurnCall(step, *id), rev: r });
                }
            }
        }
        if let Some(f) = &request.failure
            && f.kind != "cancelled"
            && f.kind != "interrupted"
        {
            rows.push(Row { key: RowKey::TurnFailure(step, request.request), rev: rev(&f.message) });
        }
    }
    let ending = turn.outcome.as_ref().map(|(o, r)| (format!("{o:?}"), r.len()));
    if ending.is_some() || turn.usage().input.is_some() {
        rows.push(Row { key: RowKey::TurnEnd(step), rev: rev((ending, turn.usage().input)) });
    }
    rows
}

fn block_rows(step: StepId, request: u32, item: u32, doc: &Doc, rows: &mut Vec<Row>) {
    for (b, block) in doc.blocks.iter().enumerate() {
        let size = match block {
            Block::Code { lines, closed, .. } => {
                for part in 0..lines.len().div_ceil(CODE_CHUNK).max(1) {
                    let shown = lines.len().saturating_sub(part * CODE_CHUNK).min(CODE_CHUNK);
                    let key = RowKey::TurnBlock { step, request, item, block: b as u32, part: part as u32 };
                    rows.push(Row { key, rev: rev((shown, *closed, part)) });
                }
                continue;
            }
            Block::Heading { text, .. } | Block::Paragraph(text) | Block::Quote(text) => text.len(),
            Block::Item { text, .. } => text.len(),
            Block::Rule => 0,
        };
        let key = RowKey::TurnBlock { step, request, item, block: b as u32, part: 0 };
        rows.push(Row { key, rev: size as u64 });
    }
}
