use super::super::test_support::*;
use super::super::*;
use gpui_kit::{MouseButton, point};
use gpui_kit::{TestAppContext, VisualTestContext};

#[gpui_kit::test]
fn shortcuts_drive_palette_settings_sidebar_and_search(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, seeded(), None);
    let state = |cx: &mut VisualTestContext| {
        view.read_with(cx, |t, _| {
            (
                t.palette_handle.is_open(),
                t.settings.is_some(),
                t.sidebar_open,
                t.modal_handle.is_open(),
            )
        })
    };
    cx.simulate_keystrokes(concat!(m!(), "k"));
    assert_eq!(
        state(cx),
        (true, false, true, false),
        "cmd-k opens the palette"
    );
    cx.simulate_keystrokes("escape");
    assert!(!state(cx).0, "escape closes the palette");
    cx.simulate_keystrokes(concat!(m!(), ","));
    assert!(state(cx).1, "cmd-, opens settings");
    cx.simulate_keystrokes("escape");
    assert!(!state(cx).1, "escape leaves settings");
    cx.simulate_keystrokes(concat!(m!(), "b"));
    assert!(!state(cx).2, "cmd-b collapses the sidebar");
    cx.simulate_keystrokes(concat!(m!(), "b"));
    assert!(state(cx).2);
    cx.simulate_keystrokes(concat!(m!(), "n"));
    assert!(state(cx).3, "cmd-n opens the dialog");
    cx.simulate_keystrokes("escape");
    assert!(!state(cx).3, "escape closes the dialog");
    cx.simulate_keystrokes(concat!(m!(), "f"));
    let focused = view.read_with(cx, |t, cx| t.search.read(cx).focus_handle(cx));
    cx.update(|window, _| assert!(focused.is_focused(window), "cmd-f focuses search"));
}

#[gpui_kit::test]
fn dialog_creates_renames_and_removes_with_the_keyboard(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, Config::default(), None);
    cx.simulate_keystrokes(concat!(m!(), "n"));
    cx.simulate_input("Demo");
    cx.simulate_keystrokes("enter");
    let names = |cx: &mut VisualTestContext| {
        view.read_with(cx, |t, _| {
            t.projects
                .iter()
                .map(|p| p.name.to_string())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(names(cx), ["Demo"]);
    assert!(!view.read_with(cx, |t, _| t.modal_handle.is_open()));
    // Focus returns to the workspace so shortcuts keep working.
    cx.simulate_keystrokes(concat!(m!(), "k"));
    assert!(view.read_with(cx, |t, _| t.palette_handle.is_open()));
    cx.simulate_keystrokes("escape");
    // Palette search field is focused: type to filter, Enter opens the match.
    view.update(cx, |t, _| t.selected = None);
    cx.simulate_keystrokes(concat!(m!(), "k"));
    cx.simulate_input("dem");
    cx.simulate_keystrokes("enter");
    assert!(view.read_with(cx, |t, _| t.selected.is_some()
        && !t.palette_handle.is_open()));

    let id = view.read_with(cx, |t, _| t.projects[0].id);
    cx.update(|window, cx| view.update(cx, |t, cx| t.open_modal(Modal::Rename(id), window, cx)));
    cx.simulate_keystrokes(concat!(m!(), "a"));
    cx.simulate_input("Renamed");
    cx.simulate_keystrokes("enter");
    assert_eq!(names(cx), ["Renamed"]);

    cx.update(|window, cx| view.update(cx, |t, cx| t.open_modal(Modal::Remove(id), window, cx)));
    cx.simulate_keystrokes("escape");
    assert_eq!(names(cx), ["Renamed"], "escape cancels removal");
}

#[gpui_kit::test]
fn context_menu_opens_and_navigates_by_keyboard(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, seeded(), None);
    let menu = view.read_with(cx, |t, _| t.projects[1].menu.clone());
    cx.update(|window, cx| {
        menu.update(cx, |m, cx| {
            m.open_at(Some(point(px(300.), px(200.))), window, cx)
        })
    });
    cx.run_until_parked();
    assert!(menu.read_with(cx, |m, _| m.is_open()));
    // Open (selected by default) → down → Rename…
    cx.simulate_keystrokes("down enter");
    assert!(
        !menu.read_with(cx, |m, _| m.is_open()),
        "activating closes the menu"
    );
    assert!(matches!(
        view.read_with(cx, |t, _| t.modal.clone()),
        Modal::Rename(_)
    ));
    assert!(view.read_with(cx, |t, _| t.modal_handle.is_open()));
    cx.simulate_keystrokes("escape");

    cx.update(|window, cx| {
        menu.update(cx, |m, cx| {
            m.open_at(Some(point(px(300.), px(200.))), window, cx)
        })
    });
    cx.simulate_keystrokes("escape");
    assert!(
        !menu.read_with(cx, |m, _| m.is_open()),
        "escape dismisses the menu"
    );
}

#[gpui_kit::test]
fn sidebar_resizes_by_drag_within_limits(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, seeded(), None);
    let start = view.read_with(cx, |t, _| f32::from(t.sidebar_width));
    let y = px(300.);
    let handle = px(start + 4.);
    cx.simulate_mouse_down(point(handle, y), MouseButton::Left, Default::default());
    cx.simulate_mouse_move(
        point(handle + px(60.), y),
        MouseButton::Left,
        Default::default(),
    );
    cx.simulate_mouse_up(
        point(handle + px(60.), y),
        MouseButton::Left,
        Default::default(),
    );
    let after = view.read_with(cx, |t, _| f32::from(t.sidebar_width));
    assert!(
        (after - (start + 60.)).abs() < 2.,
        "dragged from {start} to {after}"
    );

    cx.simulate_mouse_down(
        point(px(after + 4.), y),
        MouseButton::Left,
        Default::default(),
    );
    cx.simulate_mouse_move(point(px(2000.), y), MouseButton::Left, Default::default());
    cx.simulate_mouse_up(point(px(2000.), y), MouseButton::Left, Default::default());
    let clamped = view.read_with(cx, |t, _| f32::from(t.sidebar_width));
    assert!(clamped <= 420.01, "max width respected, got {clamped}");
}

#[gpui_kit::test]
fn state_persists_and_restores(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("foyer-ws-{}", std::process::id()));
    let path = dir.join("config");
    let (view, cx) = open(cx, seeded(), Some(path.clone()));
    cx.simulate_keystrokes(concat!(m!(), "b"));
    cx.update(|window, cx| {
        view.update(cx, |t, cx| {
            t.add_project("delta".into(), Some("/tmp/delta".into()), cx);
            t.set_appearance(Appearance::Light, cx);
            let _ = window;
        })
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    let saved = Config::load(&path);
    assert_eq!(saved.projects.len(), 4);
    assert_eq!(
        saved.projects[3],
        ("delta".to_string(), Some("/tmp/delta".into()))
    );
    assert_eq!(saved.selected, Some(3));
    assert_eq!(saved.appearance, "light");
    assert!(!saved.sidebar_open);
    assert!(!path.with_extension("tmp").exists());
    std::fs::remove_dir_all(dir).ok();
}
