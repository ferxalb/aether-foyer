//! Unsent composer text stays with its project when switching by clicking the sidebar.

use super::super::test_support::*;
use super::super::*;
use super::tests::{click, composer_focused, work};
use gpui_kit::TestAppContext;

fn composer_text(view: &Entity<Workspace>, cx: &mut gpui_kit::VisualTestContext) -> String {
    let work = work(view, cx);
    work.read_with(cx, |w, cx| w.composer.read(cx).value().to_string())
}

#[gpui_kit::test]
fn drafts_stay_with_their_project_and_never_run(cx: &mut TestAppContext) {
    let (a, b) = (tmp("draft-a"), tmp("draft-b"));
    let config = Config {
        projects: vec![("a".into(), Some(a.clone())), ("b".into(), Some(b.clone()))],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    draw(cx);
    draw(cx);
    let ids: Vec<usize> = view.read_with(cx, |t, _| t.projects.iter().map(|p| p.id).collect());
    assert!(composer_focused(&view, cx));
    cx.simulate_input("touch made-by-a");
    click(cx, &format!("project-row-{}", ids[1]));
    draw(cx);
    assert_eq!(
        composer_text(&view, cx),
        "",
        "b starts with its own empty composer"
    );
    cx.simulate_input("echo b");
    click(cx, &format!("project-row-{}", ids[0]));
    draw(cx);
    assert_eq!(composer_text(&view, cx), "touch made-by-a");
    click(cx, &format!("project-row-{}", ids[1]));
    draw(cx);
    assert_eq!(composer_text(&view, cx), "echo b");
    assert!(!a.join("made-by-a").exists() && !b.join("made-by-a").exists());
    let ran =
        work(&view, cx).read_with(cx, |w, _| w.sessions.iter().any(|s| !s.steps().is_empty()));
    assert!(!ran, "switching never submits");
    std::fs::remove_dir_all(a).ok();
    std::fs::remove_dir_all(b).ok();
}
