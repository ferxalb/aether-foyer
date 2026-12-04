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
            let step = publish_visualization(s, spec);
            assert_visualization_value(s, step, control, low);
            (id, step)
        });
        timed_draw(cx);
        let mut warm = (0..100).map(|_| timed_draw(cx)).collect::<Vec<_>>();
        report(&format!("{name}_warm"), 1000, &mut warm, cx);
        let mut edits = Vec::new();
        for i in 0..100 {
            let value = if i % 2 == 0 { high } else { low };
            surface.update(cx, |w, _| {
                let s = w.session_mut(id).unwrap();
                s.apply(
                    8 + i,
                    Event::Turn(TurnEvent::ValueChanged {
                        step,
                        call: 1,
                        component: control.into(),
                        value,
                    }),
                )
                .unwrap();
                assert_visualization_value(s, step, control, value);
            });
            edits.push(timed_draw(cx));
        }
        report(&format!("{name}_edit"), 1000, &mut edits, cx);
    }
}

fn publish_visualization(
    s: &mut crate::work::session::WorkSession,
    spec: serde_json::Value,
) -> u32 {
    let step = s.next_step_id();
    let mut close = synthetic::close_turn(step).into_iter();
    let events = synthetic::open_turn(step, "Frame budget")
        .into_iter()
        .chain([
            TurnEvent::ToolProposed {
                step,
                call: 1,
                request: 1,
                index: 0,
                id: "visual".into(),
                name: "render_visualization".into(),
                input: spec,
            },
            close.next().unwrap(),
            TurnEvent::ToolStarted {
                step,
                call: 1,
                authority: crate::work::turn_event::Authority::Policy,
                command: None,
            },
            TurnEvent::ToolCompleted {
                step,
                call: 1,
                ok: true,
                result: "Published".into(),
            },
            close.next().unwrap(),
        ]);
    for (index, event) in events.enumerate() {
        s.apply(1 + index as u64, Event::Turn(event)).unwrap();
    }
    step
}

fn assert_visualization_value(
    s: &crate::work::session::WorkSession,
    step: u32,
    control: &str,
    expected: f64,
) {
    let surface = s.step(step).unwrap().turn().unwrap().calls[0]
        .surface
        .as_ref()
        .expect("completed visualization should materialize a surface");
    let component = surface.components.iter().find(|c| c.id == control).unwrap();
    assert_eq!(surface.value(component), expected, "control {control}");
}
