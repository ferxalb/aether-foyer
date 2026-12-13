use super::super::test_support::*;
use super::super::*;
use gpui_kit::TestAppContext;
use gpui_kit::VisualTestContext;
use gpui_kit::point;

#[gpui_kit::test]
fn tabs_rename_reorder_and_custom_commands(cx: &mut TestAppContext) {
    let dir = tmp("tabs");
    let config = Config {
        projects: vec![("p".into(), Some(dir.clone()))],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    let p = view.read_with(cx, |t, _| t.projects[0].id);
    for _ in 0..3 {
        launch(&view, cx, AgentKind::Shell, p);
    }
    let header = cx.debug_bounds("main-header").unwrap();
    let toolbar = cx.debug_bounds("terminal-toolbar").unwrap();
    assert_eq!(toolbar.origin.y, header.bottom());

    let ids = |cx: &mut VisualTestContext| {
        view.read_with(cx, |t, _| {
            t.project_sessions(p).map(|s| s.id).collect::<Vec<_>>()
        })
    };
    let [a, b, c] = ids(cx)[..] else { panic!() };

    view.update(cx, |t, cx| t.move_session(c, -1, cx));
    assert_eq!(ids(cx), [a, c, b]);
    view.update(cx, |t, cx| t.move_session(a, -1, cx));
    assert_eq!(ids(cx), [a, c, b], "the first tab cannot move left");
    view.update(cx, |t, cx| t.move_session(a, 1, cx));
    assert_eq!(ids(cx), [c, a, b]);

    // Rename through the dialog; an empty name goes back to the automatic one.
    cx.update(|w, cx| view.update(cx, |t, cx| t.open_modal(Modal::RenameSession(a), w, cx)));
    cx.simulate_keystrokes(concat!(m!(), "a"));
    cx.simulate_input("build");
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |t, cx| {
        let s = t.terminals.iter().find(|s| s.id == a).unwrap();
        assert_eq!(t.session_label(s, cx).as_ref(), "build");
    });
    view.update(cx, |t, cx| t.rename_session(a, "  ", cx));
    view.read_with(cx, |t, _| {
        assert!(
            t.terminals
                .iter()
                .find(|s| s.id == a)
                .unwrap()
                .name
                .is_none()
        )
    });

    // Right-click loads that tab's menu; its first entry renames that very session.
    let (abc_a, abc_c) = (a, c);
    view.update(cx, |t, cx| t.select_session(p, abc_a, cx));
    view.update(cx, |t, cx| t.load_tab_menu(abc_c, cx));
    let menu = view.read_with(cx, |t, _| {
        t.terminals
            .iter()
            .find(|s| s.id == abc_c)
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
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |t, _| {
        assert!(matches!(t.modal, Modal::RenameSession(i) if i == abc_c))
    });
    cx.simulate_keystrokes("escape");

    // A custom command runs through the shell and is remembered, newest first, without duplicates.
    view.update_in(cx, |t, w, cx| {
        t.launch_command("echo custom-$((20+22))", p, w, cx)
    });
    let core = core_of(&view, cx, 3);
    wait_for(cx, "custom output", |_| core.text().contains("custom-42"));
    view.update_in(cx, |t, w, cx| t.launch_command("echo second", p, w, cx));
    view.update_in(cx, |t, w, cx| {
        t.launch_command("echo custom-$((20+22))", p, w, cx)
    });
    view.read_with(cx, |t, _| {
        assert_eq!(t.commands, ["echo custom-$((20+22))", "echo second"]);
        assert_eq!(t.terminals[3].kind, AgentKind::Custom);
    });
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn switcher_spans_projects_and_attention_navigates_from_settings(cx: &mut TestAppContext) {
    let dir = tmp("attn");
    let fake = script(&dir, "claude", "exec cat");
    let config = Config {
        projects: vec![
            ("one".into(), Some(dir.clone())),
            ("two".into(), Some(dir.clone())),
        ],
        selected: Some(0),
        track_claude: true,
        ..Config::default()
    };
    let (view, cx) = open(cx, config, Some(dir.join("config").join("config")));
    with_shell(&view, cx);
    view.update(cx, |t, _| t.agents.claude = Some(fake.clone()));
    let (one, two) = view.read_with(cx, |t, _| (t.projects[0].id, t.projects[1].id));
    launch(&view, cx, AgentKind::Shell, one);
    launch(&view, cx, AgentKind::Claude, two);
    launch(&view, cx, AgentKind::Shell, two);
    let claude = view.read_with(cx, |t, _| t.terminals[1].id);

    // The switcher lists every session of every project, grouped by project.
    let items = view.read_with(cx, |t, cx| t.switcher_items(cx).len());
    assert_eq!(items, 3);
    view.update(cx, |t, _| t.selected = Some(one));
    draw(cx);
    draw(cx);
    cx.simulate_keystrokes(concat!(m!(), "p"));
    assert!(view.read_with(cx, |t, _| t.switcher_handle.is_open()));
    cx.simulate_input("claude");
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |t, _| {
        assert!(!t.switcher_handle.is_open());
        assert_eq!(
            (t.selected, t.active_session(two).map(|s| s.id)),
            (Some(two), Some(claude))
        );
    });

    // Nothing reported yet: no attention is invented.
    draw(cx);
    view.read_with(cx, |t, _| {
        assert!(t.attention.is_empty() && !t.project_needs_input(two))
    });

    // A real hook report arrives while Settings is open and project one is selected.
    view.update(cx, |t, _| {
        t.selected = Some(one);
        t.settings = Some(Section::General);
    });
    let launch_id = view.read_with(cx, |t, _| t.terminals[1].launch_id.clone().unwrap());
    let log = dir
        .join("config")
        .join("sessions")
        .join(format!("{launch_id}.log"));
    let line = agent::event_line(
        r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash"}"#,
        agent::now_ms(),
    )
    .unwrap();
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&log)
        .unwrap()
        .write_all(line.as_bytes())
        .unwrap();
    view.update(cx, |t, cx| t.refresh_sessions(cx));
    draw(cx);
    view.read_with(cx, |t, cx| {
        assert_eq!(t.attention.len(), 1);
        assert_eq!(
            (t.attention[0].session, t.attention[0].project),
            (claude, two)
        );
        assert_eq!(t.project_attention(two), 1);
        assert!(t.project_badge(two, cx).is_some());
    });

    // Choosing it in the attention list leaves Settings and lands on that session.
    view.update(cx, |t, cx| t.focus_session(claude, cx));
    view.read_with(cx, |t, _| {
        assert!(t.settings.is_none());
        assert_eq!(
            (t.selected, t.active_session(two).map(|s| s.id)),
            (Some(two), Some(claude))
        );
    });

    // A failed exit raises attention until the user has looked at it.
    launch(&view, cx, AgentKind::Shell, one);
    let core = core_of(&view, cx, 3);
    let sh = view.read_with(cx, |t, _| t.terminals[3].id);
    view.update(cx, |t, cx| t.select_session(two, claude, cx));
    core.write(b"exit 5\r");
    wait_for(cx, "exit", |cx| {
        view.read_with(cx, |t, cx| t.terminals[3].view.read(cx).exited().is_some())
    });
    draw(cx);
    view.read_with(cx, |t, _| {
        assert!(
            t.attention
                .iter()
                .any(|a| a.session == sh && a.reason == terminals::Reason::Failed(5))
        );
    });
    view.update(cx, |t, cx| t.focus_session(sh, cx));
    draw(cx);
    view.read_with(cx, |t, _| {
        assert!(!t.attention.iter().any(|a| a.session == sh))
    });
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn tracking_failure_still_starts_the_agent_untracked(cx: &mut TestAppContext) {
    let dir = tmp("trackfail");
    let fake = script(&dir, "claude", "echo UNTRACKED-OK; exec cat");
    // The config directory is a plain file, so the hooks file cannot be written.
    let blocker = dir.join("blocked");
    std::fs::write(&blocker, "x").unwrap();
    let config = Config {
        projects: vec![("p".into(), Some(dir.clone()))],
        selected: Some(0),
        track_claude: true,
        ..Config::default()
    };
    let (view, cx) = open(cx, config, Some(blocker.join("config")));
    with_shell(&view, cx);
    view.update(cx, |t, _| t.agents.claude = Some(fake));
    let p = view.read_with(cx, |t, _| t.projects[0].id);
    launch(&view, cx, AgentKind::Claude, p);
    let core = core_of(&view, cx, 0);
    wait_for(cx, "agent banner", |_| core.text().contains("UNTRACKED-OK"));
    view.read_with(cx, |t, _| {
        assert!(t.terminals[0].launch_id.is_none());
        assert!(
            t.agent_notice
                .as_ref()
                .is_some_and(|n| n.contains("without it")),
            "{:?}",
            t.agent_notice
        );
    });
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn quit_asks_while_sessions_run_and_history_can_be_disabled(cx: &mut TestAppContext) {
    let dir = tmp("quit");
    let config = Config {
        projects: vec![("p".into(), Some(dir.clone()))],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    let p = view.read_with(cx, |t, _| t.projects[0].id);
    launch(&view, cx, AgentKind::Shell, p);
    view.update_in(cx, |t, w, cx| t.request_quit(w, cx));
    view.read_with(cx, |t, _| {
        assert!(t.modal_handle.is_open() && matches!(t.modal, Modal::Quit) && !t.quit_now);
    });
    cx.simulate_keystrokes("escape");

    view.update_in(cx, |t, w, cx| t.launch_command("echo one", p, w, cx));
    assert_eq!(view.read_with(cx, |t, _| t.commands.clone()), ["echo one"]);
    view.update(cx, |t, _| {
        t.remember_commands = false;
        t.commands.clear();
    });
    view.update_in(cx, |t, w, cx| t.launch_command("echo two", p, w, cx));
    view.read_with(cx, |t, _| {
        assert!(
            t.commands.is_empty(),
            "nothing is remembered while disabled"
        )
    });
    std::fs::remove_dir_all(dir).ok();
}
