use super::*;

#[test]
fn universal_tree_rejects_invalid_graphs_and_bounds() {
    let mutations: Vec<Box<dyn Fn(&mut Value)>> = vec![
        Box::new(|v| v["root"] = json!("missing")),
        Box::new(|v| v["components"][0]["children"][0] = json!("missing")),
        Box::new(|v| v["components"][0]["children"][0] = json!("sheet")),
        Box::new(|v| v["components"][1]["children"][0] = json!("intro")),
        Box::new(|v| v["components"][1]["children"][1] = json!("title")),
        Box::new(|v| v["components"][0]["children"] = json!(["intro"])),
        Box::new(|v| v["components"][1]["children"] = json!(vec!["title"; 13])),
        Box::new(|v| v["components"][10]["values"] = json!(vec!["/cost"; 33])),
        Box::new(|v| v["components"][10]["values"] = json!(["/unknown"])),
        Box::new(|v| v["components"][2]["onClick"] = json!("execute")),
    ];
    for mutation in mutations {
        let mut spec = frame_budget();
        mutation(&mut spec);
        assert!(Surface::parse(&spec).is_err(), "accepted {spec}");
    }
}

#[test]
fn universal_tree_order_and_local_revisions_are_deterministic() {
    let spec = frame_budget();
    let mut a = Surface::parse(&spec).unwrap();
    let mut reordered = spec.clone();
    reordered["components"].as_array_mut().unwrap().reverse();
    let b = Surface::parse(&reordered).unwrap();
    let names = |s: &Surface| {
        s.roots()
            .iter()
            .map(|&i| s.components[i].id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&a), names(&b));
    let before: Vec<_> = a.roots().iter().map(|&i| a.revision(i)).collect();
    assert!(a.accepts("calls", 140.));
    a.change("calls", 140.);
    let after: Vec<_> = a.roots().iter().map(|&i| a.revision(i)).collect();
    assert_eq!(
        before
            .iter()
            .zip(&after)
            .map(|(a, b)| a != b)
            .collect::<Vec<_>>(),
        [false, true, true, true, false]
    );
    assert_eq!(a.roots().len(), 5);
    assert_eq!(a.components.len(), 16);
    assert_eq!(
        Surface::parse(&spec).unwrap(),
        Surface::parse(&spec).unwrap()
    );
}
