//! Saved work history through the user's paths: commands typed in the composer, real clicks,
//! the palette and keys, then a restart (a new workspace over the same configuration folder,
//! after the same quit path the app takes). Commands are real `/bin/sh` processes.

use super::super::test_support::*;
use super::super::*;
use super::tests::{
    MODE_KEY, click, click_session_menu, state, submit, wait_state, with_session, work,
};
use crate::work::Interruption;
use crate::work::session::{SessionId, StepState};
use crate::work::{SessionStatus, WorkSession};
use gpui_kit::{TestAppContext, VisualTestContext};

struct Home {
    project: PathBuf,
    config: PathBuf,
}

fn home(name: &str) -> Home {
    let dir = tmp(name);
    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    Home {
        project,
        config: dir.join("settings").join("config"),
    }
}

fn first_config(home: &Home) -> Config {
    Config {
        projects: vec![("p".into(), Some(home.project.clone()))],
        selected: Some(0),
        ..Config::default()
    }
}

/// Opens Foyer on `home` and waits until saved history has been restored.
fn start<'a>(
    cx: &'a mut TestAppContext,
    home: &Home,
    config: Config,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (view, cx) = open(cx, config, Some(home.config.clone()));
    with_shell(&view, cx);
    draw(cx);
    wait_for(cx, "history restored", |cx| {
        work(&view, cx).read_with(cx, |w, _| w.history_loaded())
    });
    draw(cx);
    draw(cx);
    (view, cx)
}

/// The app's quit path: the work surface records and flushes, then the configuration is saved.
fn quit(view: &Entity<Workspace>, cx: &mut VisualTestContext, home: &Home) -> Config {
    view.update(cx, |t, cx| {
        t.work.update(cx, |w, _| w.shutdown());
        assert!(t.save_now());
    });
    Config::load(&home.config)
}

fn session_files(home: &Home) -> usize {
    let dir = home.config.parent().unwrap().join("work").join("sessions");
    std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
}

fn listed(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<(SessionId, String, SessionStatus)> {
    let project = view.read_with(cx, |t, _| t.projects[0].id);
    work(view, cx).read_with(cx, |w, _| w.listed(project))
}

#[gpui_kit::test]
fn sessions_results_instructions_and_selection_survive_a_restart(cx: &mut TestAppContext) {
    let home = home("persist-restart");
    let (view, cx) = start(cx, &home, first_config(&home));
    submit(cx, "echo saved");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    submit(cx, "echo bad >&2; exit 4");
    wait_state(&view, cx, 2, |s| *s == StepState::Failed { code: 4 });
    cx.simulate_keystrokes(MODE_KEY);
    submit(cx, "explain the failure");
    let first = with_session(&view, cx, |s| s.id);
    let started = with_session(&view, cx, |s| s.step(1).unwrap().started_ms);
    cx.simulate_keystrokes(MODE_KEY);
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-shift-n"
    } else {
        "ctrl-shift-n"
    });
    draw(cx);
    submit(cx, "echo second");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    let second = with_session(&view, cx, |s| s.id);
    click(cx, &format!("work-session-row-{}", first.0));
    assert_eq!(with_session(&view, cx, |s| s.id), first);
    let config = quit(&view, cx, &home);
    assert_eq!(session_files(&home), 2);

    let (view, cx) = start(cx, &home, config);
    assert_eq!(
        with_session(&view, cx, |s| s.id),
        first,
        "the last selected session is shown"
    );
    assert_eq!(state(&view, cx, 1), Some(StepState::Succeeded));
    assert_eq!(state(&view, cx, 2), Some(StepState::Failed { code: 4 }));
    assert_eq!(state(&view, cx, 3), Some(StepState::NotSent));
    assert_eq!(
        with_session(&view, cx, |s| s.step(2).unwrap().output.text()),
        "bad"
    );
    assert_eq!(
        with_session(&view, cx, |s| s.step(1).unwrap().started_ms),
        started
    );
    let ids: Vec<SessionId> = listed(&view, cx).into_iter().map(|(id, ..)| id).collect();
    assert!(ids.contains(&first) && ids.contains(&second));
    assert!(
        cx.debug_bounds(Box::leak(
            format!("work-session-row-{}", second.0).into_boxed_str()
        ))
        .is_some()
    );
    // New ids after a restart never reuse restored ones.
    submit(cx, "echo after restart");
    wait_state(&view, cx, 4, |s| *s == StepState::Succeeded);
}

#[gpui_kit::test]
fn a_command_running_at_quit_is_restored_as_interrupted_and_not_rerun(cx: &mut TestAppContext) {
    let home = home("persist-interrupted");
    let counter = home.project.join("runs");
    let (view, cx) = start(cx, &home, first_config(&home));
    submit(
        cx,
        &format!("echo run >> {}; echo up; sleep 30", counter.display()),
    );
    wait_for(cx, "running", |cx| {
        with_session(&view, cx, |s| s.step(1).unwrap().output.text() == "up")
    });
    let config = quit(&view, cx, &home);
    let (view, cx) = start(cx, &home, config);
    assert_eq!(
        state(&view, cx, 1),
        Some(StepState::Interrupted {
            reason: Interruption::Quit
        })
    );
    assert_eq!(
        with_session(&view, cx, WorkSession::status),
        SessionStatus::Interrupted
    );
    assert_eq!(
        with_session(&view, cx, |s| s.step(1).unwrap().exit),
        None,
        "no invented exit"
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(
        std::fs::read_to_string(&counter).unwrap(),
        "run\n",
        "never run again"
    );
    assert!(
        cx.debug_bounds("work-cancel-1").is_none(),
        "nothing to cancel"
    );
}

#[gpui_kit::test]
fn history_follows_a_project_through_reorder_rename_and_lost_ids(cx: &mut TestAppContext) {
    let home = home("persist-identity");
    let other = home.project.with_file_name("other");
    std::fs::create_dir_all(&other).unwrap();
    let mut config = first_config(&home);
    config.projects.push(("q".into(), Some(other.clone())));
    let (view, cx) = start(cx, &home, config);
    submit(cx, "echo mine");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    let session = with_session(&view, cx, |s| s.id);
    let mut config = quit(&view, cx, &home);
    assert!(
        config.project_uids.iter().all(Option::is_some),
        "uids are saved"
    );

    // Reordered and renamed: the uid still binds the history to "p".
    config.projects.swap(0, 1);
    config.project_uids.swap(0, 1);
    config.projects[1].0 = "p renamed".into();
    config.selected = Some(1);
    let (view, cx) = start(cx, &home, config.clone());
    let p = view.read_with(cx, |t, _| t.projects[1].id);
    let q = view.read_with(cx, |t, _| t.projects[0].id);
    let w = work(&view, cx);
    assert_eq!(w.read_with(cx, |w, _| w.listed(p).len()), 1);
    assert!(
        w.read_with(cx, |w, _| w.listed(q).is_empty()),
        "never shown under another project"
    );

    // An older build rewrote the file without uids: the folder still finds the history.
    config.project_uids = vec![None, None];
    let (view, cx) = start(cx, &home, config);
    let p = view.read_with(cx, |t, _| t.projects[1].id);
    let w = work(&view, cx);
    assert_eq!(
        w.read_with(cx, |w, _| w.listed(p).first().map(|l| l.0)),
        Some(session)
    );
}

#[gpui_kit::test]
fn removed_projects_keep_their_history_until_the_folder_returns(cx: &mut TestAppContext) {
    let home = home("persist-removed");
    let (view, cx) = start(cx, &home, first_config(&home));
    submit(cx, "echo kept");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    let p = view.read_with(cx, |t, _| t.projects[0].id);
    view.update(cx, |t, cx| t.remove_project(p, cx));
    draw(cx);
    let config = quit(&view, cx, &home);
    assert!(config.projects.is_empty());
    assert_eq!(
        session_files(&home),
        1,
        "removing a project deletes no history"
    );
    let (view, cx) = start(cx, &home, config);
    view.update(cx, |t, cx| {
        t.add_project("again".into(), Some(home.project.clone()), cx)
    });
    draw(cx);
    draw(cx);
    assert_eq!(listed(&view, cx).len(), 1, "the same folder brings it back");
}

#[gpui_kit::test]
fn temporary_sessions_are_never_written(cx: &mut TestAppContext) {
    let home = home("persist-temporary");
    let (view, cx) = start(cx, &home, first_config(&home));
    cx.simulate_keystrokes(concat!(m!(), "k"));
    draw(cx);
    cx.simulate_input("New temporary work session");
    cx.simulate_keystrokes("enter");
    draw(cx);
    submit(cx, "echo private");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    assert!(!with_session(&view, cx, |s| s.persistent));
    assert!(
        cx.debug_bounds("work-history-note").is_some(),
        "says it is not saved"
    );
    let config = quit(&view, cx, &home);
    assert_eq!(session_files(&home), 0);
    let (view, cx) = start(cx, &home, config);
    assert!(listed(&view, cx).is_empty());
}

#[gpui_kit::test]
fn turning_history_off_makes_new_sessions_temporary(cx: &mut TestAppContext) {
    let home = home("persist-off");
    let (view, cx) = start(cx, &home, first_config(&home));
    view.update(cx, |t, cx| t.set_save_work_history(false, cx));
    submit(cx, "echo unsaved");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    let config = quit(&view, cx, &home);
    assert!(!config.save_work_history);
    assert_eq!(session_files(&home), 0);
}

#[gpui_kit::test]
fn deleting_a_session_asks_once_and_removes_it_from_disk(cx: &mut TestAppContext) {
    let home = home("persist-delete");
    let (view, cx) = start(cx, &home, first_config(&home));
    submit(cx, "echo doomed");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    work(&view, cx).read_with(cx, |w, _| w.flush_history());
    assert_eq!(session_files(&home), 1);
    click_session_menu(&view, cx, 2);
    assert_eq!(listed(&view, cx).len(), 1, "the first click only asks");
    click(cx, "work-delete-confirm");
    assert!(listed(&view, cx).is_empty());
    let config = quit(&view, cx, &home);
    assert_eq!(session_files(&home), 0);
    let (view, cx) = start(cx, &home, config);
    assert!(listed(&view, cx).is_empty());
}

#[gpui_kit::test]
fn up_and_down_recall_restored_commands_without_running_them(cx: &mut TestAppContext) {
    let home = home("persist-recall");
    let (view, cx) = start(cx, &home, first_config(&home));
    submit(cx, "echo one");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    submit(cx, "echo two");
    wait_state(&view, cx, 2, |s| *s == StepState::Succeeded);
    let config = quit(&view, cx, &home);
    let (view, cx) = start(cx, &home, config);
    let composer = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
        work(view, cx).read_with(cx, |w, cx| w.composer.read(cx).value().to_string())
    };
    cx.simulate_keystrokes("up");
    assert_eq!(composer(&view, cx), "echo two");
    cx.simulate_keystrokes("up");
    assert_eq!(composer(&view, cx), "echo one");
    cx.simulate_keystrokes("up");
    assert_eq!(composer(&view, cx), "echo one", "stays at the oldest");
    cx.simulate_keystrokes("down");
    assert_eq!(composer(&view, cx), "echo two");
    cx.simulate_keystrokes("down");
    assert_eq!(composer(&view, cx), "", "back to the empty draft");
    assert_eq!(
        with_session(&view, cx, |s| s.steps().len()),
        2,
        "recall runs nothing"
    );
    // Typed text is never replaced by Up.
    cx.simulate_input("ls");
    cx.simulate_keystrokes("up");
    assert_eq!(composer(&view, cx), "ls");
}

#[gpui_kit::test]
fn a_storage_failure_is_stated_and_work_continues(cx: &mut TestAppContext) {
    let home = home("persist-failure");
    let work_dir = home.config.parent().unwrap().join("work");
    std::fs::create_dir_all(&work_dir).unwrap();
    // A file where the sessions folder belongs: writes fail even with root privileges.
    std::fs::write(work_dir.join("sessions"), "in the way").unwrap();
    let (view, cx) = start(cx, &home, first_config(&home));
    submit(cx, "echo still works");
    wait_state(&view, cx, 1, |s| *s == StepState::Succeeded);
    let id = with_session(&view, cx, |s| s.id);
    wait_for(cx, "failure reported", |cx| {
        work(&view, cx).read_with(cx, |w, _| w.storage.failed.contains_key(&id))
    });
    draw(cx);
    assert!(
        cx.debug_bounds("work-history-note").is_some(),
        "the header says it is not saved"
    );
    submit(cx, "echo again");
    wait_state(&view, cx, 2, |s| *s == StepState::Succeeded);
}

#[gpui_kit::test]
fn sidebar_collapses_archives_restores_and_deletes_history(cx: &mut TestAppContext) {
    let home = home("persist-archive");
    let (view, visual) = start(cx, &home, first_config(&home));
    submit(visual, "echo archived");
    wait_state(&view, visual, 1, |s| *s == StepState::Succeeded);
    let session = with_session(&view, visual, |s| s.id);
    let project = view.read_with(visual, |t, _| t.projects[0].id);
    let row = Box::leak(format!("work-session-row-{}", session.0).into_boxed_str());
    let project_row = format!("project-row-{project}");

    click(visual, &project_row);
    assert!(visual.debug_bounds(row).is_none());
    assert_eq!(with_session(&view, visual, |s| s.id), session);
    click(visual, &project_row);

    let open_context_menu = |visual: &mut VisualTestContext| {
        let position = visual.debug_bounds(row).unwrap().center();
        visual.simulate_mouse_down(position, gpui_kit::MouseButton::Right, Default::default());
        visual.simulate_mouse_up(position, gpui_kit::MouseButton::Right, Default::default());
        draw(visual);
        assert!(visual.debug_bounds("menu-popup-0").is_some());
    };
    open_context_menu(visual);
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert!(listed(&view, visual).is_empty());
    assert!(visual.debug_bounds(row).is_none());

    let config = quit(&view, visual, &home);
    assert_eq!(session_files(&home), 1);
    let (view, visual) = start(cx, &home, config);
    assert!(listed(&view, visual).is_empty());
    let project = view.read_with(visual, |t, _| t.projects[0].id);
    let archived = work(&view, visual).read_with(visual, |w, _| w.listed_archived(project));
    assert_eq!(archived[0].0, session);

    click(visual, "work-session-more");
    visual.simulate_input("Archived sessions");
    draw(visual);
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert_eq!(with_session(&view, visual, |s| s.id), session);
    click_session_menu(&view, visual, 3);
    assert_eq!(listed(&view, visual)[0].0, session);

    open_context_menu(visual);
    visual.simulate_keystrokes("down enter");
    draw(visual);
    assert_eq!(listed(&view, visual).len(), 1);
    click(visual, "work-delete-confirm");
    work(&view, visual).read_with(visual, |w, _| w.flush_history());
    assert!(listed(&view, visual).is_empty());
    assert_eq!(session_files(&home), 0);
}
