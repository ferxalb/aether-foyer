use super::super::test_support::*;
use super::super::*;
use gpui_kit::TestAppContext;
use gpui_kit::VisualTestContext;
use gpui_kit::{MouseButton, point};

#[gpui_kit::test]
fn splits_route_keys_to_the_focused_pane_and_never_restart_processes(cx: &mut TestAppContext) {
    let (view, cx, p, dir) = split_setup(cx, "splits");
    let first = view.read_with(cx, |t, _| t.terminals[0].id);
    let a = core_of(&view, cx, 0);

    // ⌘D splits right with a new shell that takes the keyboard.
    cx.simulate_keystrokes(pane_keys!().0);
    draw(cx);
    draw(cx);
    let second = view.read_with(cx, |t, _| {
        assert_eq!(t.terminals.len(), 2);
        let l = t.layouts.get(&p).expect("the project is split");
        assert_eq!(l.len(), 2);
        assert_eq!(l.sessions(), [first, t.terminals[1].id]);
        t.terminals[1].id
    });
    let b = core_of(&view, cx, 1);
    assert_ne!(a.pid, b.pid);
    let (view_a, view_b) = view.read_with(cx, |t, cx| {
        (
            t.terminals[0].view.read(cx).focus_handle(cx),
            t.terminals[1].view.read(cx).focus_handle(cx),
        )
    });
    cx.update(|window, _| assert!(view_b.is_focused(window) && !view_a.is_focused(window)));

    // Typing goes to the focused pane only; panes keep independent focus.
    cx.simulate_keystrokes("e c h o space r - $ ( ( 3 + 4 ) ) enter");
    wait_for(cx, "typing in the second pane", |_| {
        b.text().contains("r-7")
    });
    assert!(!a.text().contains("r-7"));
    cx.simulate_keystrokes(concat!(focus_prefix!(), "left"));
    draw(cx);
    assert_eq!(focused_session(&view, cx), first);
    cx.update(|window, _| assert!(view_a.is_focused(window)));
    cx.simulate_keystrokes("e c h o space l - $ ( ( 5 + 4 ) ) enter");
    wait_for(cx, "typing in the first pane", |_| a.text().contains("l-9"));
    assert!(!b.text().contains("l-9"));
    view.read_with(cx, |t, _| {
        assert_eq!(
            t.active_session(p).map(|s| s.id),
            Some(first),
            "the tab bar follows the focused pane"
        )
    });

    // Clicking a pane focuses it.
    view.update_in(cx, |t, _, cx| t.terminal_focused(second, cx));
    assert_eq!(focused_session(&view, cx), second);
    view.update_in(cx, |t, _, cx| t.terminal_focused(first, cx));

    // Moving a session to the other side swaps places; the processes are the same ones.
    cx.simulate_keystrokes(concat!(move_prefix!(), "right"));
    draw(cx);
    view.read_with(cx, |t, _| {
        let l = t.layouts.get(&p).unwrap();
        assert_eq!(l.sessions(), [second, first]);
        assert_eq!(l.focused_session(), first, "focus travels with the session");
    });
    assert!(
        std::sync::Arc::ptr_eq(&a, &core_of(&view, cx, 0))
            && std::sync::Arc::ptr_eq(&b, &core_of(&view, cx, 1))
    );
    assert!(a.exit().is_none() && b.exit().is_none());
    cx.simulate_keystrokes("e c h o space m - $ ( ( 6 + 6 ) ) enter");
    wait_for(cx, "typing after the move", |_| a.text().contains("m-12"));

    // Resizing by keyboard and maximizing.
    let ratio = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
        view.read_with(cx, |t, _| match &t.layouts.get(&p).unwrap().root {
            crate::panes::Node::Split { ratio, .. } => *ratio,
            _ => unreachable!(),
        })
    };
    assert_eq!(ratio(&view, cx), 0.5);
    cx.simulate_keystrokes(concat!(resize_prefix!(), "right"));
    assert!((ratio(&view, cx) - 0.55).abs() < 1e-5);
    cx.simulate_keystrokes(pane_keys!().4);
    view.read_with(cx, |t, _| {
        assert!(t.layouts.get(&p).unwrap().zoomed);
        assert_eq!(t.visible_sessions(p), [first]);
    });
    draw(cx);
    cx.simulate_keystrokes(pane_keys!().4);
    view.read_with(cx, |t, _| assert!(!t.layouts.get(&p).unwrap().zoomed));

    // Closing a pane hides the session; it keeps running and stays a tab.
    cx.simulate_keystrokes(pane_keys!().5);
    view.read_with(cx, |t, _| {
        assert!(t.layouts.is_empty(), "one pane left means no split");
        assert_eq!(t.terminals.len(), 2);
        assert_eq!(t.active_session(p).map(|s| s.id), Some(second));
    });
    assert!(a.exit().is_none() && b.exit().is_none());

    // A hidden session can be shown again in a split without a restart.
    view.update(cx, |t, cx| {
        t.split_with(p, crate::panes::Axis::Column, first, cx)
    });
    view.read_with(cx, |t, _| {
        assert_eq!(t.layouts.get(&p).unwrap().sessions(), [second, first])
    });
    assert!(std::sync::Arc::ptr_eq(&a, &core_of(&view, cx, 0)));
    assert!(a.exit().is_none());
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn closing_sessions_in_splits_keeps_confirmations_and_collapses_panes(cx: &mut TestAppContext) {
    let (view, cx, p, dir) = split_setup(cx, "split-close");
    view.update_in(cx, |t, w, cx| t.split_new(crate::panes::Axis::Row, w, cx));
    view.update_in(cx, |t, w, cx| {
        t.split_new(crate::panes::Axis::Column, w, cx)
    });
    draw(cx);
    let ids: Vec<usize> = view.read_with(cx, |t, _| t.terminals.iter().map(|s| s.id).collect());
    assert_eq!(
        view.read_with(cx, |t, _| t.layouts.get(&p).unwrap().len()),
        3
    );
    let cores: Vec<_> = (0..3).map(|i| core_of(&view, cx, i)).collect();

    // A running session in a pane still asks before it is terminated.
    view.update_in(cx, |t, w, cx| t.request_close_session(ids[1], w, cx));
    view.read_with(cx, |t, _| {
        assert!(
            t.modal_handle.is_open() && matches!(t.modal, Modal::CloseSession(i) if i == ids[1])
        );
        assert_eq!(t.layouts.get(&p).unwrap().len(), 3);
    });
    cx.simulate_keystrokes("escape");
    assert!(cores[1].exit().is_none());
    view.update_in(cx, |t, w, cx| t.request_close_session(ids[1], w, cx));
    view.update_in(cx, |t, w, cx| t.submit_modal(w, cx));
    wait_for(cx, "terminated session", |_| cores[1].exit().is_some());
    view.read_with(cx, |t, _| {
        assert_eq!(t.layouts.get(&p).unwrap().sessions(), [ids[0], ids[2]]);
        assert!(cores[0].exit().is_none() && cores[2].exit().is_none());
        assert_eq!(
            t.active_session(p).map(|s| s.id),
            Some(t.layouts.get(&p).unwrap().focused_session())
        );
    });

    // Removing the project hangs up what is in its panes and forgets the layout.
    view.update(cx, |t, cx| t.remove_project(p, cx));
    view.read_with(cx, |t, _| assert!(t.layouts.is_empty()));
    wait_for(cx, "panes' processes to exit", |_| {
        cores[0].exit().is_some() && cores[2].exit().is_some()
    });
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn tabs_show_sessions_in_the_focused_pane_and_dragging_resizes(cx: &mut TestAppContext) {
    let (view, cx, p, dir) = split_setup(cx, "split-tabs");
    launch(&view, cx, AgentKind::Shell, p);
    let ids: Vec<usize> = view.read_with(cx, |t, _| t.terminals.iter().map(|s| s.id).collect());
    // Split with the first session in a pane beside the active (second) one.
    view.update(cx, |t, cx| {
        t.split_with(p, crate::panes::Axis::Row, ids[0], cx)
    });
    draw(cx);
    draw(cx);
    view.read_with(cx, |t, _| {
        assert_eq!(t.layouts.get(&p).unwrap().sessions(), [ids[1], ids[0]])
    });
    let before = core_of(&view, cx, 1);

    // Launching a third session while split replaces nothing it must not: it takes the
    // focused pane (a tab behaves like a tab), and the displaced session keeps running.
    launch(&view, cx, AgentKind::Shell, p);
    let third = view.read_with(cx, |t, _| t.terminals[2].id);
    view.read_with(cx, |t, _| {
        assert_eq!(t.layouts.get(&p).unwrap().sessions(), [ids[1], third])
    });
    assert!(before.exit().is_none());
    // Selecting the hidden tab swaps it back into the focused pane.
    view.update(cx, |t, cx| t.select_session(p, ids[0], cx));
    view.read_with(cx, |t, _| {
        assert_eq!(t.layouts.get(&p).unwrap().sessions(), [ids[1], ids[0]])
    });
    // Selecting a session shown in the other pane focuses that pane instead.
    view.update(cx, |t, cx| t.select_session(p, ids[1], cx));
    view.read_with(cx, |t, _| {
        let l = t.layouts.get(&p).unwrap();
        assert_eq!(l.focused_session(), ids[1]);
        assert_eq!(l.sessions(), [ids[1], ids[0]]);
    });

    // Dragging the divider changes the split ratio, within limits.
    draw(cx);
    draw(cx);
    let ratio = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
        view.read_with(cx, |t, _| match &t.layouts.get(&p).unwrap().root {
            crate::panes::Node::Split { ratio, .. } => *ratio,
            _ => unreachable!(),
        })
    };
    let start = ratio(&view, cx);
    let (x, y) = view.read_with(cx, |t, _| {
        let crate::panes::Node::Split { extent, .. } = &t.layouts.get(&p).unwrap().root else {
            unreachable!()
        };
        (
            f32::from(t.sidebar_width) + 8. + (extent.get() - 8.) * start + 4.,
            300.,
        )
    });
    cx.simulate_mouse_down(point(px(x), px(y)), MouseButton::Left, Default::default());
    cx.simulate_mouse_move(
        point(px(x + 80.), px(y)),
        MouseButton::Left,
        Default::default(),
    );
    cx.simulate_mouse_up(
        point(px(x + 80.), px(y)),
        MouseButton::Left,
        Default::default(),
    );
    let after = ratio(&view, cx);
    assert!(after > start + 0.02, "dragged from {start} to {after}");
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn find_searches_scrollback_and_escape_returns_to_the_terminal(cx: &mut TestAppContext) {
    let (view, cx, _p, dir) = split_setup(cx, "find");
    let core = core_of(&view, cx, 0);
    core.write(b"for i in $(seq 1 120); do echo \"row $i needle\"; done; echo done-marker\r");
    wait_for(cx, "output", |_| {
        core.text().contains("done-marker") && core.text().matches("needle").count() >= 120
    });
    let term = view.read_with(cx, |t, _| t.terminals[0].view.clone());

    cx.simulate_keystrokes(concat!(m!(), "f"));
    draw(cx);
    draw(cx);
    cx.simulate_input("needle");
    draw(cx);
    let status = term.read_with(cx, |v, _| v.find_status());
    assert!(
        matches!(status, Some((Some(_), n)) if n >= 120),
        "searching scrollback, got {status:?}"
    );
    let first = status.unwrap().0.unwrap();
    cx.simulate_keystrokes("enter");
    let second = term
        .read_with(cx, |v, _| v.find_status())
        .unwrap()
        .0
        .unwrap();
    assert_ne!(first, second, "Enter moves to the next match");
    cx.simulate_keystrokes("shift-enter");
    assert_eq!(
        term.read_with(cx, |v, _| v.find_status())
            .unwrap()
            .0
            .unwrap(),
        first
    );
    assert!(
        !core.text().contains("needlee"),
        "find input never reaches the process"
    );

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(term.read_with(cx, |v, _| v.find_status()).is_none());
    let focus = term.read_with(cx, |v, cx| v.focus_handle(cx));
    cx.update(|window, _| {
        assert!(
            focus.is_focused(window),
            "the terminal has the keyboard again"
        )
    });
    cx.simulate_keystrokes("e c h o space z - $ ( ( 1 + 1 ) ) enter");
    wait_for(cx, "typing after find", |_| core.text().contains("z-2"));
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn tab_menu_split_works_from_an_agent_session(cx: &mut TestAppContext) {
    let (view, cx, p, dir) = split_setup(cx, "tabsplit");
    let fake = script(&dir, "codex", "exec cat");
    view.update(cx, |t, _| t.agents.codex = Some(fake.clone()));
    launch(&view, cx, AgentKind::Codex, p);
    let codex = view.read_with(cx, |t, _| t.terminals[1].id);
    view.update(cx, |t, cx| t.select_session(p, codex, cx));
    view.update(cx, |t, cx| t.load_tab_menu(codex, cx));
    let menu = view.read_with(cx, |t, _| {
        t.terminals
            .iter()
            .find(|s| s.id == codex)
            .unwrap()
            .tab_menu
            .clone()
    });
    cx.update(|w, cx| {
        menu.update(cx, |m, cx| {
            m.open_at(Some(point(px(300.), px(100.))), w, cx)
        })
    });
    cx.run_until_parked();
    // Rename, Move left, (Move right disabled), Split right
    cx.simulate_keystrokes("down down down right");
    // Split right opens a chooser; its first entry is a new shell.
    cx.simulate_keystrokes("enter");
    draw(cx);
    draw(cx);
    view.read_with(cx, |t, _| {
        assert_eq!(t.terminals.len(), 3, "a new shell was started");
        assert!(t.layouts.get(&p).is_some(), "the project is split");
    });
    // Choosing an existing session shows it without starting anything.
    let (shell, codex2) = view.read_with(cx, |t, _| (t.terminals[0].id, t.terminals[1].id));
    view.update(cx, |t, cx| t.close_pane(cx));
    view.update(cx, |t, cx| t.select_session(p, codex2, cx));
    view.update(cx, |t, cx| {
        t.split_with(p, crate::panes::Axis::Row, shell, cx)
    });
    view.read_with(cx, |t, _| {
        assert_eq!(t.terminals.len(), 3);
        assert!(t.layouts.get(&p).unwrap().pane_of(shell).is_some());
    });
    std::fs::remove_dir_all(dir).ok();
}

/// Real mouse clicks on rows of a tab's menu, with several tabs on screen.
#[gpui_kit::test]
fn tab_menu_rows_react_to_mouse_clicks_with_several_tabs(cx: &mut TestAppContext) {
    let (view, cx, p, dir) = split_setup(cx, "tabclick");
    launch(&view, cx, AgentKind::Shell, p);
    let second = view.read_with(cx, |t, _| t.terminals[1].id);
    view.update(cx, |t, cx| t.select_session(p, second, cx));
    view.update(cx, |t, cx| t.load_tab_menu(second, cx));
    draw(cx);
    let menu = view.read_with(cx, |t, _| {
        t.terminals
            .iter()
            .find(|s| s.id == second)
            .unwrap()
            .tab_menu
            .clone()
    });
    cx.update(|w, cx| {
        menu.update(cx, |m, cx| {
            m.open_at(Some(point(px(300.), px(100.))), w, cx)
        })
    });
    draw(cx);
    draw(cx);
    let rename = menu.read_with(cx, |m, _| m.row_bounds(0, 0));
    cx.simulate_mouse_move(rename.center(), None, Default::default());
    draw(cx);
    cx.simulate_click(rename.center(), Default::default());
    draw(cx);
    let renamed = view.read_with(cx, |t, _| matches!(t.modal, Modal::RenameSession(_)));
    assert!(
        renamed,
        "a mouse click on Rename opens its dialog with two tabs open"
    );
    cx.simulate_keystrokes("escape");
    view.update(cx, |t, cx| t.load_tab_menu(second, cx));
    cx.update(|w, cx| {
        menu.update(cx, |m, cx| {
            m.open_at(Some(point(px(300.), px(100.))), w, cx)
        })
    });
    draw(cx);
    draw(cx);
    let row = menu.read_with(cx, |m, _| m.row_bounds(0, 4));
    cx.simulate_mouse_move(row.center(), None, Default::default());
    draw(cx);
    cx.simulate_click(row.center(), Default::default());
    draw(cx);
    let row = menu.read_with(cx, |m, _| m.row_bounds(1, 0));
    cx.simulate_mouse_move(row.center(), None, Default::default());
    draw(cx);
    cx.simulate_click(row.center(), Default::default());
    draw(cx);
    draw(cx);
    let n = view.read_with(cx, |t, _| t.terminals.len());
    assert_eq!(n, 3, "clicking New shell in the submenu starts a shell");
    std::fs::remove_dir_all(dir).ok();
}
