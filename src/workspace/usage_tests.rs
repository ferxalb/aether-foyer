//! Usage Observatory through the real paths: mouse clicks on the actual buttons, the palette,
//! mock Codex and Claude Code stand-ins (never the real agents), and files on disk.

use super::test_support::*;
use super::*;
use gpui_kit::{TestAppContext, VisualTestContext};

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Default::default());
    draw(cx);
}

fn usage_open(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |t, _| t.usage.open)
}

#[gpui_kit::test]
fn usage_opens_from_the_sidebar_and_palette_and_closes_with_escape_or_button(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, seeded(), None);
    view.update(cx, |t, _| t.usage.codex = false);
    click(cx, "open-usage");
    assert!(usage_open(&view, cx), "the footer entry opens Usage");
    assert!(cx.debug_bounds("usage-refresh").is_some() && cx.debug_bounds("usage-close").is_some());
    cx.simulate_keystrokes("escape");
    assert!(!usage_open(&view, cx), "escape leaves Usage");
    cx.simulate_keystrokes(concat!(m!(), "shift-u"));
    assert!(usage_open(&view, cx), "the shortcut opens Usage");
    click(cx, "usage-close");
    assert!(!usage_open(&view, cx), "the close button leaves Usage");
    view.update_in(cx, |t, window, cx| {
        t.run_command("usage", window, cx);
        assert!(t.usage.open, "the palette opens Usage");
        t.run_command("project:1", window, cx);
        assert!(!t.usage.open, "choosing a project leaves Usage");
    });
}

fn fake_codex(dir: &std::path::Path, body: &str) -> PathBuf {
    script(dir, "codex", body)
}

const OK_SERVER: &str = r#"
[ "$1" = "--version" ] && { echo "codex-cli 1.2.3"; exit 0; }
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{}}";;
    *'"account/read"'*) echo "{\"id\":$id,\"result\":{\"account\":{\"type\":\"chatgpt\",\"email\":null,\"planType\":\"pro\"},\"requiresOpenaiAuth\":true}}";;
    *'"account/rateLimits/read"'*) echo "{\"id\":$id,\"result\":{\"rateLimits\":{\"limitId\":\"codex\",\"primary\":{\"usedPercent\":60,\"windowDurationMins\":300,\"resetsAt\":4102444800}}}}";;
  esac
done"#;

#[gpui_kit::test]
fn codex_refresh_reads_in_the_background_and_failures_keep_the_last_values(
    cx: &mut TestAppContext,
) {
    let dir = tmp("usage-codex");
    let (view, cx) = open(cx, seeded(), None);
    with_shell(&view, cx);
    let p = view.read_with(cx, |t, _| t.projects[0].id);
    launch(&view, cx, AgentKind::Shell, p);
    view.update(cx, |t, _| {
        t.agents.codex = Some(fake_codex(&dir, OK_SERVER))
    });
    click(cx, "open-usage");
    wait_for(cx, "the codex snapshot", |cx| {
        draw(cx);
        view.read_with(cx, |t, _| t.usage.store.codex.is_some())
    });
    view.read_with(cx, |t, _| {
        let c = t.usage.store.codex.as_ref().unwrap();
        assert_eq!(
            (c.plan.as_deref(), c.version.as_deref()),
            (Some("Pro"), Some("codex-cli 1.2.3"))
        );
        assert_eq!(c.buckets[0].quotas[0].used_percent, 60.0);
        assert!(!t.usage.store.codex_busy && t.usage.store.codex_error.is_none());
    });
    // A broken Codex: the error is recorded, the old snapshot stays, the shell keeps running.
    view.update(cx, |t, _| t.agents.codex = Some(fake_codex(&dir, "exit 1")));
    click(cx, "usage-refresh");
    wait_for(cx, "the failure", |cx| {
        draw(cx);
        view.read_with(cx, |t, _| t.usage.store.codex_error.is_some())
    });
    view.read_with(cx, |t, cx| {
        assert!(
            t.usage.store.codex.is_some(),
            "last known snapshot is preserved"
        );
        assert!(
            t.terminals[0].view.read(cx).exited().is_none(),
            "PTY sessions are untouched"
        );
    });
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn disabled_codex_is_never_started(cx: &mut TestAppContext) {
    let dir = tmp("usage-codex-off");
    let marker = dir.join("ran");
    let spy = fake_codex(&dir, &format!("touch '{}'", marker.display()));
    let (view, cx) = open(cx, seeded(), None);
    view.update(cx, |t, _| {
        t.agents.codex = Some(spy);
        t.usage.codex = false;
    });
    click(cx, "open-usage");
    view.update(cx, |t, cx| t.refresh_codex(cx));
    draw(cx);
    assert!(!marker.exists(), "no helper without opt-in");
    assert!(!view.read_with(cx, |t, _| t.usage.store.codex_busy));
    std::fs::remove_dir_all(dir).ok();
}

/// Stand-in for Claude Code: records its arguments and writes the status line report the real
/// `--statusline` command would, then stays alive like a session.
fn fake_claude(dir: &std::path::Path) -> PathBuf {
    script(
        dir,
        "claude",
        r#"echo "$@" > "$0.args"
if [ -n "$AETHER_FOYER_LAUNCH" ]; then
cat > "$AETHER_FOYER_DIR/sessions/$AETHER_FOYER_LAUNCH.status.json" <<'JSON'
{"model":{"display_name":"Opus"},"effort":{"level":"high"},
 "context_window":{"total_input_tokens":36400,"context_window_size":200000,"used_percentage":18},
 "cost":{"total_cost_usd":0.42},
 "rate_limits":{"five_hour":{"used_percentage":42,"resets_at":4102444800}}}
JSON
fi
exec cat"#,
    )
}

fn claude_setup<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    config: impl FnOnce(&mut Config),
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    usize,
    PathBuf,
    PathBuf,
) {
    let dir = tmp(name);
    let project = dir.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let mut cfg = Config {
        projects: vec![("p".into(), Some(project))],
        selected: Some(0),
        ..Config::default()
    };
    config(&mut cfg);
    let (view, cx) = open(cx, cfg, Some(dir.join("data").join("config")));
    with_shell(&view, cx);
    let claude = fake_claude(&dir);
    view.update(cx, |t, _| {
        t.agents.claude = Some(claude.clone());
        t.usage.user_dir = Some(dir.join("no-user-settings"));
        t.usage.managed_dir = dir.join("no-managed");
    });
    let p = view.read_with(cx, |t, _| t.projects[0].id);
    (view, cx, p, dir, claude)
}

#[gpui_kit::test]
fn status_line_reports_flow_to_the_store_and_outlive_the_session(cx: &mut TestAppContext) {
    let (view, cx, p, dir, claude) = claude_setup(cx, "usage-claude", |c| c.usage_claude = true);
    launch(&view, cx, AgentKind::Claude, p);
    let args = std::fs::read_to_string(format!("{}.args", claude.display())).unwrap_or_default();
    wait_for(cx, "the status report", |cx| {
        view.update(cx, |t, cx| t.refresh_sessions(cx));
        view.read_with(cx, |t, _| t.usage.store.claude_account.is_some())
    });
    let args = if args.is_empty() {
        std::fs::read_to_string(format!("{}.args", claude.display())).unwrap()
    } else {
        args
    };
    let settings = args
        .trim()
        .strip_prefix("--settings ")
        .expect("passed via --settings")
        .to_string();
    let json = std::fs::read_to_string(&settings).unwrap();
    assert!(
        json.contains("\"statusLine\"") && json.contains("--statusline"),
        "{json}"
    );
    assert!(
        !json.contains("refreshInterval") && !json.contains("\"hooks\""),
        "usage only: {json}"
    );
    let launch_id = view.read_with(cx, |t, _| t.terminals[0].launch_id.clone().unwrap());
    view.read_with(cx, |t, _| {
        let s = t.usage.store.session(&launch_id).unwrap();
        assert_eq!(
            (s.model.as_deref(), s.effort.as_deref()),
            (Some("Opus"), Some("high"))
        );
        assert_eq!(s.context.as_ref().unwrap().snapshot_tokens, Some(36_400));
        assert_eq!(
            t.usage.store.claude_account.as_ref().unwrap().quotas[0].used_percent,
            42.0
        );
        assert_eq!(
            t.usage.store.mode(&launch_id).unwrap().status,
            crate::usage::StatusMode::Active
        );
    });
    view.update(cx, |t, _| t.inspector_open = true);
    draw(cx);
    // Closing the terminal removes its files but not what it reported.
    view.update_in(cx, |t, window, cx| t.close_session(1, window, cx));
    view.read_with(cx, |t, _| {
        assert!(
            t.usage.store.claude_account.is_some() && t.usage.store.session(&launch_id).is_some()
        );
    });
    let status = crate::usage::claude::status_path(&dir.join("data"), &launch_id).unwrap();
    assert!(!status.exists(), "status file is cleaned up");
    assert!(dir.join("data").exists());
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn an_existing_status_line_is_never_overridden(cx: &mut TestAppContext) {
    let (view, cx, p, dir, claude) = claude_setup(cx, "usage-kept", |c| c.usage_claude = true);
    let project_dir = view.read_with(cx, |t, _| t.projects[0].path.clone().unwrap());
    std::fs::create_dir_all(project_dir.join(".claude")).unwrap();
    std::fs::write(
        project_dir.join(".claude/settings.json"),
        r#"{"statusLine":{"type":"command","command":"mine"}}"#,
    )
    .unwrap();
    launch(&view, cx, AgentKind::Claude, p);
    wait_for(cx, "the stand-in to start", |_| {
        std::path::Path::new(&format!("{}.args", claude.display())).exists()
    });
    let args = std::fs::read_to_string(format!("{}.args", claude.display())).unwrap();
    assert!(
        args.trim().is_empty(),
        "no --settings injected over a custom status line: {args:?}"
    );
    view.read_with(cx, |t, _| {
        assert!(t.terminals[0].launch_id.is_none());
        assert!(
            t.agent_notice
                .as_ref()
                .is_some_and(|n| n.contains("project settings")),
            "{:?}",
            t.agent_notice
        );
        assert!(t.usage.store.claude_account.is_none());
    });
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn usage_collection_is_opt_in_and_independent_of_hook_tracking(cx: &mut TestAppContext) {
    // Neither switch: nothing is injected and no launch record exists.
    let (view, cx, p, dir, claude) = claude_setup(cx, "usage-off", |_| {});
    launch(&view, cx, AgentKind::Claude, p);
    wait_for(cx, "the stand-in to start", |_| {
        std::path::Path::new(&format!("{}.args", claude.display())).exists()
    });
    assert!(
        std::fs::read_to_string(format!("{}.args", claude.display()))
            .unwrap()
            .trim()
            .is_empty()
    );
    assert!(view.read_with(cx, |t, _| t.terminals[0].launch_id.is_none()));
    // Hooks alone keep the hooks-only file (no status line); both together carry both.
    view.update(cx, |t, _| t.track_claude = true);
    launch(&view, cx, AgentKind::Claude, p);
    wait_for(cx, "hooks-only launch", |cx| {
        view.read_with(cx, |t, _| t.terminals.len() == 2)
    });
    view.update(cx, |t, _| t.usage.claude = true);
    launch(&view, cx, AgentKind::Claude, p);
    let files = |name: &str| std::fs::read_to_string(dir.join("data").join(name)).unwrap();
    assert!(!files("claude-hooks.json").contains("statusLine"));
    assert!(
        files("claude-hooks-statusline.json").contains("statusLine")
            && files("claude-hooks-statusline.json").contains("hooks")
    );
    let saved = view.read_with(cx, |t, _| t.snapshot());
    assert!(saved.usage_claude && saved.track_claude && saved.usage_codex);
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn a_consented_bridge_forwards_to_the_existing_status_line_without_touching_settings(
    cx: &mut TestAppContext,
) {
    let (view, cx, p, dir, claude) = claude_setup(cx, "usage-bridge", |c| {
        c.usage_claude = true;
        c.usage_bridge = true;
    });
    let project_dir = view.read_with(cx, |t, _| t.projects[0].path.clone().unwrap());
    std::fs::create_dir_all(project_dir.join(".claude")).unwrap();
    let theirs = project_dir.join(".claude/settings.json");
    let original = r#"{"statusLine":{"type":"command","command":"my-line.sh","padding":1}}"#;
    std::fs::write(&theirs, original).unwrap();
    launch(&view, cx, AgentKind::Claude, p);
    wait_for(cx, "the stand-in to start", |_| {
        std::path::Path::new(&format!("{}.args", claude.display())).exists()
    });
    let args = std::fs::read_to_string(format!("{}.args", claude.display())).unwrap();
    let file = args
        .trim()
        .strip_prefix("--settings ")
        .expect("settings passed");
    let json = std::fs::read_to_string(file).unwrap();
    assert!(
        json.contains("--statusline --forward 'my-line.sh'") && json.contains("\"padding\":1"),
        "{json}"
    );
    assert_eq!(
        std::fs::read_to_string(&theirs).unwrap(),
        original,
        "user settings untouched"
    );
    let launch_id = view.read_with(cx, |t, _| t.terminals[0].launch_id.clone().unwrap());
    view.read_with(cx, |t, _| {
        assert!(matches!(
            t.usage.store.mode(&launch_id).unwrap().status,
            crate::usage::StatusMode::Bridged(_)
        ));
    });
    // Managed policy wins over consent: nothing is bridged.
    let managed = dir.join("managed");
    std::fs::create_dir_all(&managed).unwrap();
    std::fs::write(managed.join("managed-settings.json"), original).unwrap();
    view.update(cx, |t, _| t.usage.managed_dir = managed);
    let before = view.read_with(cx, |t, _| t.terminals.len());
    launch(&view, cx, AgentKind::Claude, p);
    view.read_with(cx, |t, _| {
        assert_eq!(t.terminals.len(), before + 1);
        assert!(
            t.terminals[before].launch_id.is_none(),
            "managed status line is never bridged"
        );
    });
    std::fs::remove_dir_all(dir).ok();
}
