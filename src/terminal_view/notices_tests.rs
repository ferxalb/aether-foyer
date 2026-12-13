use super::*;
use gpui_kit::{TestAppContext, VisualTestContext};
use std::time::Duration;

fn session(cx: &mut TestAppContext) -> (Entity<TerminalView>, &mut VisualTestContext) {
    cx.update(crate::ui::theme::init);
    cx.executor().allow_parking();
    let (core, rx) = Core::spawn(&crate::terminal::SpawnSpec {
        program: crate::terminal::posix_sh().into(),
        args: vec![],
        cwd: std::env::temp_dir(),
        env: vec![],
        cols: 80,
        rows: 24,
    })
    .unwrap();
    cx.add_window_view(move |window, cx| TerminalView::new(core, rx, "Shell".into(), window, cx))
}

fn request(view: &Entity<TerminalView>, cx: &mut VisualTestContext, payload: &str) {
    let core = view.read_with(cx, |v, _| v.core.clone());
    assert!(core.write(format!("printf '\\033]52;c;{payload}\\007'\r").as_bytes()));
    let start = Instant::now();
    while !view.read_with(cx, |v, _| v.notices.clipboard.is_some()) {
        assert!(start.elapsed() < Duration::from_secs(10));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.update(|w, cx| w.draw(cx).clear(cx));
}

#[gpui_kit::test]
fn remote_clipboard_requires_a_real_click_and_permission_is_session_local(cx: &mut TestAppContext) {
    let (view, cx) = session(cx);
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("original".into())));
    request(&view, cx, "aGVsbG8=");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())),
        Some("original".into())
    );
    let bounds = cx.debug_bounds("clipboard-allow-target").unwrap();
    cx.simulate_click(bounds.center(), Default::default());
    cx.update(|window, cx| assert!(view.read(cx).focus.is_focused(window)));
    assert!(view.read_with(cx, |v, _| matches!(
        v.notices.policy,
        ClipboardPolicy::Allow
    )));
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())),
        Some("hello".into())
    );
    view.update(cx, |v, cx| v.receive_clipboard("next".into(), cx));
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())),
        Some("next".into())
    );
    assert!(matches!(Notices::default().policy, ClipboardPolicy::Ask));
}

#[gpui_kit::test]
fn ignoring_remote_clipboard_does_not_interrupt_the_agent(cx: &mut TestAppContext) {
    let (view, cx) = session(cx);
    request(&view, cx, "aGVsbG8=");
    let bounds = cx.debug_bounds("clipboard-ignore-target").unwrap();
    cx.simulate_click(bounds.center(), Default::default());
    cx.update(|window, cx| assert!(view.read(cx).focus.is_focused(window)));
    view.update(cx, |v, cx| v.receive_clipboard("ignored".into(), cx));
    assert!(view.read_with(cx, |v, _| v.notices.clipboard.is_none()));
    assert!(view.read_with(cx, |v, _| matches!(
        v.notices.policy,
        ClipboardPolicy::Ignore
    )));
    assert!(view.read_with(cx, |v, _| v.core.exit().is_none()));
}

#[gpui_kit::test]
fn oversized_paste_shows_feedback_without_queuing_a_prefix(cx: &mut TestAppContext) {
    let (view, cx) = session(cx);
    cx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(
            "x".repeat(crate::terminal::MAX_INPUT_BYTES),
        ))
    });
    view.update(cx, |v, cx| v.paste(cx));
    assert!(view.read_with(cx, |v, _| v.notices.input.is_some()));
    assert_eq!(view.read_with(cx, |v, _| v.core.pending_input()), 0);
}
