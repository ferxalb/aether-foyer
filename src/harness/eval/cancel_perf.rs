//! Local cancellation probes. Each records return latency separately from resource cleanup.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::perf::ms;
use crate::harness::anthropic::fixture::{Reply, Server, response};
use crate::harness::anthropic::{Anthropic, AnthropicConfig, ApiKey};
use crate::harness::provider::{Cancel, ErrorKind, ModelRequest, Provider, StreamEvent};
use crate::work::environment::Environment;
use crate::work::process_group;
use crate::work::runtime::{self, RunMsg};

const POLL: Duration = Duration::from_millis(2);
const DEADLINE: Duration = Duration::from_secs(8);

fn wait_for(start: Instant, mut ready: impl FnMut() -> bool) {
    while !ready() {
        assert!(start.elapsed() < DEADLINE, "cancellation cleanup timed out");
        std::thread::sleep(POLL);
    }
}

pub(super) fn transport() -> Value {
    let body = response("visible", &[], "end_turn");
    // Keep the connection open after visible text, without sending the terminal event.
    let prefix = body.split("event: message_stop").next().unwrap();
    let mut reply = Reply::stream(prefix, 0);
    reply.chunks.push((Duration::from_millis(3000), Vec::new()));
    let server = Server::start(vec![reply]);
    let mut config = AnthropicConfig::new(ApiKey::new("fixture-key-not-real").unwrap());
    config.endpoint = server.endpoint;
    config.stall = Duration::from_millis(800);
    config.max_retries = 0;
    let provider = Anthropic::new(config);
    let request = ModelRequest {
        model: "fixture".into(),
        effort: None,
        system: String::new(),
        tools: vec![],
        messages: vec![json!({"role": "user", "content": "hi"})],
        max_tokens: 100,
    };
    let cancel = Cancel::default();
    let mut saw_text = false;
    let mut stop = None;
    let mut partial_cancel = false;
    provider.stream(&request, &cancel, &mut |event| match event {
        StreamEvent::Text { .. } => saw_text = true,
        StreamEvent::Idle if saw_text && stop.is_none() => {
            stop = Some(Instant::now());
            cancel.request();
        }
        StreamEvent::Failed(error) => {
            partial_cancel = error.kind == ErrorKind::Cancelled && error.partial;
        }
        _ => {}
    });
    let stop = stop.expect("fixture delivered text");
    let returned = ms(stop);
    let active_at_return = provider.active_readers();
    assert!(partial_cancel);
    wait_for(stop, || provider.active_readers() == 0);
    json!({
        "return_ms": returned,
        "cleanup_ms": ms(stop),
        "active_readers_at_return": active_at_return,
        "active_readers_after_cleanup": provider.active_readers(),
    })
}

pub(super) fn command() -> Value {
    let env = Environment::local(crate::terminal::posix_sh(), std::env::temp_dir());
    let (run, rx) = runtime::start(&env, "printf 'ready\n'; sleep 30; printf 'missed\n'")
        .expect("fixture command");
    wait_for(
        Instant::now(),
        || matches!(rx.try_recv(), Ok(RunMsg::Output(_, text)) if text.contains("ready")),
    );
    let stop = Instant::now();
    run.cancel();
    run.cancel(); // Stop is idempotent, including while the waiter is still draining.
    let mut exit = None;
    wait_for(stop, || {
        match rx.try_recv() {
            Ok(RunMsg::Exited(facts)) => exit = Some(facts),
            Ok(RunMsg::Output(_, text)) => assert!(!text.contains("missed")),
            Err(_) => {}
        }
        exit.is_some()
    });
    let returned = ms(stop);
    let exit = exit.unwrap();
    assert_eq!(exit.signal, Some(15));
    assert!(!exit.forced && !exit.lingering);
    let senders_at_exit = rx.sender_count();
    let workers_at_exit = run.active_control_workers();
    wait_for(stop, || {
        rx.sender_count() == 0 && run.active_control_workers() == 0
    });
    assert!(!process_group::alive(run.pid()));
    json!({
        "exit_ms": returned,
        "cleanup_ms": ms(stop),
        "channel_senders_at_exit": senders_at_exit,
        "control_workers_at_exit": workers_at_exit,
        "channel_senders_after_cleanup": rx.sender_count(),
        "control_workers_after_cleanup": run.active_control_workers(),
        "remaining_live_process_group": false,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn repeated_loopback_and_process_cancellation_releases_resources() {
        let base = std::env::temp_dir().join(format!("foyer-cancel-stress-{}", std::process::id()));
        for _ in 0..12 {
            super::transport();
            super::command();
            super::super::cancel_tool::measure(&base);
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
