use super::*;
use std::path::PathBuf;

fn env() -> Environment {
    Environment::local("/bin/sh", std::env::temp_dir())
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
            signal: None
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
    let env = Environment::local("/bin/sh", &dir);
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
    let env = Environment::local("/bin/sh", PathBuf::from("/nonexistent/foyer"));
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
