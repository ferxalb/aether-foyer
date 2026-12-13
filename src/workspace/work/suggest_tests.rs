//! Contextual first actions, through real clicks on the rendered chips.

use super::tests::{click, work, work_project};
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn a_suggestion_fills_the_composer_and_runs_nothing(cx: &mut TestAppContext) {
    let (view, cx, _dir) = work_project(cx, "work-suggest");
    click(cx, "work-suggest-0");
    let work = work(&view, cx);
    let (text, steps) = work.read_with(cx, |w, cx| {
        let project = w.context.as_ref().unwrap().id;
        (
            w.composer.read(cx).value().to_string(),
            w.current(project).map_or(0, |s| s.steps().len()),
        )
    });
    assert_eq!(text, crate::onboarding::suggestions().next().unwrap().text);
    assert_eq!(steps, 0, "choosing a suggestion never runs it");
}
