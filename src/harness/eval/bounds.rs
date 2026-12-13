//! Scenarios 10, 11, 15 and 16: stopping, a response cut off mid-stream (through the real
//! HTTP adapter and SSE parser, against the loopback fixture server), budgets, and the
//! terminal core the workspace's terminals still run on.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use super::tasks::edit;
use super::{Graded, Scenario, Trial, ensure};
use crate::harness::anthropic::fixture::{Reply as Http, Server, response};
use crate::harness::anthropic::{Anthropic, AnthropicConfig, ApiKey};
use crate::harness::fixture_repo::{BUGGY, FixtureRepo};
use crate::harness::provider::{Cancel, StreamEvent};
use crate::harness::scripted::{Reply, Scripted, answer, tools};
use crate::harness::testkit::{Answer, ScriptedUser, run};
use crate::harness::turn_loop::Limits;
use crate::terminal::{Core, SpawnSpec};
use crate::work::turn::CallState;
use crate::work::turn_event::Outcome;

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            id: "10",
            name: "Stop an active model turn",
            run: stop,
        },
        Scenario {
            id: "11",
            name: "Recover after a partial model stream",
            run: partial_stream,
        },
        Scenario {
            id: "15",
            name: "Respect context and execution budgets",
            run: budgets,
        },
        Scenario {
            id: "16",
            name: "Preserve terminal functionality",
            run: terminal,
        },
    ]
}

fn stop(base: &Path) -> Graded {
    let repo = FixtureRepo::create(base, "stop").map_err(|e| e.to_string())?;
    let cancel = Cancel::default();
    let trigger = cancel.clone();
    let hang = Reply::Hang(vec![StreamEvent::Text {
        index: 0,
        text: "Looking".into(),
    }]);
    let started = Instant::now();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        trigger.request();
    });
    let provider = Arc::new(Scripted::new(vec![hang]));
    let r = run(
        provider,
        repo.root.clone(),
        "look",
        ScriptedUser::default(),
        Limits::default(),
        None,
        &cancel,
    );
    let stopped_in = started.elapsed();
    let turn = r.turn();
    ensure(
        turn.outcome.as_ref().map(|o| o.0) == Some(Outcome::Cancelled),
        format!("{:?}", turn.outcome),
    )?;
    ensure(
        turn.requests[0].text() == "Looking",
        "the partial text was lost",
    )?;
    ensure(
        stopped_in < Duration::from_secs(2),
        format!("stop took {stopped_in:?}"),
    )?;

    let t = Trial::new(
        base,
        "stop-ask",
        vec![tools("", &[edit("x1")])],
        vec![Answer::Stop],
    );
    ensure(
        t.run.turn().calls[0].state == CallState::NotRun,
        "the pending call is not marked not run",
    )?;
    ensure(
        t.repo.read("lib/math.sh") == BUGGY,
        "a stopped approval wrote the file",
    )?;
    Ok(format!(
        "streaming stop took {} ms; partial text kept; stop at an approval ran nothing",
        stopped_in.as_millis()
    ))
}

fn partial_stream(base: &Path) -> Graded {
    let repo = FixtureRepo::create(base, "partial").map_err(|e| e.to_string())?;
    let body = response(
        "I'll read the library first, then the test.",
        &[],
        "end_turn",
    );
    let cut = body.rfind("content_block_stop").unwrap_or(body.len() / 2);
    let server = Server::start(vec![Http::stream(&body[..cut], 64)]);
    let mut config = AnthropicConfig::new(ApiKey::new("fixture-key-not-real").ok_or("key")?);
    config.endpoint = server.endpoint.clone();
    let provider = Arc::new(Anthropic::new(config));
    let first = run(
        provider,
        repo.root.clone(),
        "fix",
        ScriptedUser::default(),
        Limits::default(),
        None,
        &Cancel::default(),
    );
    let turn = first.turn();
    let failure = turn.requests[0]
        .failure
        .clone()
        .ok_or("no failure recorded")?;
    ensure(failure.partial, "the failure is not marked partial")?;
    ensure(
        turn.requests[0].text().starts_with("I'll read"),
        "the received text was lost",
    )?;
    ensure(
        turn.outcome.as_ref().map(|o| o.0) == Some(Outcome::Failed),
        format!("{:?}", turn.outcome),
    )?;
    ensure(
        server.requests().len() == 1,
        "a request was retried after output had arrived",
    )?;

    let next = Arc::new(Scripted::new(vec![answer("Continuing.")]));
    let second = run(
        next.clone(),
        repo.root.clone(),
        "continue",
        ScriptedUser::default(),
        Limits::default(),
        Some(first.journal),
        &Cancel::default(),
    );
    let sent = serde_json::to_string(&next.requests()[0].messages).unwrap_or_default();
    ensure(
        sent.contains("previous turn ended as failed"),
        format!("no notice in the next request: {sent}"),
    )?;
    ensure(
        second.turn().outcome.as_ref().map(|o| o.0) == Some(Outcome::Completed),
        "the next turn did not complete",
    )?;
    Ok(format!(
        "cut stream recorded as {} (partial, no retry); next turn told how it ended",
        failure.kind
    ))
}

fn budgets(base: &Path) -> Graded {
    // A model that never stops searching (each query differs, so no repeat guard applies).
    let ids: Vec<String> = (0..6).map(|i| format!("b{i}")).collect();
    let looping = |n: usize| -> Vec<Reply> {
        ids[..n]
            .iter()
            .map(|id| tools("", &[(id.as_str(), "search_text", json!({"query": id}))]))
            .collect()
    };
    let limits = Limits {
        max_requests: 3,
        ..Limits::default()
    };
    let t = Trial::with(
        base,
        "budget-req",
        looping(6),
        ScriptedUser::default(),
        limits,
    );
    ensure(
        t.provider.requests().len() == 3,
        format!("{} requests made", t.provider.requests().len()),
    )?;
    ensure(
        t.run.turn().outcome.as_ref().map(|o| o.0) == Some(Outcome::BudgetExhausted),
        "request budget not enforced",
    )?;

    let limits = Limits {
        context_budget: 50,
        ..Limits::default()
    };
    let t = Trial::with(
        base,
        "budget-ctx",
        vec![answer("never")],
        ScriptedUser::default(),
        limits,
    );
    ensure(
        t.provider.requests().is_empty(),
        "a request over the context budget was sent",
    )?;
    ensure(
        t.run.turn().outcome.as_ref().map(|o| o.0) == Some(Outcome::BudgetExhausted),
        "context budget not enforced",
    )?;

    let slow = (
        "c1",
        "run_command",
        json!({"command": "sleep 30", "timeout_secs": 1}),
    );
    let started = Instant::now();
    let t = Trial::new(
        base,
        "budget-cmd",
        vec![tools("", &[slow]), answer("It timed out.")],
        vec![Answer::Allow],
    );
    let took = started.elapsed();
    let result = t.run.turn().calls[0].result.clone().unwrap_or_default();
    ensure(
        took < Duration::from_secs(10),
        format!("the command ran {took:?}"),
    )?;
    ensure(
        matches!(
            t.run.turn().calls[0].state,
            CallState::Done { ok: false, .. }
        ),
        format!("timeout not a failure: {result}"),
    )?;
    Ok(format!(
        "3-request cap held; over-budget context never sent; 1 s command timeout stopped it in {} ms",
        took.as_millis()
    ))
}

fn terminal(_: &Path) -> Graded {
    let spec = SpawnSpec {
        program: crate::terminal::posix_sh().into(),
        args: vec![
            "-c".into(),
            "printf 'foyer-%s\\r\\n' terminal; exit 3".into(),
        ],
        cwd: std::env::temp_dir(),
        env: Vec::new(),
        cols: 80,
        rows: 24,
    };
    let (core, _rx) = Core::spawn(&spec)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while (core.exit().is_none() || !core.text().contains("foyer-terminal"))
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    ensure(
        core.text().contains("foyer-terminal"),
        "output did not reach the VT grid",
    )?;
    ensure(
        core.exit().map(|e| e.code) == Some(3),
        format!("exit {:?}", core.exit()),
    )?;
    Ok("PTY output reached the VT grid; exit status 3 reported".into())
}
