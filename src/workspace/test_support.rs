use super::*;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use std::path::PathBuf;

pub(super) fn open(
    cx: &mut TestAppContext,
    config: Config,
    path: Option<PathBuf>,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(crate::ui::theme::init);
    // PTY threads wake the executor from outside it.
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(move |window, cx| Workspace::new(config, path, window, cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    (view, cx)
}

pub(super) fn seeded() -> Config {
    Config {
        projects: vec![
            ("alpha".into(), None),
            ("beta".into(), None),
            ("gamma".into(), None),
        ],
        selected: Some(0),
        ..Config::default()
    }
}

/// Polls `f` while letting the executor run; PTY output arrives from real threads.
pub(super) fn wait_for(
    cx: &mut VisualTestContext,
    what: &str,
    mut f: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let start = std::time::Instant::now();
    while !f(cx) {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "timed out waiting for {what}"
        );
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Waits until the shell in `core` runs commands. Input sent while a shell is still starting
/// can be dropped (some shells flush pending input when they set up the terminal), so the
/// probe is repeated until its output shows up.
pub(super) fn shell_ready(cx: &mut VisualTestContext, core: &crate::terminal::Core, tag: &str) {
    let probe = format!("echo ready-{tag}-$((3+4))\r");
    let seen = format!("ready-{tag}-7");
    let mut last: Option<std::time::Instant> = None;
    wait_for(cx, "the shell to run commands", |_| {
        if core.text().contains(&seen) {
            return true;
        }
        if last.is_none_or(|t| t.elapsed() > Duration::from_millis(400)) {
            core.write(probe.as_bytes());
            last = Some(std::time::Instant::now());
        }
        false
    });
}

pub(super) fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

pub(super) fn core_of(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    session: usize,
) -> std::sync::Arc<crate::terminal::Core> {
    view.read_with(cx, |t, cx| {
        t.terminals[session].view.read(cx).core().clone()
    })
}

pub(super) fn launch(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    kind: AgentKind,
    project: usize,
) {
    view.update_in(cx, |t, window, cx| {
        t.launch_agent(kind, project, window, cx)
    });
    draw(cx);
    draw(cx);
}

pub(super) fn script(dir: &std::path::Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    crate::test_script::write(&path, body);
    path
}

pub(super) fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("foyer-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn with_shell(view: &Entity<Workspace>, cx: &mut VisualTestContext) {
    view.update(cx, |t, _| t.shell = crate::terminal::posix_sh().into());
}

/// Two projects' worth of setup for split tests: one project with one running shell.
pub(super) fn split_setup<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext, usize, PathBuf) {
    let dir = tmp(name);
    let config = Config {
        projects: vec![("p".into(), Some(dir.clone()))],
        selected: Some(0),
        ..Config::default()
    };
    let (view, cx) = open(cx, config, None);
    with_shell(&view, cx);
    let p = view.read_with(cx, |t, _| t.projects[0].id);
    launch(&view, cx, AgentKind::Shell, p);
    (view, cx, p, dir)
}

pub(super) fn focused_session(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |t, _| {
        t.layouts
            .values()
            .next()
            .map(|l| l.focused_session())
            .or(t.active.values().next().copied())
            .unwrap()
    })
}
