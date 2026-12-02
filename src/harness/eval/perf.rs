//! Harness-side measurements, separated from any provider's latency: the loop's own overhead
//! per request and per tool call (scripted provider, which answers instantly), streaming
//! through the real HTTP adapter and SSE parser over loopback, text coalescing, and the cost
//! of restoring a session from its saved log. Numbers depend on the machine; they are
//! comparative evidence, not product-wide claims.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use super::state::{events_of, restore};
use crate::harness::anthropic::fixture::{Reply as Http, Server, response};
use crate::harness::anthropic::{Anthropic, AnthropicConfig, ApiKey};
use crate::harness::fixture_repo::FixtureRepo;
use crate::harness::provider::{Cancel, Completion, ModelRequest, Provider, StreamEvent};
use crate::harness::scripted::{Reply, Scripted, answer, tools};
use crate::harness::testkit::{ScriptedUser, run};
use crate::harness::turn_loop::Limits;
use crate::work::turn_event::Usage;

fn ms(start: Instant) -> f64 {
    (start.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0
}

/// 20 requests of one read each, then an answer: overhead per request and per call.
fn loop_overhead(base: &Path) -> Value {
    let repo = FixtureRepo::create(base, "perf-loop").expect("fixture");
    let ids: Vec<String> = (0..20).map(|i| format!("p{i}")).collect();
    let mut replies: Vec<Reply> = ids
        .iter()
        .map(|id| tools("", &[(id.as_str(), "search_text", json!({"query": id}))]))
        .collect();
    replies.push(answer("done"));
    let start = Instant::now();
    let r = run(
        Arc::new(Scripted::new(replies)),
        repo.root.clone(),
        "measure",
        ScriptedUser::default(),
        Limits::default(),
        None,
        &Cancel::default(),
    );
    let total = ms(start);
    let records = r.journal.session.export_jsonl().lines().count();
    json!({"requests": 21, "tool_calls": 20, "records": records, "total_ms": total,
        "per_request_ms": (total / 21.0 * 100.0).round() / 100.0})
}

/// 2,000 one-token text deltas: how many records the journal writes for them.
fn coalescing(base: &Path) -> Value {
    let repo = FixtureRepo::create(base, "perf-text").expect("fixture");
    let mut events: Vec<StreamEvent> = (0..2000)
        .map(|_| StreamEvent::Text {
            index: 0,
            text: "tok ".into(),
        })
        .collect();
    let text = "tok ".repeat(2000);
    events.push(StreamEvent::Completed(Completion {
        stop: "end_turn".into(),
        usage: Usage::default(),
        message: json!({"role": "assistant", "content": [{"type": "text", "text": text}]}),
    }));
    let start = Instant::now();
    let r = run(
        Arc::new(Scripted::new(vec![Reply::Events(events)])),
        repo.root.clone(),
        "talk",
        ScriptedUser::default(),
        Limits::default(),
        None,
        &Cancel::default(),
    );
    let records = r
        .journal
        .session
        .export_jsonl()
        .lines()
        .filter(|l| l.contains("\"model.text\""))
        .count();
    json!({"deltas": 2000, "model_text_records": records, "total_ms": ms(start)})
}

/// A 256 KB response through the real adapter (HTTP, SSE, assembly) over loopback.
fn streaming() -> Value {
    let text = "Streaming text for the parser. ".repeat(8_500);
    let body = response(&text, &[], "end_turn");
    let server = Server::start(vec![Http::stream(&body, 1024)]);
    let mut config = AnthropicConfig::new(ApiKey::new("fixture-key-not-real").expect("key"));
    config.endpoint = server.endpoint.clone();
    let request = ModelRequest {
        model: "fixture".into(),
        effort: None,
        system: String::new(),
        tools: Vec::new(),
        messages: vec![json!({"role": "user", "content": "hi"})],
        max_tokens: 1000,
    };
    let start = Instant::now();
    let mut first = None;
    let mut done = false;
    Anthropic::new(config).stream(&request, &Cancel::default(), &mut |e| match e {
        StreamEvent::Text { .. } if first.is_none() => first = Some(ms(start)),
        StreamEvent::Completed(_) => done = true,
        _ => {}
    });
    json!({"bytes": body.len(), "first_text_ms": first, "complete_ms": ms(start), "completed": done})
}

/// Restoring a session of 10 completed turns from its encoded log.
fn restoration(base: &Path) -> Value {
    let repo = FixtureRepo::create(base, "perf-restore").expect("fixture");
    let mut journal = None;
    for i in 0..10 {
        let id = format!("s{i}");
        let replies = vec![
            tools(
                "",
                &[(id.as_str(), "read_file", json!({"path": "lib/math.sh"}))],
            ),
            answer("ok"),
        ];
        let r = run(
            Arc::new(Scripted::new(replies)),
            repo.root.clone(),
            "again",
            ScriptedUser::default(),
            Limits::default(),
            journal.take(),
            &Cancel::default(),
        );
        journal = Some(r.journal);
    }
    let session = journal.expect("ran").session;
    let log = session.export_jsonl();
    let start = Instant::now();
    let events = events_of(&session);
    let restored = restore(&events, &repo.root, |_| false);
    let elapsed = ms(start);
    json!({"turns": 10, "records": events.len(), "log_bytes": log.len(), "decode_and_replay_ms": elapsed,
        "identical": restored.export_jsonl() == log})
}

pub fn measure(base: &Path) -> Value {
    json!({
        "loop_overhead_scripted": loop_overhead(base),
        "text_coalescing": coalescing(base),
        "loopback_streaming": streaming(),
        "session_restoration": restoration(base),
    })
}
