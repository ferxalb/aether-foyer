//! A turn's records reach only the work surface: the workspace view is notified for status
//! changes, never per record, and the session grows by appending (earlier records are never
//! rebuilt or replayed while the turn runs).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde_json::json;

use super::super::*;
use super::agent_tests::setup;
use super::tests::{with_session, work};
use crate::harness::provider::StreamEvent;
use crate::harness::scripted::{Reply, answer, tools};
use crate::work::turn::TurnState;
use gpui_kit::TestAppContext;

fn chatty() -> Vec<Reply> {
    let mut events: Vec<StreamEvent> = (0..300)
        .map(|i| StreamEvent::Text {
            index: 0,
            text: format!("word{i} "),
        })
        .collect();
    let text: String = (0..300).map(|i| format!("word{i} ")).collect();
    events.push(StreamEvent::Completed(
        crate::harness::provider::Completion {
            stop: "end_turn".into(),
            usage: Default::default(),
            message: json!({"role": "assistant", "content": [{"type": "text", "text": text}]}),
        },
    ));
    vec![
        tools("Looking first.", &[("i1", "list_files", json!({}))]),
        Reply::Events(events),
    ]
}

#[gpui_kit::test]
fn turn_records_update_the_work_surface_without_rebuilding_the_workspace(cx: &mut TestAppContext) {
    let (view, cx, repo) = setup(cx, "ui-incremental", chatty());
    let surface = work(&view, cx);
    let workspace_notes = Rc::new(Cell::new(0usize));
    let surface_notes = Rc::new(Cell::new(0usize));
    let snapshots: Rc<RefCell<Vec<String>>> = Rc::default();
    let (w, s, snaps) = (
        workspace_notes.clone(),
        surface_notes.clone(),
        snapshots.clone(),
    );
    let project = surface.read_with(cx, |w, _| w.context.as_ref().unwrap().id);
    let _subs = cx.update(|_, app| {
        (
            app.observe(&view, move |_, _| w.set(w.get() + 1)),
            app.observe(&surface, move |e, app| {
                s.set(s.get() + 1);
                if let Some(session) = e.read(app).current(project) {
                    snaps.borrow_mut().push(session.export_jsonl());
                }
            }),
        )
    });
    cx.simulate_input("explain the project");
    cx.simulate_keystrokes("enter");
    super::agent_tests::wait_ended(&view, cx);
    let records = with_session(&view, cx, |s| s.export_jsonl().lines().count());
    let (ws, sf) = (workspace_notes.get(), surface_notes.get());
    assert!(sf >= 3, "the surface was notified {sf} times");
    assert!(
        ws <= 6,
        "the workspace was notified {ws} times for {records} records"
    );
    assert!(ws < sf, "workspace {ws} vs surface {sf}");
    let snaps = snapshots.borrow();
    for pair in snaps.windows(2) {
        assert!(
            pair[1].starts_with(&pair[0]),
            "a record was rewritten mid-turn"
        );
    }
    assert!(matches!(
        with_session(&view, cx, |s| s
            .steps()
            .iter()
            .find_map(|st| st.turn())
            .map(|t| t.state())),
        Some(TurnState::Ended(_))
    ));
    eprintln!("records={records} surface_notifications={sf} workspace_notifications={ws}");
    repo.remove();
}
