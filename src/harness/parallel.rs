//! Runs one response's tool calls (cut 005.3.2): independent reads run side by side, every
//! other call alone, and every fact is still recorded by the loop's thread alone.
//!
//! The gate follows Codex's tool-call runtime. There, a tool that supports parallel calls
//! takes a shared lock and any other tool the exclusive one, and results are collected in
//! proposal order. Here a call that [`calls::screen`] passes (a parallel-safe read the policy
//! allows) joins a [`Window`] of at most [`Limits::read_width`] reads; any other call first
//! waits for every read in the window (a serial barrier), then is handled alone exactly as
//! before. Unlike Codex the width is bounded: a read starts when fewer than `read_width` reads
//! run, and a slot frees as soon as any read finishes. `tool.started` records follow proposal
//! order, and so do `tool.completed` records: a read that finished early is recorded only
//! after every read proposed before it. How the two interleave depends on timing.
//!
//! Workers only run the read adapter with the turn's [`Cancel`] (deadline and Stop); they never
//! touch the [`Recorder`]. Before each admission the loop checks for a stop. A stop admits
//! nothing more, waits for the reads already started (each observes the stop on its own) and
//! records their results, so no call is left `Running` when the turn ends. Recovery is
//! unchanged: a crash leaves the reads started and not recorded as completed running, each
//! recorded as `tool.unknown` on load. Results waiting for an older one are bounded by the
//! response's calls (at most `max_calls`), each bounded by the result limit.
//!
//! [`Limits::read_width`]: super::turn_loop::Limits::read_width

use std::collections::VecDeque;

use super::calls::{self, CallEnv, CallOutcome};
use super::execute;
use super::journal::Recorder;
use super::provider::Cancel;
use super::tools::ordered::Window;
use super::turn_loop::Decider;

/// Reads in flight at once. Provisional: to be replaced by the smallest effective width from
/// the cut 005.3.2 benchmark on macOS and Windows (docs/ade/PERF-005.md).
pub const READ_WIDTH: usize = 4;

/// How a response's calls ended.
pub enum Flow {
    /// Every call was handled; `declined` of them by the user.
    Next {
        declined: u32,
    },
    Stop,
    Failed(String),
}

type Reads<'s, 'e> = Window<'s, 'e, Result<String, String>>;

/// Handles `calls` (all from one response, in proposal order). `max_calls` rejects calls past
/// the turn's limit, as before.
pub fn run_calls(
    rec: &mut Recorder,
    env: &CallEnv,
    calls: &[u32],
    (max_calls, width): (u32, usize),
    decider: &mut dyn Decider,
    cancel: &Cancel,
) -> Result<Flow, String> {
    let root = env.root;
    std::thread::scope(|s| {
        let mut window: Reads<'_, '_> = Window::new(s, width);
        let mut running = VecDeque::new();
        let mut declined = 0;
        for &call in calls {
            if cancel.stop().is_some() {
                drain(rec, &mut window, &mut running)?;
                return Ok(Flow::Stop);
            }
            let read = (call <= max_calls)
                .then(|| calls::screen(rec.turn(), env, call, running.make_contiguous()))
                .flatten();
            if let Some(invocation) = read {
                window.wait_for_room();
                record_finished(rec, &mut window, &mut running)?;
                if cancel.stop().is_some() {
                    drain(rec, &mut window, &mut running)?;
                    return Ok(Flow::Stop);
                }
                calls::start_read(rec, call)?;
                window.submit(move || execute::read_only(root, &invocation, cancel));
                running.push_back(call);
                continue;
            }
            drain(rec, &mut window, &mut running)?;
            if call > max_calls {
                calls::reject(
                    rec,
                    call,
                    "Not run: the turn's tool-call limit was reached.",
                )?;
                continue;
            }
            match calls::handle(rec, env, call, decider, cancel)? {
                CallOutcome::Done => {}
                CallOutcome::Declined => declined += 1,
                CallOutcome::Stop => return Ok(Flow::Stop),
                CallOutcome::Failed(reason) => return Ok(Flow::Failed(reason)),
            }
        }
        drain(rec, &mut window, &mut running)?;
        Ok(Flow::Next { declined })
    })
}

fn record(
    rec: &mut Recorder,
    running: &mut VecDeque<u32>,
    result: Result<String, String>,
) -> Result<(), String> {
    let call = running.pop_front().expect("one call per result");
    let (ok, result) = calls::tool_result(result);
    calls::complete(rec, call, ok, &result)
}

/// Records the results that are next in proposal order and already finished.
fn record_finished(
    rec: &mut Recorder,
    window: &mut Reads<'_, '_>,
    running: &mut VecDeque<u32>,
) -> Result<(), String> {
    while let Some(result) = window.try_next() {
        record(rec, running, result)?;
    }
    Ok(())
}

/// The serial barrier: waits for every read in flight and records each, in proposal order.
fn drain(
    rec: &mut Recorder,
    window: &mut Reads<'_, '_>,
    running: &mut VecDeque<u32>,
) -> Result<(), String> {
    while let Some(result) = window.next() {
        record(rec, running, result)?;
    }
    Ok(())
}
