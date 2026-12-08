use super::super::test_support::*;
use super::super::*;
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn sessions_are_independent_real_terminals_scoped_to_projects(cx: &mut TestAppContext) {
    let dir = tmp("sessions");
    let project = dir.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let config = Config {
        projects: vec![
            ("proj".into(), Some(project.clone())),
            ("other".into(), Some(dir.clone())),
        ],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    let (p, other) = view.read_with(cx, |t, _| (t.projects[0].id, t.projects[1].id));

    launch(&view, cx, AgentKind::Shell, p);
    launch(&view, cx, AgentKind::Shell, p);
    launch(&view, cx, AgentKind::Shell, other);
    view.read_with(cx, |t, _| {
        assert_eq!(t.terminals.len(), 3);
        assert_eq!(t.project_sessions(p).count(), 2);
        assert_eq!(t.project_sessions(other).count(), 1);
    });

    // Each session is its own process in the project's folder.
    let (a, b, c) = (
        core_of(&view, cx, 0),
        core_of(&view, cx, 1),
        core_of(&view, cx, 2),
    );
    assert_ne!(a.pid, b.pid);
    for (core, tag) in [(&a, "a"), (&b, "b"), (&c, "c")] {
        shell_ready(cx, core, tag);
    }
    a.write(b"echo only-in-$((1+1))-a; pwd\r");
    b.write(b"echo only-in-$((2+2))-b\r");
    c.write(b"pwd\r");
    wait_for(cx, "session output", |_| {
        a.text().contains("only-in-2-a")
            && b.text().contains("only-in-4-b")
            && c.text()
                .lines()
                .any(|l| l.trim() == dir.canonicalize().unwrap().display().to_string())
    });
    assert!(!a.text().contains("only-in-4-b") && !b.text().contains("only-in-2-a"));
    assert!(
        a.text().lines().any(|l| l.trim().ends_with("/proj")),
        "starts in the project folder:\n{}",
        a.text()
    );

    // Tabs: the newest session is active; cycling and closing stay inside the project.
    view.update(cx, |t, _| t.selected = Some(p));
    let ids: Vec<usize> = view.read_with(cx, |t, _| t.project_sessions(p).map(|s| s.id).collect());
    view.read_with(cx, |t, _| {
        assert_eq!(t.active_session(p).map(|s| s.id), Some(ids[1]))
    });
    view.update(cx, |t, cx| t.cycle_session(1, cx));
    view.read_with(cx, |t, _| {
        assert_eq!(t.active_session(p).map(|s| s.id), Some(ids[0]))
    });
    view.update(cx, |t, cx| t.cycle_session(-1, cx));
    view.read_with(cx, |t, _| {
        assert_eq!(t.active_session(p).map(|s| s.id), Some(ids[1]))
    });
    view.update_in(cx, |t, w, cx| t.close_session(ids[1], w, cx));
    view.read_with(cx, |t, _| {
        assert_eq!(t.project_sessions(p).count(), 1);
        assert_eq!(t.active_session(p).map(|s| s.id), Some(ids[0]));
        assert_eq!(t.project_sessions(other).count(), 1);
    });
    wait_for(cx, "closed process to exit", |_| b.exit().is_some());
    assert!(
        a.exit().is_none() && c.exit().is_none(),
        "other sessions keep running"
    );

    // Removing a project hangs up its sessions.
    view.update(cx, |t, cx| t.remove_project(p, cx));
    wait_for(cx, "removed project's process to exit", |_| {
        a.exit().is_some()
    });
    assert!(c.exit().is_none());
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn keyboard_reaches_the_focused_terminal_including_control_keys(cx: &mut TestAppContext) {
    let (view, cx) = open(
        cx,
        Config {
            projects: vec![("p".into(), None)],
            selected: Some(0),
            ..Config::default()
        },
        None,
    );
    with_shell(&view, cx);
    let p = view.read_with(cx, |t, _| t.projects[0].id);
    launch(&view, cx, AgentKind::Shell, p);
    let core = core_of(&view, cx, 0);
    let focused = view.read_with(cx, |t, cx| t.terminals[0].view.read(cx).focus_handle(cx));
    cx.update(|window, _| {
        assert!(
            focused.is_focused(window),
            "a new session takes the keyboard"
        )
    });

    cx.simulate_keystrokes("e c h o space f o y e r - k e y enter");
    wait_for(cx, "typed command", |_| {
        core.text().matches("foyer-key").count() >= 2
    });
    // Ctrl-C interrupts a running process instead of being swallowed by the app.
    cx.simulate_keystrokes("s l e e p space 30 enter");
    cx.simulate_keystrokes("ctrl-c");
    cx.simulate_keystrokes("e c h o space b a c k - 4 2 enter");
    wait_for(cx, "shell back after interrupt", |_| {
        core.text().matches("back-42").count() >= 2
    });
    // ⌘K clears the terminal while it has focus (it does not open the palette here), and it
    // never reaches the process as Ctrl-K.
    cx.simulate_keystrokes(concat!(m!(), "k"));
    assert!(!view.read_with(cx, |t, _| t.palette_handle.is_open()));
    assert!(!core.text().contains('\u{b}'));
    cx.simulate_keystrokes("escape");
    // ⌘W on a running session asks first; confirming ends the process.
    view.update_in(cx, |t, w, cx| t.close_active_session(w, cx));
    assert!(view.read_with(cx, |t, _| t.modal_handle.is_open()
        && matches!(t.modal, Modal::CloseSession(_))));
    view.update_in(cx, |t, w, cx| t.submit_modal(w, cx));
    wait_for(cx, "exit", |_| core.exit().is_some());
}

#[gpui_kit::test]
fn agents_run_unmodified_and_tracking_is_optional(cx: &mut TestAppContext) {
    let dir = tmp("agents");
    let project = dir.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let fake = script(
        &dir,
        "claude",
        "echo \"FAKE-CLAUDE [$@] launch=[$AETHER_FOYER_LAUNCH]\"; exec cat",
    );
    let config = Config {
        projects: vec![
            ("proj".into(), Some(project.clone())),
            ("bare".into(), None),
        ],
        selected: Some(0),
        track_claude: true,
        ..Config::default()
    };
    let (view, cx) = open(cx, config, Some(dir.join("config").join("config")));
    with_shell(&view, cx);
    view.update(cx, |t, _| {
        t.agents.claude = Some(fake.clone());
        t.agents.codex = None;
    });
    let (id, bare) = view.read_with(cx, |t, _| (t.projects[0].id, t.projects[1].id));

    // Availability: agents need a folder and an executable; a shell needs neither.
    view.read_with(cx, |t, _| {
        assert!(t.launch_ok(AgentKind::Shell, false) && t.launch_ok(AgentKind::Claude, true));
        assert!(!t.launch_ok(AgentKind::Codex, true) && !t.launch_ok(AgentKind::Claude, false));
    });
    launch(&view, cx, AgentKind::Claude, bare);
    view.read_with(cx, |t, _| {
        assert!(t.terminals.is_empty() && t.agent_notice.is_some())
    });

    // Tracked: the binary is exec'd as-is with only --settings and the launch env added.
    launch(&view, cx, AgentKind::Claude, id);
    let core = core_of(&view, cx, 0);
    wait_for(cx, "agent banner", |_| core.text().contains("FAKE-CLAUDE"));
    let text = core.text();
    assert!(
        text.contains(&format!(
            "--settings {}",
            dir.join("config").join("claude-hooks.json").display()
        )),
        "{text}"
    );
    let launch_id = view.read_with(cx, |t, _| {
        t.terminals[0].launch_id.clone().expect("tracked")
    });
    assert!(text.contains(&format!("launch=[{launch_id}]")), "{text}");
    assert!(
        !text.contains("dangerously") && !text.contains("bypass"),
        "no permission flags are added"
    );
    // Interactive: the agent owns the PTY and reads what is typed.
    core.write(b"hello-agent\r");
    wait_for(cx, "agent echo", |_| {
        core.text().matches("hello-agent").count() >= 2
    });

    // No hook data yet: nothing is claimed about the session.
    view.read_with(cx, |t, _| {
        let s = t.observed_for(&launch_id).expect("launch record");
        assert!(s.observed.last_ms.is_none() && s.observed.activity == agent::Activity::Unknown);
        assert!(!t.project_needs_input(id));
    });

    // A hook event appears through the poll, with no manual refresh.
    let log = dir
        .join("config")
        .join("sessions")
        .join(format!("{launch_id}.log"));
    let line = agent::event_line(
            r#"{"hook_event_name":"PermissionRequest","session_id":"abcdef123456","tool_name":"Bash","model":"claude-x"}"#,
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
    view.read_with(cx, |t, _| {
        let o = &t.observed_for(&launch_id).unwrap().observed;
        assert_eq!(
            (o.activity, o.model.as_deref()),
            (agent::Activity::NeedsInput, Some("claude-x"))
        );
        assert!(t.project_needs_input(id) && !t.project_needs_input(bare));
    });
    draw(cx);

    // Untracked: same terminal, no log, no status.
    view.update(cx, |t, _| t.track_claude = false);
    launch(&view, cx, AgentKind::Claude, id);
    let untracked = core_of(&view, cx, 1);
    wait_for(cx, "untracked banner", |_| {
        untracked.text().contains("launch=[]")
    });
    assert!(
        untracked.text().contains("FAKE-CLAUDE []"),
        "{}",
        untracked.text()
    );
    view.read_with(cx, |t, _| assert!(t.terminals[1].launch_id.is_none()));

    // Closing removes the hook log and hangs up the process.
    view.update_in(cx, |t, w, cx| t.close_session(t.terminals[0].id, w, cx));
    assert!(!log.exists());
    wait_for(cx, "agent to exit", |_| core.exit().is_some());
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn failures_are_visible_and_restart_runs_the_same_command(cx: &mut TestAppContext) {
    let dir = tmp("failures");
    let config = Config {
        projects: vec![("p".into(), Some(dir.clone()))],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    let p = view.read_with(cx, |t, _| t.projects[0].id);

    // A shell that cannot start is reported, not shown as a dead tab.
    view.update(cx, |t, _| t.shell = "/definitely/not/a/shell".into());
    launch(&view, cx, AgentKind::Shell, p);
    view.read_with(cx, |t, _| {
        assert!(t.terminals.is_empty());
        assert!(
            t.agent_notice
                .as_ref()
                .is_some_and(|n| n.contains("could not start")),
            "{:?}",
            t.agent_notice
        );
    });

    // A process that exits keeps its output and can be restarted.
    with_shell(&view, cx);
    let fail = script(&dir, "codex", "echo ran-and-failed; exit 9");
    view.update(cx, |t, _| t.agents.codex = Some(fail));
    launch(&view, cx, AgentKind::Codex, p);
    let first = core_of(&view, cx, 0);
    wait_for(cx, "exit", |_| first.exit().is_some());
    assert_eq!(first.exit().map(|e| e.code), Some(9));
    // Child exit and draining its final PTY bytes happen on independent threads.
    wait_for(cx, "first output", |_| {
        first.text().contains("ran-and-failed")
    });
    let id = view.read_with(cx, |t, _| t.terminals[0].id);
    view.update_in(cx, |t, w, cx| t.restart_session(id, w, cx));
    let second = core_of(&view, cx, 0);
    assert!(!std::sync::Arc::ptr_eq(&first, &second));
    wait_for(cx, "second run", |_| second.exit().is_some());
    wait_for(cx, "second output", |_| {
        second.text().contains("ran-and-failed")
    });
    view.read_with(cx, |t, _| {
        assert_eq!(t.terminals.len(), 1, "restart reuses the tab")
    });
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn live_sessions_need_confirmation_and_exited_ones_do_not(cx: &mut TestAppContext) {
    let dir = tmp("confirm");
    let config = Config {
        projects: vec![("p".into(), Some(dir.clone())), ("q".into(), None)],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    let (p, q) = view.read_with(cx, |t, _| (t.projects[0].id, t.projects[1].id));
    launch(&view, cx, AgentKind::Shell, p);
    let core = core_of(&view, cx, 0);
    let id = view.read_with(cx, |t, _| t.terminals[0].id);

    // A running session is not closed without asking; cancelling keeps it alive.
    view.update_in(cx, |t, w, cx| t.request_close_session(id, w, cx));
    view.read_with(cx, |t, _| {
        assert!(t.modal_handle.is_open() && matches!(t.modal, Modal::CloseSession(i) if i == id));
        assert_eq!(t.terminals.len(), 1);
    });
    cx.simulate_keystrokes("escape");
    assert!(core.exit().is_none() && view.read_with(cx, |t, _| t.terminals.len()) == 1);

    // Removing a project with a running process asks even when the setting is off.
    view.update(cx, |t, _| t.confirm_remove = false);
    view.update_in(cx, |t, w, cx| t.request_remove_project(p, w, cx));
    view.read_with(cx, |t, _| {
        assert!(matches!(t.modal, Modal::Remove(i) if i == p) && t.modal_handle.is_open());
        assert_eq!(t.projects.len(), 2);
    });
    cx.simulate_keystrokes("escape");
    // ...but an empty project goes straight away.
    view.update_in(cx, |t, w, cx| t.request_remove_project(q, w, cx));
    view.read_with(cx, |t, _| assert_eq!(t.projects.len(), 1));

    // Confirming terminates the process.
    view.update_in(cx, |t, w, cx| t.request_close_session(id, w, cx));
    view.update_in(cx, |t, w, cx| t.submit_modal(w, cx));
    view.read_with(cx, |t, _| assert!(t.terminals.is_empty()));
    wait_for(cx, "terminated process", |_| core.exit().is_some());

    // An exited session closes without a prompt.
    launch(&view, cx, AgentKind::Shell, p);
    let again = core_of(&view, cx, 0);
    again.write(b"exit 0\r");
    wait_for(cx, "exit", |cx| {
        view.read_with(cx, |t, cx| t.terminals[0].view.read(cx).exited().is_some())
    });
    let id = view.read_with(cx, |t, _| t.terminals[0].id);
    view.update_in(cx, |t, w, cx| t.request_close_session(id, w, cx));
    view.read_with(cx, |t, _| {
        assert!(t.terminals.is_empty() && !t.modal_handle.is_open())
    });
    std::fs::remove_dir_all(dir).ok();
}
