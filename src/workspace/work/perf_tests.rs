//! UI performance measurements (`cargo test perf_ -- --ignored --nocapture --test-threads 1`).
//! The same file runs on the baseline and the candidate, so both are measured the same way.
//!
//! These run on GPUI's *test platform*: `window.draw` performs the real render, layout,
//! prepaint and paint into a scene, but nothing is rasterized, submitted to a GPU or presented.
//! Times are CPU frame preparation of the whole window, labeled `simulated` in the output.

use std::time::{Duration, Instant};

use super::super::test_support::*;
use super::super::*;
use super::tests::{work, work_project};
use crate::work::event::Event;
use crate::work::synthetic;
use crate::work::turn_event::TurnEvent;
use gpui_kit::{TestAppContext, VisualTestContext, px, size};

fn timed_draw(cx: &mut VisualTestContext) -> Duration {
    cx.update(|window, cx| {
        let start = Instant::now();
        window.refresh();
        window.draw(cx).clear(cx);
        start.elapsed()
    })
}

fn pct(samples: &mut [Duration], p: f64) -> f64 {
    samples.sort();
    let i = ((samples.len() as f64 - 1.) * p).round() as usize;
    samples[i].as_secs_f64() * 1000.
}

fn report(name: &str, n: usize, samples: &mut [Duration], cx: &mut VisualTestContext) {
    let rows = super::perf_probe::rows(cx);
    let line = format!(
        "PERF {{\"scenario\":\"{name}\",\"items\":{n},\"samples\":{},\"p50_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{:.3},\"max_ms\":{:.3},\"rows_materialized\":{},\"frames\":\"simulated\"}}",
        samples.len(),
        pct(samples, 0.5),
        pct(samples, 0.95),
        pct(samples, 0.99),
        pct(samples, 1.0),
        rows.map_or("null".into(), |r| r.to_string()),
    );
    eprintln!("{line}");
    if let Some(path) = std::env::var_os("AETHER_PERF_OUT") {
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        writeln!(f, "{line}").unwrap();
    }
}

/// A work surface at 1280×800 whose current session holds `units` synthetic items.
fn history(cx: &mut TestAppContext, units: usize) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (view, cx, _dir) = work_project(cx, "perf");
    cx.simulate_resize(size(px(1280.), px(800.)));
    let surface = work(&view, cx);
    surface.update(cx, |w, cx| {
        let project = w.context.as_ref().unwrap().id;
        let id = w.ensure_session(project).unwrap();
        synthetic::fill(w.session_mut(id).unwrap(), units, 1);
        cx.notify();
    });
    (view, cx)
}

fn open_and_redraw(cx: &mut TestAppContext, units: usize) {
    let (_view, cx) = history(cx, units);
    let mut cold = vec![timed_draw(cx)];
    report("open_session_cold", units, &mut cold, cx);
    let mut warm: Vec<_> = (0..30).map(|_| timed_draw(cx)).collect();
    report("redraw_warm", units, &mut warm, cx);
}

#[gpui_kit::test]
#[ignore]
fn perf_history_100(cx: &mut TestAppContext) {
    open_and_redraw(cx, 100);
}

#[gpui_kit::test]
#[ignore]
fn perf_history_1000(cx: &mut TestAppContext) {
    open_and_redraw(cx, 1000);
}

#[gpui_kit::test]
#[ignore]
fn perf_history_10000(cx: &mut TestAppContext) {
    open_and_redraw(cx, 10_000);
}

/// A live turn after 1,000 items: one text chunk per frame, as a stream delivers them.
#[gpui_kit::test]
#[ignore]
fn perf_streaming_after_long_history(cx: &mut TestAppContext) {
    let (view, cx) = history(cx, 1000);
    timed_draw(cx);
    let surface = work(&view, cx);
    let step = surface.update(cx, |w, _| {
        let project = w.context.as_ref().unwrap().id;
        let id = w.current(project).unwrap().id;
        let s = w.session_mut(id).unwrap();
        let step = s.next_step_id();
        for e in synthetic::open_turn(step, "stream please") {
            let _ = s.apply(1, Event::Turn(e));
        }
        (id, step)
    });
    let mut samples = Vec::new();
    for i in 0..300 {
        surface.update(cx, |w, cx| {
            let text = if i % 40 == 39 { "\n\n".to_string() } else { format!("token{i} ") };
            let e = TurnEvent::ModelText { step: step.1, request: 1, index: 0, text };
            let _ = w.session_mut(step.0).unwrap().apply(1, Event::Turn(e));
            cx.notify();
        });
        samples.push(timed_draw(cx));
    }
    report("stream_frame_after_1000", 1000, &mut samples, cx);
    let mut typing = Vec::new();
    for _ in 0..50 {
        let start = Instant::now();
        cx.simulate_input("x");
        typing.push(start.elapsed() + timed_draw(cx));
    }
    report("type_in_composer_after_1000", 1000, &mut typing, cx);
}

/// One command with 100,000 output lines (the kept buffer bounds what is stored).
#[gpui_kit::test]
#[ignore]
fn perf_large_output(cx: &mut TestAppContext) {
    let (view, cx, _dir) = work_project(cx, "perf-output");
    cx.simulate_resize(size(px(1280.), px(800.)));
    let surface = work(&view, cx);
    surface.update(cx, |w, cx| {
        let project = w.context.as_ref().unwrap().id;
        let id = w.ensure_session(project).unwrap();
        synthetic::command(w.session_mut(id).unwrap(), 0, 100_000, 1);
        cx.notify();
    });
    let mut cold = vec![timed_draw(cx)];
    report("large_output_cold", 100_000, &mut cold, cx);
    let mut warm: Vec<_> = (0..20).map(|_| timed_draw(cx)).collect();
    report("large_output_warm", 100_000, &mut warm, cx);
    surface.update(cx, |w, cx| {
        let project = w.context.as_ref().unwrap().id;
        let s = w.current(project).unwrap();
        w.inspecting = Some(super::Inspect::Output(s.id, s.steps()[0].id));
        cx.notify();
    });
    let mut open = vec![timed_draw(cx)];
    report("inspector_open_100k", 100_000, &mut open, cx);
    let mut inspect: Vec<_> = (0..20).map(|_| timed_draw(cx)).collect();
    report("inspector_redraw_100k", 100_000, &mut inspect, cx);
}

/// What starting a turn copies: every earlier turn of the session (`agent::start_turn`).
#[gpui_kit::test]
#[ignore]
fn perf_turn_start_copies_earlier_turns(_cx: &mut TestAppContext) {
    use crate::work::session::{ProjectRef, SessionId};
    for units in [400, 4000, 40_000] {
        let project = ProjectRef { uid: crate::work::ids::ProjectUid::fresh(), name: "p".into(), path: None };
        let mut s = crate::work::WorkSession::new(SessionId::fresh(|_| false), project, 0);
        synthetic::fill(&mut s, units, 1);
        let mut samples: Vec<Duration> = (0..20)
            .map(|_| {
                let start = Instant::now();
                let earlier: Vec<_> = s.steps().iter().filter_map(|st| st.turn().cloned()).collect();
                let took = start.elapsed();
                assert_eq!(earlier.len(), units / 4);
                took
            })
            .collect();
        let line = format!(
            "PERF {{\"scenario\":\"turn_start_clone\",\"items\":{},\"samples\":20,\"p50_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{:.3},\"max_ms\":{:.3},\"rows_materialized\":null,\"frames\":\"none (model only)\"}}",
            units / 4,
            pct(&mut samples, 0.5),
            pct(&mut samples, 0.95),
            pct(&mut samples, 0.99),
            pct(&mut samples, 1.0),
        );
        eprintln!("{line}");
    }
}

include!("universal_perf_tests.rs");
