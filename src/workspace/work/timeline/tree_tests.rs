#[gpui_kit::test]
fn universal_tree_controls_preserve_virtualization(cx: &mut TestAppContext) {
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
                input: crate::work::universal::frame_budget(),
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
    click(cx, &format!("render-{step}-1-calls-true"));
    draw(cx);
    let after = surface_read(&view, cx, |w| w.timelines.peek(id).unwrap().rows.clone());
    assert_eq!(before.len(), after.len());
    let changed: Vec<_> = before
        .iter()
        .zip(&after)
        .filter(|(a, b)| a != b)
        .map(|(_, b)| b.key)
        .collect();
    assert_eq!(changed.len(), 3);
    assert_eq!(frame_stats::take(Counter::RecordsRead), 1);
    assert!(frame_stats::take(Counter::RowsDerived) <= 8);
    assert_eq!(frame_stats::take(Counter::MarkdownBytes), 0);
    let (value, records) = surface_read(&view, cx, |w| {
        let s = w.session(id).unwrap();
        let surface = s.step(step).unwrap().turn().unwrap().calls[0]
            .surface
            .as_ref()
            .unwrap();
        (
            surface.value(surface.components.iter().find(|c| c.id == "draw").unwrap()),
            s.records().len(),
        )
    });
    assert!((value - 11.2).abs() < 1e-9);
    reset_counters();
    draw(cx);
    draw(cx);
    assert_eq!(frame_stats::take(Counter::RowsDerived), 0);
    assert_eq!(
        surface_read(&view, cx, |w| w.session(id).unwrap().records().len()),
        records
    );
}
