//! The timeline through the real surface: histories drawn in a 1280×800 test window, scrolled
//! with the wheel and clicked with the mouse. Counters (`frame_stats`) show what work a frame did.

use super::super::frame_stats::{self, Counter};
use super::super::tests::{click, work, work_project};
use super::super::WorkSurface;
use crate::work::event::Event;
use crate::work::session::SessionId;
use crate::work::synthetic;
use crate::work::turn_event::TurnEvent;
use super::super::super::Workspace;
use super::super::super::test_support::draw;
use gpui_kit::{
    Entity, Modifiers, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext, point, px, size,
};

fn history(cx: &mut TestAppContext, units: usize) -> (Entity<Workspace>, &mut VisualTestContext, SessionId) {
    frame_stats::force_on();
    let (view, cx, _dir) = work_project(cx, "timeline");
    cx.simulate_resize(size(px(1280.), px(800.)));
    let surface = work(&view, cx);
    let id = surface.update(cx, |w, cx| {
        let project = w.context.as_ref().unwrap().id;
        let id = w.ensure_session(project).unwrap();
        synthetic::fill(w.session_mut(id).unwrap(), units, 1);
        cx.notify();
        id
    });
    draw(cx);
    draw(cx);
    (view, cx, id)
}

fn reset_counters() {
    for c in [Counter::RowsRendered, Counter::RowsDerived, Counter::RecordsRead, Counter::MarkdownBytes] {
        frame_stats::take(c);
    }
}

fn surface_read<R>(view: &Entity<Workspace>, cx: &mut VisualTestContext, f: impl FnOnce(&WorkSurface) -> R) -> R {
    let surface = work(view, cx);
    surface.read_with(cx, |w, _| f(w))
}

fn open_turn(view: &Entity<Workspace>, cx: &mut VisualTestContext, id: SessionId) -> u32 {
    work(view, cx).update(cx, |w, cx| {
        let s = w.session_mut(id).unwrap();
        let step = s.next_step_id();
        for e in synthetic::open_turn(step, "stream") {
            s.apply(1, Event::Turn(e)).unwrap();
        }
        cx.notify();
        step
    })
}

fn stream(view: &Entity<Workspace>, cx: &mut VisualTestContext, id: SessionId, step: u32, text: &str) {
    work(view, cx).update(cx, |w, cx| {
        let e = TurnEvent::ModelText { step, request: 1, index: 0, text: text.into() };
        w.session_mut(id).unwrap().apply(1, Event::Turn(e)).unwrap();
        cx.notify();
    });
}

fn scroll_up(cx: &mut VisualTestContext, pixels: f32) {
    let log = cx.debug_bounds("work-log").expect("log on screen");
    cx.simulate_event(ScrollWheelEvent {
        position: log.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(pixels))),
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    draw(cx);
}

#[gpui_kit::test]
fn a_long_history_materializes_only_the_rows_near_the_viewport(cx: &mut TestAppContext) {
    let (view, cx, id) = history(cx, 10_000);
    let rows = surface_read(&view, cx, |w| w.timelines.peek(id).unwrap().rows.len());
    assert!(rows > 30_000, "{rows} presentation rows");
    reset_counters();
    draw(cx);
    let rendered = frame_stats::take(Counter::RowsRendered);
    assert!(rendered > 0 && rendered < 150, "a frame drew {rendered} of {rows} rows");
    assert_eq!(frame_stats::take(Counter::RowsDerived), 0, "an unchanged session derives nothing");
}

#[gpui_kit::test]
fn streamed_text_derives_only_the_live_turn(cx: &mut TestAppContext) {
    let (view, cx, id) = history(cx, 1000);
    let step = open_turn(&view, cx, id);
    draw(cx);
    stream(&view, cx, id, step, "# Live\n\nfirst words ");
    draw(cx);
    reset_counters();
    for i in 0..20 {
        stream(&view, cx, id, step, &format!("word{i} "));
        draw(cx);
    }
    let (records, derived, parsed) = (
        frame_stats::take(Counter::RecordsRead),
        frame_stats::take(Counter::RowsDerived),
        frame_stats::take(Counter::MarkdownBytes),
    );
    assert_eq!(records, 20, "each record is read once");
    assert!(derived <= 20 * 3, "only the live turn's rows were derived: {derived}");
    assert!(parsed < 20 * 200, "only the growing paragraph was parsed again: {parsed} bytes");
    let blocks = surface_read(&view, cx, |w| w.timelines.peek(id).unwrap().doc(step, 1, 0).unwrap().blocks.len());
    assert_eq!(blocks, 2, "heading and paragraph");
}

#[gpui_kit::test]
fn reading_earlier_work_is_not_interrupted_by_new_output(cx: &mut TestAppContext) {
    let (view, cx, id) = history(cx, 300);
    let step = open_turn(&view, cx, id);
    draw(cx);
    assert!(surface_read(&view, cx, |w| w.timelines.peek(id).unwrap().list.is_following_tail()));
    scroll_up(cx, 1500.);
    let top = surface_read(&view, cx, |w| w.timelines.peek(id).unwrap().list.logical_scroll_top());
    for i in 0..30 {
        stream(&view, cx, id, step, &format!("line {i}\n\n"));
        draw(cx);
    }
    let (after, following) = surface_read(&view, cx, |w| {
        let list = &w.timelines.peek(id).unwrap().list;
        (list.logical_scroll_top(), list.is_following_tail())
    });
    assert!(!following, "the reader scrolled away");
    assert_eq!((after.item_ix, after.offset_in_item), (top.item_ix, top.offset_in_item), "the view stayed put");
    click(cx, "work-latest");
    draw(cx);
    assert!(surface_read(&view, cx, |w| w.timelines.peek(id).unwrap().list.is_following_tail()));
    assert!(cx.debug_bounds("work-latest").is_none(), "back at the end, the control goes away");
}

#[gpui_kit::test]
fn expanding_output_rederives_only_its_step_and_keeps_the_session_untouched(cx: &mut TestAppContext) {
    let (view, cx, id) = history(cx, 20);
    let step = work(&view, cx).update(cx, |w, cx| {
        let s = w.session_mut(id).unwrap();
        let step = s.next_step_id() + 1;
        synthetic::command(s, 99, 120, 1);
        cx.notify();
        step
    });
    draw(cx);
    let records = surface_read(&view, cx, |w| w.session(id).unwrap().records().len());
    reset_counters();
    click(cx, &format!("work-more-{step}"));
    draw(cx);
    let chunks = surface_read(&view, cx, |w| {
        w.timelines.peek(id).unwrap().rows.iter().filter(|r| matches!(r.key, super::RowKey::StepOutput(s, _) if s == step)).count()
    });
    assert_eq!(chunks, 3, "120 lines are three rows of 50");
    assert!(frame_stats::take(Counter::RowsDerived) <= 5, "only the expanded step");
    assert_eq!(surface_read(&view, cx, |w| w.session(id).unwrap().records().len()), records, "presentation never writes the session");
}

#[gpui_kit::test]
fn text_scale_changes_remeasure_without_losing_the_end(cx: &mut TestAppContext) {
    let (view, cx, id) = history(cx, 200);
    cx.update(|_, cx| {
        let mut theme = crate::ui::theme::UiTheme::read(cx).clone();
        theme.text_scale = 1.25;
        cx.set_global(theme);
    });
    draw(cx);
    draw(cx);
    let list = surface_read(&view, cx, |w| w.timelines.peek(id).unwrap().list.clone());
    assert!(list.is_following_tail(), "still at the newest work after the change");
}

#[gpui_kit::test]
fn each_session_keeps_its_place_and_old_ones_are_released(cx: &mut TestAppContext) {
    let (view, cx, first) = history(cx, 300);
    scroll_up(cx, 1200.);
    let place = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
        surface_read(view, cx, |w| {
            let top = w.timelines.peek(first).unwrap().list.logical_scroll_top();
            (top.item_ix, top.offset_in_item)
        })
    };
    let top = place(&view, cx);
    let project = surface_read(&view, cx, |w| w.context.as_ref().unwrap().id);
    let mut add_session = |cx: &mut VisualTestContext| {
        work(&view, cx).update(cx, |w, cx| {
            w.new_session(project, false, cx);
            let id = w.ensure_session(project).unwrap();
            synthetic::fill(w.session_mut(id).unwrap(), 5, 1);
            cx.notify();
        });
        draw(cx);
    };
    add_session(cx);
    work(&view, cx).update(cx, |w, cx| w.select(project, first, cx));
    draw(cx);
    assert_eq!(place(&view, cx), top, "returning to a session returns to where the reader was");
    for _ in 0..10 {
        add_session(cx);
    }
    assert!(surface_read(&view, cx, |w| w.timelines.len()) <= 8, "kept presentations are bounded");
    assert!(surface_read(&view, cx, |w| w.timelines.peek(first).is_none()), "the oldest was released");
}

#[gpui_kit::test]
fn routine_reads_fold_into_one_line_that_opens_with_a_click(cx: &mut TestAppContext) {
    frame_stats::force_on();
    let (view, cx, _dir) = work_project(cx, "timeline-group");
    cx.simulate_resize(size(px(1280.), px(2400.)));
    let id = work(&view, cx).update(cx, |w, cx| {
        let project = w.context.as_ref().unwrap().id;
        let id = w.ensure_session(project).unwrap();
        crate::work::synthetic_gallery::gallery(w.session_mut(id).unwrap(), 1);
        cx.notify();
        id
    });
    draw(cx);
    let (step, calls) = surface_read(&view, cx, |w| {
        let s = w.session(id).unwrap();
        let st = s.steps().iter().find(|st| st.turn().is_some_and(|t| t.calls.len() == 4)).unwrap();
        (st.id, w.timelines.peek(id).unwrap().rows.iter().filter(|r| matches!(r.key, super::RowKey::TurnCall(s, _) if s == st.id)).count())
    });
    assert_eq!(calls, 0, "four routine reads are one folded line");
    reset_counters();
    click(cx, &format!("work-group-{step}-1"));
    draw(cx);
    let shown = surface_read(&view, cx, |w| {
        w.timelines.peek(id).unwrap().rows.iter().filter(|r| matches!(r.key, super::RowKey::TurnCall(s, _) if s == step)).count()
    });
    assert_eq!(shown, 4, "Show lists each call");
    assert!(frame_stats::take(Counter::RowsDerived) <= 8, "only that turn was derived again");
    click(cx, &format!("work-group-{step}-1"));
    draw(cx);
    let folded = surface_read(&view, cx, |w| {
        w.timelines.peek(id).unwrap().rows.iter().filter(|r| matches!(r.key, super::RowKey::TurnCall(s, _) if s == step)).count()
    });
    assert_eq!(folded, 0);
}

#[gpui_kit::test]
fn universal_controls_change_only_bound_rows_in_a_long_history(cx: &mut TestAppContext) {
    use crate::work::turn_event::Authority;
    let (view, cx, id) = history(cx, 1000);
    let step = open_turn(&view, cx, id);
    work(&view, cx).update(cx, |w, cx| {
        let s = w.session_mut(id).unwrap();
        s.apply(
            1,
            Event::Turn(TurnEvent::ToolProposed {
                step,
                call: 1,
                request: 1,
                index: 0,
                id: "visual".into(),
                name: "render_visualization".into(),
                input: crate::work::universal::fixture(),
            }),
        )
        .unwrap();
        let mut close = synthetic::close_turn(step).into_iter();
        s.apply(1, Event::Turn(close.next().unwrap())).unwrap();
        s.apply(
            1,
            Event::Turn(TurnEvent::ToolStarted {
                step,
                call: 1,
                authority: Authority::Policy,
                command: None,
            }),
        )
        .unwrap();
        s.apply(
            1,
            Event::Turn(TurnEvent::ToolCompleted {
                step,
                call: 1,
                ok: true,
                result: "Published".into(),
            }),
        )
        .unwrap();
        s.apply(1, Event::Turn(close.next().unwrap())).unwrap();
        cx.notify();
    });
    draw(cx);
    draw(cx);
    let before = surface_read(&view, cx, |w| w.timelines.peek(id).unwrap().rows.clone());
    reset_counters();
    click(cx, &format!("render-{step}-1-hours-true"));
    draw(cx);
    let after = surface_read(&view, cx, |w| w.timelines.peek(id).unwrap().rows.clone());
    assert_eq!(before.len(), after.len());
    let changed: Vec<_> = before
        .iter()
        .zip(&after)
        .filter(|(a, b)| a != b)
        .map(|(_, b)| b.key)
        .collect();
    assert_eq!(
        changed,
        vec![
            super::RowKey::RenderComponent(step, 1, 0),
            super::RowKey::RenderComponent(step, 1, 2),
            super::RowKey::RenderComponent(step, 1, 3)
        ]
    );
    assert_eq!(frame_stats::take(Counter::RecordsRead), 1);
    assert!(frame_stats::take(Counter::RowsDerived) <= 6);
    assert_eq!(frame_stats::take(Counter::MarkdownBytes), 0);
    let (value, records) = surface_read(&view, cx, |w| {
        let s = w.session(id).unwrap();
        let surface = s.step(step).unwrap().turn().unwrap().calls[0]
            .surface
            .as_ref()
            .unwrap();
        (surface.value(&surface.components[2]), s.records().len())
    });
    assert_eq!(value, 1875.);
    reset_counters();
    draw(cx);
    draw(cx);
    assert_eq!(frame_stats::take(Counter::RowsDerived), 0);
    assert_eq!(
        surface_read(&view, cx, |w| w.session(id).unwrap().records().len()),
        records
    );
}

include!("tree_tests.rs");
