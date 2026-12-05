//! Harness-side measurements, separated from any provider's latency: the loop's own overhead
//! per request and per tool call (scripted provider, which answers instantly), streaming
//! through the real HTTP adapter and SSE parser over loopback, text coalescing, and the cost
//! of restoring a session from its saved log. Numbers depend on the machine; they are
//! comparative evidence, not product-wide claims.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use super::state::restore;
use crate::harness::anthropic::fixture::{Reply as Http, Server, response};
use crate::harness::anthropic::{Anthropic, AnthropicConfig, ApiKey};
use crate::harness::fixture_repo::FixtureRepo;
use crate::harness::provider::{Cancel, Completion, ModelRequest, Provider, StreamEvent};
use crate::harness::scripted::{Reply, Scripted, answer, tools};
use crate::harness::testkit::{ScriptedUser, run};
use crate::harness::turn_loop::Limits;
use crate::work::codec::{Decoded, decode};
use crate::work::turn_event::{Outcome, Usage};

pub(super) fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// One request and a short answer, with the real loop and in-memory journal.
fn loop_overhead(base: &Path) -> Value {
    let repo = FixtureRepo::create(base, "perf-loop").expect("fixture");
    let provider = Arc::new(Scripted::new(vec![answer("done")]));
    let start = Instant::now();
    let r = run(
        provider,
        repo.root,
        "measure",
        ScriptedUser::default(),
        Limits::default(),
        None,
        &Cancel::default(),
    );
    let total = ms(start);
    assert_eq!(
        r.turn().outcome.as_ref().map(|o| o.0),
        Some(Outcome::Completed)
    );
    json!({"requests": 1, "total_ms": total})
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
    let total = ms(start);
    assert_eq!(r.turn().requests[0].text(), "tok ".repeat(2000));
    let records = r
        .journal
        .session
        .export_jsonl()
        .lines()
        .filter(|l| l.contains("\"model.text\""))
        .count();
    json!({"deltas": 2000, "model_text_records": records, "total_ms": total})
}

/// A roughly 256 KiB response through the real adapter (HTTP, SSE, assembly) over loopback.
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
    let provider = Anthropic::new(config);
    let start = Instant::now();
    let mut first = None;
    let mut done = false;
    provider.stream(&request, &Cancel::default(), &mut |e| match e {
        StreamEvent::Text { .. } if first.is_none() => first = Some(ms(start)),
        StreamEvent::Completed(_) => done = true,
        _ => {}
    });
    assert!(done && first.is_some(), "incomplete loopback stream");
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
    let turns: Vec<_> = session.steps().iter().filter_map(|s| s.turn()).collect();
    assert_eq!(turns.len(), 10);
    let (current, earlier) = turns.split_last().unwrap();
    let start = Instant::now();
    let projected = crate::harness::context::messages(earlier, current, 0, 128_000);
    let projection_ms = ms(start);
    assert!(!projected.unwrap().0.is_empty());
    let start = Instant::now();
    let events: Vec<_> = log
        .lines()
        .filter_map(|line| match decode(line) {
            Decoded::Event { at, event } => Some((at, event)),
            _ => None,
        })
        .collect();
    let restored = restore(&events, &repo.root, |_| false);
    let elapsed = ms(start);
    assert_eq!(restored.export_jsonl(), log);
    json!({"projection_ms": projection_ms, "turns": 10, "records": events.len(), "log_bytes": log.len(), "decode_and_replay_ms": elapsed,
        "identical": true})
}

pub(super) fn distribution(mut samples: Vec<f64>) -> Value {
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    let percentile = |p: usize| n.checked_sub(1).map(|_| samples[(n * p).div_ceil(100) - 1]);
    json!({"samples": n, "p50": percentile(50), "p95": percentile(95)})
}

pub fn measure(base: &Path, samples: usize) -> Value {
    let mut rows = Vec::new();
    for i in 0..=samples {
        let row = json!({
            "loop_overhead_scripted": loop_overhead(base),
            "text_coalescing": coalescing(base),
            "loopback_streaming": streaming(),
            "session_restoration": restoration(base),
            "context_accounting": super::accounting_perf::headline(),
            "tool_read": super::perf_tools::read(base),
            "tool_command_scripted": super::perf_tools::command(base),
            "cancellation_scripted": super::perf_tools::cancel(base),
            "cancellation_transport": super::cancel_perf::transport(),
            "cancellation_runtime": super::cancel_perf::command(),
            "cancellation_tool": super::cancel_tool::measure(base),
        });
        if i > 0 {
            rows.push(row);
        }
    }
    let mut summary = serde_json::Map::new();
    for (scenario, first) in rows[0].as_object().unwrap() {
        let mut timings = serde_json::Map::new();
        for metric in first
            .as_object()
            .unwrap()
            .keys()
            .filter(|key| key.ends_with("_ms"))
        {
            let values = rows
                .iter()
                .map(|row| row[scenario][metric].as_f64().unwrap())
                .collect();
            timings.insert(metric.clone(), distribution(values));
        }
        summary.insert(scenario.clone(), Value::Object(timings));
    }
    let growth = super::accounting_perf::growth();
    json!({"warmup_runs": 1, "summary": summary, "context_accounting_growth": growth, "runs": rows})
}
