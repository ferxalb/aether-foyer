use super::*;
use std::path::PathBuf;

fn env() -> Environment {
    Environment::local(crate::terminal::posix_sh(), std::env::temp_dir())
}

/// Collects every message until the exit (bounded wait).
fn collect(rx: async_channel::Receiver<RunMsg>) -> (String, String, ExitFacts) {
    let (mut out, mut err) = (String::new(), String::new());
    let start = Instant::now();
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "no exit reported"
        );
        match rx.recv_blocking().expect("channel closed before exit") {
            RunMsg::Output(Stream::Stdout, t) => out.push_str(&t),
            RunMsg::Output(Stream::Stderr, t) => err.push_str(&t),
            RunMsg::Exited(exit) => return (out, err, exit),
        }
    }
}

#[test]
fn reports_output_streams_and_success() {
    let (run, rx) = start(&env(), "echo out; echo err >&2").unwrap();
    assert!(run.pid() > 0);
    let (out, err, exit) = collect(rx);
    assert_eq!(out, "out\n");
    assert_eq!(err, "err\n");
    assert_eq!(
        exit,
        ExitFacts {
            code: Some(0),
            signal: None,
            forced: false,
            lingering: false,
        }
    );
    assert!(run.exited());
}

#[test]
fn reports_the_real_failure_code() {
    let (_run, rx) = start(&env(), "echo nope >&2; exit 3").unwrap();
    let (_, err, exit) = collect(rx);
    assert_eq!(err, "nope\n");
    assert_eq!(exit.code, Some(3));
}

#[test]
fn runs_in_the_environment_folder_with_stdin_closed() {
    let dir = std::env::temp_dir().join(format!("foyer-work-cwd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let env = Environment::local(crate::terminal::posix_sh(), &dir);
    let (_run, rx) = start(&env, "pwd; cat; echo \"term=$TERM\"").unwrap();
    let (out, _, exit) = collect(rx);
    let real = std::fs::canonicalize(&dir).unwrap();
    assert!(
        out.starts_with(&format!("{}\n", real.display()))
            || out.starts_with(&format!("{}\n", dir.display())),
        "{out}"
    );
    assert!(out.ends_with("term=dumb\n"), "{out}");
    assert_eq!(exit.code, Some(0));
}

#[test]
fn missing_folder_starts_nothing() {
    let env = Environment::local(crate::terminal::posix_sh(), PathBuf::from("/nonexistent/foyer"));
    let error = start(&env, "echo hi").err().expect("must not start");
    assert!(error.contains("Folder not found"), "{error}");
}

#[test]
fn cancel_terminates_the_whole_process_group() {
    // The shell waits on `sleep`; killing only the shell would leave `sleep` holding the pipe.
    let (run, rx) = start(&env(), "echo started; sleep 30; echo never").unwrap();
    assert_eq!(
        rx.recv_blocking().unwrap(),
        RunMsg::Output(Stream::Stdout, "started\n".into())
    );
    let begin = Instant::now();
    run.cancel();
    let (out, _, exit) = collect(rx);
    assert!(!out.contains("never"));
    assert_eq!(exit.signal, Some(15), "{exit:?}");
    assert!(begin.elapsed() < KILL_AFTER, "SIGTERM alone must end it");
}

#[test]
fn cancel_escalates_when_terminate_is_ignored() {
    let (run, rx) = start(
        &env(),
        "trap '' TERM; echo armed; while :; do sleep 0.05; done",
    )
    .unwrap();
    assert_eq!(
        rx.recv_blocking().unwrap(),
        RunMsg::Output(Stream::Stdout, "armed\n".into())
    );
    run.cancel();
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !run.exited(),
        "still running after SIGTERM: must not be reported as ended"
    );
    let (_, _, exit) = collect(rx);
    assert_eq!(exit.signal, Some(9), "{exit:?}");
}

#[test]
fn dropping_a_run_kills_it() {
    let (run, rx) = start(&env(), "echo up; sleep 30").unwrap();
    assert!(matches!(rx.recv_blocking().unwrap(), RunMsg::Output(..)));
    drop(run);
    let (_, _, exit) = collect(rx);
    assert_eq!(exit.signal, Some(9));
}

#[test]
fn utf8_split_across_reads_is_reassembled() {
    let mut bytes = "é".as_bytes()[..1].to_vec();
    assert_eq!(take_utf8(&mut bytes), "");
    bytes.extend_from_slice(&"é".as_bytes()[1..]);
    bytes.extend_from_slice(b"\xffz");
    assert_eq!(take_utf8(&mut bytes), "é\u{fffd}z");
    assert!(bytes.is_empty());
}

/// Whether `pid` is a live (non-zombie) process. Zombies are dead: they only wait to be reaped,
/// and an orphan's reaper (PID 1) is outside the test's control.
fn alive(pid: u32) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("ps");
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

/// Reads the first stdout line (a pid the script printed).
fn first_pid(rx: &async_channel::Receiver<RunMsg>) -> u32 {
    match rx.recv_blocking().unwrap() {
        RunMsg::Output(Stream::Stdout, text) => text.trim().parse().expect("pid line"),
        other => panic!("expected a pid line, got {other:?}"),
    }
}

#[test]
fn cancel_reaches_descendants_that_outlive_the_shell() {
    // The shell (group leader) dies on SIGTERM; its child ignores SIGTERM and keeps the pipes.
    // Cancellation must not be reported until the whole group is gone.
    let (run, rx) = start(
        &env(),
        r#"sh -c 'trap "" TERM; echo $$; while :; do sleep 0.05; done'; echo after"#,
    )
    .unwrap();
    let child = first_pid(&rx);
    run.cancel();
    let (out, _, exit) = collect(rx);
    assert!(!out.contains("after"));
    assert!(
        !alive(child),
        "exit {exit:?} reported while a process of the group still runs"
    );
    assert!(exit.forced, "SIGKILL was needed and is recorded: {exit:?}");
}

#[test]
fn leader_exiting_cleanly_on_cancel_does_not_hide_a_survivor() {
    // The shell handles TERM by exiting 0, but its child ignores TERM.
    let (run, rx) = start(
        &env(),
        r#"trap 'exit 0' TERM; sh -c 'trap "" TERM; echo $$; while :; do sleep 0.05; done' & wait"#,
    )
    .unwrap();
    let child = first_pid(&rx);
    run.cancel();
    let (_, _, exit) = collect(rx);
    assert!(!alive(child), "survivor after reported exit {exit:?}");
    assert!(exit.forced);
    assert_eq!(
        crate::work::step::exit_state(exit, true),
        crate::work::step::StepState::Cancelled,
        "the leader's exit 0 is not success when Foyer had to kill the rest"
    );
}

#[test]
fn cancel_that_terminate_satisfies_is_not_forced() {
    let (run, rx) = start(&env(), "echo up; sleep 30").unwrap();
    assert!(matches!(rx.recv_blocking().unwrap(), RunMsg::Output(..)));
    run.cancel();
    let (_, _, exit) = collect(rx);
    assert!(!exit.forced, "{exit:?}");
}
