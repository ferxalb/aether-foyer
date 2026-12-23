//! Presentation rows of a session, derived from its steps (no GPUI). A row is what the
//! virtualized list measures and draws as one item. Its key is built from the session's own
//! identifiers (step, request, item, call), never from list positions, and its revision changes
//! whenever what it draws may change height. Rows are derived per step, only for the steps that
//! new records touched.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use crate::work::markdown::{Block, Doc};
use crate::work::event::StepId;
use crate::work::session::Step;
use crate::work::turn::{CallState, Item, ToolCall, Turn};
use crate::work::turn_event::Authority;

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
    /// Component index in an immutable published call spec; one native list row each.
    RenderComponent(StepId, u32, u32),
    /// Routine read-only calls run in a row, folded into one line; its first call names it.
    TurnGroup(StepId, u32),
    /// A failed model request.
    TurnFailure(StepId, u32),
    /// The agents the turn started (only when it delegated).
    TurnAgents(StepId),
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
            | Self::RenderComponent(s, _, _)
            | Self::TurnCall(s, _)
            | Self::TurnGroup(s, _)
            | Self::TurnFailure(s, _)
            | Self::TurnAgents(s)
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

fn step_state_key(state: &crate::work::step::StepState) -> (u8, i32, &str) {
    use crate::work::step::StepState;
    match state {
        StepState::Running => (0, 0, ""),
        StepState::Succeeded => (1, 0, ""),
        StepState::Failed { code } => (2, *code, ""),
        StepState::Killed { signal } => (3, *signal, ""),
        StepState::Cancelled => (4, 0, ""),
        StepState::NotStarted { error } => (5, 0, error.as_str()),
        StepState::Interrupted { reason } => (6, 0, reason.name()),
        StepState::NotSent => (7, 0, ""),
        StepState::TurnEnded(outcome) => (8, 0, outcome.name()),
    }
}

fn turn_state_key(state: crate::work::turn::TurnState) -> (u8, &'static str) {
    use crate::work::turn::TurnState;
    match state {
        TurnState::Submitted => (0, ""),
        TurnState::Requesting => (1, ""),
        TurnState::Streaming => (2, ""),
        TurnState::AwaitingApproval => (3, ""),
        TurnState::Executing => (4, ""),
        TurnState::Continuing => (5, ""),
        TurnState::Ended(outcome) => (6, outcome.name()),
    }
}

fn call_state_key(state: &CallState) -> (u8, u8, bool, &str) {
    let auth = |a: Authority| match a {
        Authority::Policy => 0,
        Authority::User => 1,
        Authority::Auto => 2,
    };
    match state {
        CallState::Proposed => (0, 0, false, ""),
        CallState::Rejected(reason) => (1, 0, false, reason.as_str()),
        CallState::AwaitingApproval { binding } => (2, 0, false, binding.as_str()),
        CallState::Approved { binding } => (3, 0, false, binding.as_str()),
        CallState::Declined => (4, 0, false, ""),
        CallState::Running { authority } => (5, auth(*authority), false, ""),
        CallState::Done { authority, ok } => (6, auth(*authority), *ok, ""),
        CallState::Unknown(reason) => (7, 0, false, reason.as_str()),
        CallState::NotRun => (8, 0, false, ""),
    }
}

/// Lines a step shows in the log (a collapsed tail, or the expanded bound).
pub fn shown_lines(step: &Step, expanded: bool) -> usize {
    let limit = if expanded { super::super::steps::EXPANDED_LINES } else { super::super::steps::PREVIEW_LINES };
    step.output.len().min(limit)
}

/// The rows of a command or instruction step.
pub fn command_rows(step: &Step, expanded: bool) -> Vec<Row> {
    let id = step.id;
    let state = step_state_key(&step.state);
    let head = rev((state, step.cancel_requested, step.elided_bytes, step.exit.map(|e| (e.forced, e.lingering))));
    let mut rows = vec![Row { key: RowKey::StepHead(id), rev: head }];
    let shown = shown_lines(step, expanded);
    let total = step.output.len() + step.output.dropped();
    for chunk in 0..shown.div_ceil(OUTPUT_CHUNK) {
        rows.push(Row { key: RowKey::StepOutput(id, chunk as u32), rev: rev((total, shown, chunk)) });
    }
    let actions = rev((state, expanded, shown > 0, total > shown));
    rows.push(Row { key: RowKey::StepActions(id), rev: actions });
    rows
}

/// Calls this short or longer of routine work are folded into one line.
pub const GROUP_MIN: usize = 2;

/// A call the user does not need to see one by one: a read-only tool Foyer ran by policy and
/// that succeeded. Edits, commands, failures and anything waiting stay on their own line.
pub fn routine(call: &ToolCall) -> bool {
    matches!(call.name.as_str(), "read_file" | "list_files" | "search_text" | "git_status" | "git_diff")
        && matches!(call.state, CallState::Done { ok: true, authority: Authority::Policy })
}

/// The run of routine calls that starts with `first` (as folded by [`turn_rows`]).
pub fn group(turn: &Turn, first: u32) -> Vec<&ToolCall> {
    let mut out = Vec::new();
    for request in &turn.requests {
        for item in &request.items {
            match item {
                Item::Call(id) if *id == first || !out.is_empty() => match turn.call(*id) {
                    Some(call) if routine(call) => out.push(call),
                    _ if out.is_empty() => {}
                    _ => return out,
                },
                Item::Text { text, .. } if !out.is_empty() && !text.trim().is_empty() => return out,
                _ => {}
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    out
}

/// The rows of an agent turn. `output_of` gives a command step's shown-output fingerprint,
/// since a call row previews the output of the command it ran. `open` holds the first call of
/// each activity group the reader expanded.
pub fn turn_rows(
    step: StepId,
    turn: &Turn,
    docs: &mut Docs,
    open: &HashSet<u32>,
    output_of: impl Fn(StepId) -> u64,
) -> Vec<Row> {
    let mut rows = vec![Row { key: RowKey::TurnHead(step), rev: rev(turn_state_key(turn.state())) }];
    let mut run: Vec<Row> = Vec::new();
    let flush = |run: &mut Vec<Row>, rows: &mut Vec<Row>| {
        if run.len() >= GROUP_MIN
            && let RowKey::TurnCall(_, first) = run[0].key
        {
            let opened = open.contains(&first);
            rows.push(Row { key: RowKey::TurnGroup(step, first), rev: rev((run.len(), opened)) });
            if !opened {
                run.clear();
            }
        }
        rows.append(run);
    };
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
                    if !doc.blocks.is_empty() {
                        flush(&mut run, &mut rows);
                    }
                    block_rows(step, request.request, i as u32, doc, &mut rows);
                }
                Item::Call(id) => {
                    let Some(call) = turn.call(*id) else { continue };
                    if let Some(surface) = &call.surface {
                        flush(&mut run, &mut rows);
                        for &i in surface.roots() {
                            rows.push(Row { key: RowKey::RenderComponent(step, *id, i as u32), rev: surface.revision(i) });
                        }
                        continue;
                    }
                    let output = call.command.map(&output_of).unwrap_or(0);
                    let r = rev((call_state_key(&call.state), call.result.as_ref().map(|r| r.len()), output));
                    let row = Row { key: RowKey::TurnCall(step, *id), rev: r };
                    if routine(call) {
                        run.push(row);
                    } else {
                        flush(&mut run, &mut rows);
                        rows.push(row);
                    }
                }
            }
        }
        flush(&mut run, &mut rows);
        if let Some(f) = &request.failure
            && f.kind != "cancelled"
            && f.kind != "interrupted"
        {
            rows.push(Row { key: RowKey::TurnFailure(step, request.request), rev: rev(&f.message) });
        }
    }
    if !turn.agents.is_empty() {
        let state: Vec<_> = turn
            .agents
            .iter()
            .map(|a| (a.agent, a.end.as_ref().map(|e| (e.outcome.name(), e.requests, e.output_tokens))))
            .collect();
        rows.push(Row { key: RowKey::TurnAgents(step), rev: rev((state, turn.outcome.is_some())) });
    }
    let ending = turn.outcome.as_ref().map(|(o, r)| (o.name(), r.len()));
    let usage = turn.tree_usage();
    if ending.is_some() || usage.input.is_some() {
        rows.push(Row { key: RowKey::TurnEnd(step), rev: rev((ending, usage.input, usage.output, turn.agents.len())) });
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
            Block::Table { headers, alignments, rows: table_rows } => {
                let key = RowKey::TurnBlock { step, request, item, block: b as u32, part: 0 };
                let table_rev = rev((headers.len(), alignments, table_rows));
                rows.push(Row { key, rev: table_rev });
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
