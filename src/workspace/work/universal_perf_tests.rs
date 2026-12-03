/// Compare both contracts on the same native test renderer after 1,000 history units.
#[gpui_kit::test]
#[ignore]
fn perf_universal_contracts(cx: &mut TestAppContext) {
    for (name, spec, control, low, high) in [
        (
            "universal_v1",
            crate::work::universal::fixture(),
            "hours",
            20.,
            25.,
        ),
        (
            "universal_v2",
            crate::work::universal::frame_budget(),
            "calls",
            120.,
            140.,
        ),
    ] {
        let (view, cx) = history(cx, 1000);
        let surface = work(&view, cx);
        let (id, step) = surface.update(cx, |w, _| {
            let project = w.context.as_ref().unwrap().id;
            let id = w.ensure_session(project).unwrap();
            let s = w.session_mut(id).unwrap();
            let step = s.next_step_id();
            for e in synthetic::open_turn(step, "Frame budget") {
                s.apply(1, Event::Turn(e)).unwrap();
            }
            s.apply(
                1,
                Event::Turn(TurnEvent::ToolProposed {
                    step,
                    call: 1,
                    request: 1,
                    index: 0,
                    id: "visual".into(),
                    name: "render_visualization".into(),
                    input: spec,
                }),
            )
            .unwrap();
            (id, step)
        });
        timed_draw(cx);
        let mut warm = (0..100).map(|_| timed_draw(cx)).collect::<Vec<_>>();
        report(&format!("{name}_warm"), 1000, &mut warm, cx);
        let mut edits = Vec::new();
        for i in 0..100 {
            surface.update(cx, |w, _| {
                w.session_mut(id)
                    .unwrap()
                    .apply(
                        2 + i,
                        Event::Turn(TurnEvent::ValueChanged {
                            step,
                            call: 1,
                            component: control.into(),
                            value: if i % 2 == 0 { high } else { low },
                        }),
                    )
                    .unwrap();
            });
            edits.push(timed_draw(cx));
        }
        report(&format!("{name}_edit"), 1000, &mut edits, cx);
    }
}
