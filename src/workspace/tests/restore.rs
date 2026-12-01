use super::super::test_support::*;
use super::super::*;
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn workspace_restores_names_order_hidden_tabs_and_splits_only_when_requested(
    cx: &mut TestAppContext,
) {
    let (view, cx, project, dir) = split_setup(cx, "restore-workspace");
    view.update_in(cx, |t, window, cx| {
        let first = t.terminals[0].id;
        t.rename_session(first, "server", cx);
        t.split_launch(Axis::Row, AgentKind::Shell, window, cx);
        t.launch_agent(AgentKind::Shell, project, window, cx);
        let hidden = t.terminals[1].id;
        t.rename_session(hidden, "hidden", cx);
        t.layouts.get_mut(&project).unwrap().set_ratio(0, 0.35);
        let saved = Config::parse(&t.snapshot().serialize());
        let recipe = saved.workspaces[0].clone();
        assert_eq!(recipe["tabs"].as_array().unwrap().len(), 3);
        t.drop_sessions_of(None, cx);
        t.saved_workspaces.insert(project, recipe.clone());
        assert!(
            t.terminals.is_empty(),
            "loading a recipe starts no processes"
        );
        assert_eq!(
            t.snapshot().workspaces[0],
            recipe,
            "unrestored recipes survive saves"
        );
        t.restore_workspace(project, window, cx);
        assert_eq!(t.terminals.len(), 3);
        assert_eq!(t.terminals[0].name.as_deref(), Some("server"));
        assert_eq!(t.terminals[1].name.as_deref(), Some("hidden"));
        assert_eq!(t.workspace_snapshot(project), recipe);
        t.drop_sessions_of(None, cx);
    });
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn failed_save_stays_dirty_and_can_be_retried(cx: &mut TestAppContext) {
    let dir = tmp("save-retry");
    let blocker = dir.join("file");
    std::fs::write(&blocker, "not a directory").unwrap();
    let (view, cx) = open(cx, seeded(), Some(blocker.join("config")));
    view.update(cx, |t, _| {
        t.show_paths = false;
        let before = t.last_config.clone();
        assert!(!t.save_now());
        assert_eq!(t.last_config, before);
        assert!(t.agent_notice.is_some());
        t.config_path = Some(dir.join("config"));
        assert!(t.save_now());
        assert_eq!(Config::load(t.config_path.as_ref().unwrap()), t.snapshot());
    });
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn continuous_redraws_do_not_postpone_autosaving(cx: &mut TestAppContext) {
    let dir = tmp("save-redraw");
    let path = dir.join("config");
    let (view, cx) = open(cx, seeded(), Some(path.clone()));
    view.update(cx, |t, cx| {
        t.show_paths = false;
        cx.notify();
    });
    draw(cx);
    for _ in 0..5 {
        cx.executor().advance_clock(Duration::from_millis(100));
        draw(cx);
    }
    assert!(
        !Config::load(&path).show_paths,
        "rendering must not reset the pending save timer"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn unavailable_agents_leave_a_retryable_workspace(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, seeded(), None);
    view.update_in(cx, |t, window, cx| {
        let project = t.projects[0].id;
        let recipe = serde_json::json!({"tabs": [{"kind": "claude", "name": "review"}]});
        t.agents.claude = None;
        t.saved_workspaces.insert(project, recipe.clone());
        t.restore_workspace(project, window, cx);
        assert!(t.terminals.is_empty());
        assert_eq!(t.saved_workspaces.get(&project), Some(&recipe));
        assert!(t.agent_notice.is_some());
    });
}

#[gpui_kit::test]
fn saved_custom_commands_are_inert_until_explicit_restore(cx: &mut TestAppContext) {
    let dir = tmp("restore-custom");
    let marker = dir.join("ran");
    let command = format!(
        "printf restored > {}",
        agent::sh_quote(&marker.display().to_string())
    );
    let config = Config {
        projects: vec![("project".into(), Some(dir.clone()))],
        selected: Some(0),
        workspaces: vec![
            serde_json::json!({"tabs": [{"kind": "custom", "command": command, "name": "build"}], "active": 0}),
        ],
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    assert!(!marker.exists());
    view.update_in(cx, |t, window, cx| {
        assert!(t.terminals.is_empty());
        let project = t.projects[0].id;
        t.open_modal(Modal::RestoreWorkspace(project), window, cx);
        assert!(t.modal_texts(cx).1.contains("printf restored"));
        assert!(!marker.exists());
        t.submit_modal(window, cx);
        assert_eq!(t.terminals.len(), 1);
        assert_eq!(t.terminals[0].name.as_deref(), Some("build"));
    });
    wait_for(cx, "restored custom command", |_| marker.exists());
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "restored");
    view.update(cx, |t, cx| t.drop_sessions_of(None, cx));
    std::fs::remove_dir_all(dir).ok();
}
