use super::*;
use gpui_kit::{Modifiers, TestAppContext};
use std::time::Duration;

#[gpui_kit::test]
fn shift_events_reach_the_live_session_without_synthetic_key_char(cx: &mut TestAppContext) {
    cx.update(crate::ui::theme::init);
    cx.executor().allow_parking();
    let (core, rx) = Core::spawn(&crate::terminal::SpawnSpec {
        program: "/bin/cat".into(),
        args: vec![],
        cwd: std::env::temp_dir(),
        env: vec![],
        cols: 80,
        rows: 24,
    })
    .unwrap();
    let output = core.clone();
    let (view, cx) = cx
        .add_window_view(move |window, cx| TerminalView::new(core, rx, "Shell".into(), window, cx));
    cx.update(|window, cx| {
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
        window.draw(cx).clear(cx);
    });
    for key_char in [None, Some("a".into())] {
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                key: "a".into(),
                key_char,
            },
            is_held: false,
            prefer_character_input: false,
        });
    }
    cx.simulate_capslock_change(true);
    for shift in [false, true] {
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Modifiers {
                    shift,
                    ..Modifiers::default()
                },
                key: "a".into(),
                key_char: Some("a".into()),
            },
            is_held: false,
            prefer_character_input: false,
        });
    }

    let start = Instant::now();
    while !output.text().contains("AAAa") {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Shift text did not reach the PTY"
        );
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}
