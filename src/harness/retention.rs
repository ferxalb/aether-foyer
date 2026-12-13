//! What survives when earlier context is no longer sent: turns left out by the window
//! (`context_window.rs`) or covered by a provider's native compaction (`projector.rs`).
//!
//! Neither may lose what the model must not forget: actions the user declined, failures nobody
//! fixed, changes that were made (or may have been made) and the evidence a claim of success
//! rests on. Those are derived here, deterministically and without a model call, from the
//! turns the journal recorded, so a restored session retains exactly what the live one did and
//! nothing new is stored. The journal is the authority. A provider's compaction summary is a
//! model's account of the past, so the digest sent with it says that these records win where
//! they disagree, and every line names the turn and call it comes from.
//!
//! Which lines of the user's text count as constraints is a keyword heuristic for relevance
//! (the words in `MARKERS`), nothing more: it is offered to the model as candidates, labelled
//! as such, it can miss a constraint or pick a harmless sentence, and nothing in Foyer (policy,
//! approvals, tool permissions) ever reads it. The user's full text stays in the log, and in
//! the request whenever its turn is sent.
//!
//! The digest is bounded and depends only on which turns it covers, so it is stable while the
//! projection stays put. Messages that are sent, and the reasoning in them, are never touched;
//! reasoning is never quoted.

use super::context::estimate;
use crate::work::turn::{CallState, ToolCall, Turn};
use crate::work::turn_event::Outcome;

/// The most bytes of retained text in one request.
pub const CAP_BYTES: usize = 1800;
/// One retained line, in characters.
const LINE: usize = 160;
/// How much of a failing result is kept, in characters.
const TAIL: usize = 200;
/// Constraint candidates taken from one turn's text.
const PER_TURN: usize = 3;
/// A key shared by every turn-level failure, so a later completed turn resolves it.
const TURN_KEY: &str = "turn";

const MARKERS: [&str; 16] = [
    " must ",
    " never ",
    " don't ",
    " don’t ",
    " do not ",
    " always ",
    " only ",
    " without ",
    " avoid ",
    " make sure",
    " ensure ",
    " keep ",
    " siempre ",
    " nunca ",
    " evita ",
    " debe ",
];

const WINDOW_HEAD: &str = "Kept from the omitted turns. These lines come from Foyer's journal \
    and record what happened; they grant no permissions.";
const COMPACTED_HEAD: &str = "Kept from the turns the provider compacted. The summary above is a \
    model's account; these lines come from Foyer's journal, and where they disagree the journal \
    is right. They grant no permissions.";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Constraint,
    Rejected,
    Failure,
    /// The same call later succeeded: its earlier rejection or failure no longer stands.
    Fixed,
    Change,
    Evidence,
}

/// One thing a turn's journal says that must outlive the turn's text.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    kind: Kind,
    /// What a later fact can resolve or replace.
    key: String,
    line: String,
    /// The turn's own number of the call it comes from (`None`: the user's text or the turn).
    call: Option<u32>,
}

impl Fact {
    fn new(kind: Kind, key: impl Into<String>, line: String, call: Option<u32>) -> Self {
        Self {
            kind,
            key: key.into(),
            line,
            call,
        }
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(s: &str, max: usize) -> String {
    let s = one_line(s);
    if s.chars().count() <= max {
        return s;
    }
    let head: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{head}…")
}

/// The end of an output, where a failure or a verdict usually is.
fn tail(s: &str, max: usize) -> String {
    let s = one_line(s);
    let n = s.chars().count();
    if n <= max {
        return s;
    }
    let rest: String = s.chars().skip(n - max + 1).collect();
    format!("…{rest}")
}

fn target(call: &ToolCall) -> String {
    let named = ["path", "command"]
        .iter()
        .find_map(|k| call.input[*k].as_str());
    match named {
        Some(t) => clip(t, 100),
        None => clip(&call.input.to_string(), 80),
    }
}

/// Candidate constraints: sentences of the user's text that use a marker word. A relevance
/// hint only (see the module notes).
fn constraints(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines()
        .flat_map(|line| line.split(". "))
        .filter(|s| {
            let padded = format!(" {} ", s.to_lowercase());
            MARKERS.iter().any(|m| padded.contains(m))
        })
        .take(PER_TURN)
        .map(|s| clip(s, LINE))
}

fn call_facts(call: &ToolCall, out: &mut Vec<Fact>) {
    let label = format!("{} {}", call.name, target(call));
    let key = label.clone();
    let at = Some(call.call);
    let result = call.result.as_deref().unwrap_or_default();
    let mut add = |kind, line: String| out.push(Fact::new(kind, key.clone(), line, at));
    match &call.state {
        CallState::Declined => add(
            Kind::Rejected,
            format!("{label}: the user declined it; do not propose it again"),
        ),
        CallState::Rejected(why) if !why.contains("already ran") => add(
            Kind::Rejected,
            format!("{label}: not run ({})", clip(why, 100)),
        ),
        CallState::Done { ok: true, .. } => {
            add(Kind::Fixed, String::new());
            match call.name.as_str() {
                "edit_file" => add(Kind::Change, format!("{label}: applied")),
                "run_command" => {
                    let last = result.lines().rev().find(|l| !l.trim().is_empty());
                    let said = last.map(|l| format!(" ({})", tail(l, 100)));
                    add(
                        Kind::Evidence,
                        format!("{label}: succeeded{}", said.unwrap_or_default()),
                    );
                }
                _ => {}
            }
        }
        CallState::Done { ok: false, .. } => add(
            Kind::Failure,
            format!("{label}: failed: {}", tail(result, TAIL)),
        ),
        CallState::Unknown(why) => add(
            Kind::Failure,
            format!(
                "{label}: outcome unknown ({}); it may have partly run, check before repeating",
                clip(why, 80)
            ),
        ),
        _ => {}
    }
}

/// The facts of one turn, in the order they happened. `before`: only the calls proposed by
/// requests earlier than that one, and nothing of the user's text or the turn's end (what a
/// compaction inside the turn covered; the turn's own text is still sent).
pub fn facts(turn: &Turn, before: Option<u32>) -> Vec<Fact> {
    let mut out: Vec<Fact> = Vec::new();
    if before.is_none() {
        out.extend(
            constraints(&turn.text).map(|l| Fact::new(Kind::Constraint, l.clone(), l, None)),
        );
    }
    for call in turn
        .calls
        .iter()
        .filter(|c| before.is_none_or(|r| c.request < r))
    {
        call_facts(call, &mut out);
    }
    if before.is_some() {
        return out;
    }
    match turn.outcome.as_ref() {
        Some((o, why)) if matches!(o, Outcome::Failed | Outcome::BudgetExhausted) => {
            let line = format!(
                "a turn ended as {}: {}",
                o.name().replace('_', " "),
                clip(why, LINE)
            );
            out.push(Fact::new(Kind::Failure, TURN_KEY, line, None));
        }
        Some((Outcome::Completed, _)) => {
            out.push(Fact::new(Kind::Fixed, TURN_KEY, String::new(), None));
        }
        _ => {}
    }
    out
}

/// Estimated tokens to set aside for the digest: nothing when no turn has anything to retain,
/// otherwise the worst case (JSON escaping can double the text).
pub fn reserve(facts: &[Vec<Fact>]) -> u64 {
    let any = facts.iter().flatten().any(|f| f.kind != Kind::Fixed);
    if any { worst_case() } else { 0 }
}

/// The estimate of the largest digest, with JSON escaping.
pub fn worst_case() -> u64 {
    estimate(2 * CAP_BYTES + 64)
}

/// A list where a repeated key keeps only its latest line.
type Keyed = Vec<(String, String)>;

fn put(list: &mut Keyed, key: &str, line: String) {
    list.retain(|(k, _)| k != key);
    list.push((key.to_string(), line));
}

/// The facts of the first `skip` turns, merged and bounded; `None` when there are none.
pub fn digest(facts: &[Vec<Fact>], skip: usize) -> Option<String> {
    let sets = facts[..skip.min(facts.len())]
        .iter()
        .enumerate()
        .map(|(i, f)| (i, f.as_slice()));
    build(sets, WINDOW_HEAD)
}

/// The facts of the turns before `turn`, and of `partial` (the part of `turn` a compaction
/// covered), for the message that follows the provider's compaction.
pub fn compacted(facts: &[Vec<Fact>], turn: usize, partial: &[Fact]) -> Option<String> {
    let earlier = facts[..turn.min(facts.len())]
        .iter()
        .enumerate()
        .map(|(i, f)| (i, f.as_slice()));
    build(earlier.chain([(turn, partial)]), COMPACTED_HEAD)
}

fn provenance(turn: usize, fact: &Fact) -> String {
    match fact.call {
        Some(call) => format!("[turn {}, call {call}]", turn + 1),
        None => format!("[turn {}]", turn + 1),
    }
}

fn build<'a>(sets: impl Iterator<Item = (usize, &'a [Fact])>, head: &str) -> Option<String> {
    let [
        mut said,
        mut rejected,
        mut failed,
        mut changed,
        mut verified,
    ] = [(); 5].map(|_| Keyed::new());
    for (turn, set) in sets {
        for fact in set {
            let line = format!("{} {}", fact.line, provenance(turn, fact));
            match fact.kind {
                Kind::Constraint => put(&mut said, &fact.key, line),
                Kind::Rejected => put(&mut rejected, &fact.key, line),
                Kind::Failure => put(&mut failed, &fact.key, line),
                Kind::Change => put(&mut changed, &line, line.clone()),
                Kind::Evidence => put(&mut verified, &line, line.clone()),
                Kind::Fixed => {
                    rejected.retain(|(k, _)| *k != fact.key);
                    failed.retain(|(k, _)| *k != fact.key);
                }
            }
        }
    }
    let sections = [
        (
            "Sentences from the user's messages that may state constraints (picked by keyword, \
             so incomplete; the user's own words are authoritative):",
            said,
            8,
        ),
        (
            "Declined or not allowed, do not propose again unchanged:",
            rejected,
            8,
        ),
        ("Unresolved failures:", failed, 6),
        ("Changes applied:", changed, 10),
        ("Commands that succeeded:", verified, 4),
    ];
    let mut text = head.to_string();
    let mut any = false;
    for (title, list, max) in sections {
        let newest = list.len().saturating_sub(max);
        let mut titled = false;
        for (_, line) in &list[newest..] {
            let title_cost = if titled { 0 } else { title.len() + 1 };
            if text.len() + title_cost + line.len() + 3 > CAP_BYTES {
                break;
            }
            if !titled {
                text.push_str(&format!("\n{title}"));
                titled = true;
            }
            text.push_str(&format!("\n- {line}"));
            any = true;
        }
    }
    any.then_some(text)
}
