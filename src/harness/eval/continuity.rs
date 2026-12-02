//! Scenario 17: a conversation continues across turns and across a restart. Turn 1 reads a
//! file and answers; its session is encoded, decoded and restored as after a relaunch; turn 2
//! must reach the provider with turn 1's question, the provider's own assistant messages and
//! every tool result, unchanged and in order, and the restored session must match the original.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::state::{events_of, restore};
use super::{Graded, Scenario, ensure};
use crate::harness::fixture_repo::{BUGGY, FixtureRepo};
use crate::harness::journal::MemoryJournal;
use crate::harness::provider::Cancel;
use crate::harness::scripted::{Scripted, answer, tools};
use crate::harness::testkit::{ScriptedUser, run};
use crate::harness::turn_loop::Limits;

pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        id: "17",
        name: "Continue a conversation across turns and a restart",
        run: continuity,
    }]
}

const FIRST: &str = "Where is the add bug?";
const SECOND: &str = "Which line did you read?";

fn turn(
    repo: &FixtureRepo,
    journal: Option<MemoryJournal>,
    text: &str,
    replies: Vec<crate::harness::scripted::Reply>,
) -> (Arc<Scripted>, MemoryJournal) {
    let provider = Arc::new(Scripted::new(replies));
    let r = run(
        provider.clone(),
        repo.root.clone(),
        text,
        ScriptedUser::default(),
        Limits::default(),
        journal,
        &Cancel::default(),
    );
    (provider, r.journal)
}

fn continuity(base: &Path) -> Graded {
    let repo = FixtureRepo::create(base, "continuity").map_err(|e| e.to_string())?;
    let read = tools(
        "Reading it.",
        &[("k1", "read_file", json!({"path": "lib/math.sh"}))],
    );
    let (first, journal) = turn(&repo, None, FIRST, vec![read, answer("It subtracts.")]);
    let original = journal.session.export_jsonl();
    let restored = restore(&events_of(&journal.session), &repo.root, |_| false);
    ensure(
        restored.export_jsonl() == original,
        "the restored session differs from the original",
    )?;
    let (second, after) = turn(
        &repo,
        Some(MemoryJournal::new(restored)),
        SECOND,
        vec![answer("lib/math.sh, line 2.")],
    );
    ensure(
        after.session.export_jsonl().starts_with(&original),
        "turn 2 rewrote turn 1's records",
    )?;
    let earlier = first.requests();
    let last1 = earlier.last().ok_or("turn 1 sent nothing")?;
    let sent = second.requests();
    let req = sent.first().ok_or("turn 2 sent nothing")?;
    ensure(
        req.system == last1.system,
        "the system prompt changed between turns",
    )?;
    let m = &req.messages;
    let text = |v: &Value| serde_json::to_string(v).unwrap_or_default();
    ensure(m.len() >= 4, format!("turn 2 sent {} messages", m.len()))?;
    ensure(text(&m[0]).contains(FIRST), "turn 1's question is missing")?;
    ensure(
        m[..last1.messages.len()] == last1.messages[..],
        "turn 1's messages were not resent unchanged as the prefix",
    )?;
    let all = text(&Value::Array(m.clone()));
    ensure(
        all.contains("\"k1\"") && all.contains("tool_result"),
        "the read's tool_use/tool_result pair is missing",
    )?;
    ensure(
        all.contains(&serde_json::to_string(BUGGY).unwrap_or_default()[1..20]),
        "the file content the model read is missing",
    )?;
    ensure(all.contains("It subtracts."), "turn 1's answer is missing")?;
    ensure(
        text(m.last().unwrap()).contains(SECOND),
        "turn 2's question is not last",
    )?;
    repo.remove();
    Ok(format!(
        "restored session identical; turn 2 resent turn 1's {} messages unchanged, then {} more",
        last1.messages.len(),
        m.len() - last1.messages.len()
    ))
}
