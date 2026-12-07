use super::*;
use std::path::Path;
use std::time::{Duration, Instant};

fn spec(program: &str, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        cwd: std::env::temp_dir(),
        env: Vec::new(),
        cols: 80,
        rows: 24,
    }
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn output_reaches_the_grid_and_exit_status_is_reported() {
    let (core, rx) = Core::spawn(&spec(
        crate::terminal::posix_sh(),
        &["-c", "printf 'foyer-%s\\r\\n' ok; exit 7"],
    ))
    .unwrap();
    wait_until("exit", || core.exit().is_some());
    assert_eq!(core.exit(), Some(Exit { code: 7 }));
    wait_until("output", || core.text().contains("foyer-ok"));
    let mut saw_exit = false;
    while let Ok(m) = rx.try_recv() {
        saw_exit |= matches!(m, Msg::Exited(Exit { code: 7 }));
    }
    assert!(saw_exit);
}

#[test]
fn input_round_trips_through_a_real_pty_and_resize_reaches_the_child() {
    let (core, _rx) = Core::spawn(&spec(crate::terminal::posix_sh(), &[])).unwrap();
    core.write(b"echo typed-$((6*7))\r");
    wait_until("echo", || core.text().contains("typed-42"));
    core.resize(100, 30, 8, 16);
    core.write(b"stty size\r");
    wait_until("stty", || core.text().contains("30 100"));
    core.write(b"exit 3\r");
    wait_until("exit", || core.exit().is_some());
    assert_eq!(core.exit(), Some(Exit { code: 3 }));
}

#[test]
fn terminal_queries_are_answered_and_titles_are_reported() {
    // Device status report: the engine must answer on the PTY; `od` shows the bytes it received.
    let (core, rx) = Core::spawn(&spec(
        crate::terminal::posix_sh(),
        &[
            "-c",
            "stty -icanon -echo; printf '\\033]2;my-title\\007\\033[6n'; head -c 6 | od -c",
        ],
    ))
    .unwrap();
    wait_until("title", || {
        let mut found = false;
        while let Ok(m) = rx.try_recv() {
            found |= matches!(m, Msg::Title(Some(t)) if t == "my-title");
        }
        found
    });
    wait_until("cursor position report", || core.text().contains("033"));
    wait_until("exit", || core.exit().is_some());
}

#[test]
fn wakeups_are_coalesced_until_the_view_paints() {
    let (core, rx) = Core::spawn(&spec(
        crate::terminal::posix_sh(),
        &["-c", "for i in 1 2 3 4 5; do echo line$i; sleep 0.05; done"],
    ))
    .unwrap();
    wait_until("exit", || core.exit().is_some());
    wait_until("output", || core.text().contains("line5"));
    let wakeups = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|m| matches!(m, Msg::Wakeup))
        .count();
    assert_eq!(
        wakeups, 1,
        "no repaint happened, so only the first wakeup is sent"
    );
    core.take_dirty();
}

#[test]
fn search_covers_scrollback_with_smart_case_and_reveals_old_lines() {
    let script = "for i in $(seq 1 80); do echo \"row $i Needle\"; done; echo done-marker";
    let (core, _rx) = Core::spawn(&SpawnSpec {
        rows: 10,
        cols: 40,
        ..spec(crate::terminal::posix_sh(), &["-c", script])
    })
    .unwrap();
    wait_until("output", || core.text().contains("done-marker"));
    assert_eq!(core.search("needle").len(), 80, "lower case ignores case");
    assert_eq!(core.search("Needle").len(), 80);
    assert!(core.search("NEEDLE").is_empty(), "a capital makes it exact");
    assert!(core.search("").is_empty());
    let all = core.search("row 1 ");
    assert_eq!(all.len(), 1);
    assert!(all[0].line < 0, "row 1 is in the scrollback");
    assert_eq!(all[0].cells, 6);
    core.reveal(all[0].line);
    let shown = core.with_term(|t| all[0].line + t.grid().display_offset() as i32);
    assert!((0..10).contains(&shown));
}

#[test]
fn dropping_a_session_hangs_up_its_process() {
    let (core, rx) = Core::spawn(&spec(crate::terminal::posix_sh(), &["-c", "sleep 60"])).unwrap();
    let pid = core.pid.expect("pid");
    drop(core);
    wait_until("process to exit", || {
        // `kill -0` fails once the process is gone and reaped.
        !std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .unwrap()
            .success()
    });
    while rx.try_recv().is_ok() {}
}

#[test]
fn failing_to_start_is_an_error_not_a_dead_tab() {
    assert!(Core::spawn(&spec("/definitely/not/here", &[])).is_err());
}

#[test]
fn agents_exec_through_a_login_shell_but_stay_unmodified() {
    let (p, a) = agent_command(
        Path::new("/bin/zsh"),
        Path::new("/x/claude"),
        &["--settings".into(), "f".into()],
    );
    assert_eq!(p, Path::new("/bin/zsh"));
    assert_eq!(
        a,
        [
            "-l",
            "-i",
            "-c",
            r#"exec "$0" "$@""#,
            "/x/claude",
            "--settings",
            "f"
        ]
    );
    let (p, a) = agent_command(Path::new("/usr/bin/fish"), Path::new("/x/codex"), &[]);
    assert_eq!((p.as_path(), a.len()), (Path::new("/x/codex"), 0));
    assert_eq!(shell_command(Path::new("/bin/zsh")).1, ["-l"]);
}

#[test]
fn the_exec_wrapper_passes_arguments_with_spaces_through() {
    let (p, a) = agent_command(
        Path::new(crate::terminal::posix_sh()),
        Path::new("/bin/echo"),
        &["a b".into(), "$HOME".into()],
    );
    let (core, _rx) = Core::spawn(&SpawnSpec {
        program: p,
        args: a,
        ..spec("", &[])
    })
    .unwrap();
    wait_until("exit", || core.exit().is_some());
    wait_until("echo", || core.text().contains("a b $HOME"));
}

#[test]
fn a_stalled_child_never_blocks_input_and_queued_bytes_stay_bounded() {
    let (core, _rx) = Core::spawn(&spec("/bin/sleep", &["5"])).unwrap();
    let t = Instant::now();
    assert!(core.write(&vec![b'a'; 4 << 20]));
    assert!(core.write(&vec![b'b'; 4 << 20]));
    // Over the cap: refused as a whole, reported, and not queued.
    assert!(!core.write(&vec![b'c'; 4 << 20]));
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "write blocked: {:?}",
        t.elapsed()
    );
    assert!(core.pending_input() <= 8 << 20);
    core.kill();
}

#[test]
fn bell_floods_are_coalesced_until_the_view_paints() {
    let (core, rx) = Core::spawn(&spec(
        crate::terminal::posix_sh(),
        &[
            "-c",
            "i=0; while [ $i -lt 500 ]; do printf '\\a'; i=$((i+1)); done",
        ],
    ))
    .unwrap();
    wait_until("exit", || core.exit().is_some());
    wait_until("output", || core.with_term(|t| t.history_size()) == 0);
    std::thread::sleep(Duration::from_millis(100));
    let mut bells = 0;
    while let Ok(m) = rx.try_recv() {
        bells += matches!(m, Msg::Bell) as usize;
    }
    assert_eq!(bells, 1);
}
