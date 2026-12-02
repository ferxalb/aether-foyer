//! Quitting through the real key binding. The quit shortcut reaches the app-level `Quit`
//! handler while the window is still dispatching the keystroke, so the handler must not need to
//! re-enter the window to ask for confirmation.

use super::super::test_support::*;
use super::super::*;
use gpui_kit::TestAppContext;

const QUIT_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-q"
} else {
    "ctrl-q"
};

#[gpui_kit::test]
fn the_quit_shortcut_asks_while_a_process_runs(cx: &mut TestAppContext) {
    let dir = tmp("quit-key");
    let config = Config {
        projects: vec![("p".into(), Some(dir.clone()))],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    cx.update(|_, cx| super::super::app_menu::install_menus(cx));
    let p = view.read_with(cx, |t, _| t.projects[0].id);
    launch(&view, cx, AgentKind::Shell, p);
    // Focus the workspace root, as after clicking the sidebar.
    view.update_in(cx, |t, window, cx| window.focus(&t.focus, cx));
    draw(cx);
    cx.simulate_keystrokes(QUIT_KEY);
    draw(cx);
    view.read_with(cx, |t, _| {
        assert!(
            t.modal_handle.is_open() && matches!(t.modal, Modal::Quit) && !t.quit_now,
            "quitting with a running process must ask first"
        );
    });
    std::fs::remove_dir_all(dir).ok();
}
