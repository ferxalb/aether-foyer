#[test]
fn universal_tree_edits_survive_writer_restart() {
    use crate::work::{
        synthetic,
        turn_event::{Authority, TurnEvent as T},
    };
    let paths = temp_store("universal-tree");
    let (writer, failures) = Writer::spawn(paths.clone());
    let mut s = WorkSession::new(SessionId(0xc), project("universal"), 100);
    for event in synthetic::open_turn(1, "Estimate") {
        s.apply(101, Event::Turn(event)).unwrap();
    }
    s.apply(
        102,
        Event::Turn(T::ToolProposed {
            step: 1,
            call: 1,
            request: 1,
            index: 0,
            id: "v1".into(),
            name: "render_visualization".into(),
            input: crate::work::universal::frame_budget(),
        }),
    )
    .unwrap();
    let mut close = synthetic::close_turn(1).into_iter();
    s.apply(103, Event::Turn(close.next().unwrap())).unwrap();
    s.apply(
        104,
        Event::Turn(T::ToolStarted {
            step: 1,
            call: 1,
            authority: Authority::Policy,
            command: None,
        }),
    )
    .unwrap();
    s.apply(
        105,
        Event::Turn(T::ToolCompleted {
            step: 1,
            call: 1,
            ok: true,
            result: "Published".into(),
        }),
    )
    .unwrap();
    s.apply(106, Event::Turn(close.next().unwrap())).unwrap();
    save(&writer, &mut s);
    s.apply(
        107,
        Event::Turn(T::ValueChanged {
            step: 1,
            call: 1,
            component: "calls".into(),
            value: 200.,
        }),
    )
    .unwrap();
    save(&writer, &mut s);
    flushed(&writer);
    drop(writer);
    assert!(failures.try_recv().is_err());
    let mut loaded = load(&paths, 999);
    assert!(loaded.unreadable.is_empty());
    let restored = &mut loaded.sessions[0];
    assert!(!restored.skipped.any());
    assert_eq!(restored.export_jsonl(), s.export_jsonl());
    let surface = restored.step(1).unwrap().turn().unwrap().calls[0]
        .surface
        .as_ref()
        .unwrap();
    assert_eq!(
        surface.value(surface.components.iter().find(|c| c.id == "draw").unwrap()),
        16.
    );
    restored
        .apply(
            1000,
            Event::Turn(T::ValueChanged {
                step: 1,
                call: 1,
                component: "cost".into(),
                value: 0.1,
            }),
        )
        .unwrap();
    let surface = restored.step(1).unwrap().turn().unwrap().calls[0]
        .surface
        .as_ref()
        .unwrap();
    assert_eq!(
        surface.value(surface.components.iter().find(|c| c.id == "draw").unwrap()),
        20.
    );
    assert_eq!(restored.steps().len(), 1);
}
