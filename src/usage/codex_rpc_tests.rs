use super::*;
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

fn fake_codex(name: &str, body: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("foyer-codex-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("codex");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Answers by method name, logs every method it receives to `$0.log`.
const SERVER: &str = r#"
if [ "$1" = "--version" ]; then echo "codex-cli 9.9.9"; exit 0; fi
log="$0.log"
while IFS= read -r line; do
  m=$(printf '%s' "$line" | sed -n 's/.*"method":"\([^"]*\)".*/\1/p')
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  echo "$m" >> "$log"
  case "$m" in
    initialize) echo '{"method":"noise/notification","params":{}}'; echo "{\"id\":$id,\"result\":{\"userAgent\":\"mock\"}}";;
    account/read) echo "{\"id\":$id,\"result\":{\"account\":{\"type\":\"chatgpt\",\"email\":\"a@b.c\",\"planType\":\"plus\"},\"requiresOpenaiAuth\":true}}";;
    account/rateLimits/read) echo "{\"id\":$id,\"result\":{\"rateLimits\":{\"limitId\":\"codex\",\"primary\":{\"usedPercent\":40,\"windowDurationMins\":300,\"resetsAt\":4102444800},\"secondary\":{\"usedPercent\":11,\"windowDurationMins\":10080,\"resetsAt\":4102444800}},\"rateLimitResetCredits\":{\"availableCount\":2}}}";;
  esac
done
"#;

#[test]
fn reads_account_and_limits_then_shuts_down() {
    let codex = fake_codex("ok", SERVER);
    let usage = fetch(&codex, Duration::from_secs(10), 1234).unwrap();
    assert_eq!(usage.plan.as_deref(), Some("Plus"));
    assert_eq!(usage.version.as_deref(), Some("codex-cli 9.9.9"));
    assert_eq!(usage.buckets[0].quotas[0].used_percent, 40.0);
    assert_eq!(usage.reset_credits, Some(2));
    assert_eq!(usage.at_ms, 1234);
    // Only the four read-only messages were ever sent; nothing could start a turn.
    let log = fs::read_to_string(format!("{}.log", codex.display())).unwrap();
    let sent: Vec<&str> = log.lines().collect();
    assert_eq!(
        sent,
        [
            "initialize",
            "initialized",
            "account/read",
            "account/rateLimits/read"
        ]
    );
}

#[test]
fn old_codex_without_the_method_is_unsupported() {
    let body = r#"
if [ "$1" = "--version" ]; then echo "codex-cli 0.1.0"; exit 0; fi
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{}}";;
    *'"account/read"'*) echo "{\"id\":$id,\"error\":{\"code\":-32601,\"message\":\"Method not found\"}}";;
  esac
done"#;
    let err = fetch(&fake_codex("old", body), Duration::from_secs(10), 1).unwrap_err();
    assert_eq!(err, CodexError::Unsupported("account/read".into()));
}

#[test]
fn a_silent_helper_times_out_and_is_reaped() {
    let started = Instant::now();
    let err = fetch(
        &fake_codex(
            "hang",
            "if [ \"$1\" = \"--version\" ]; then echo v; exit 0; fi\nsleep 30",
        ),
        Duration::from_millis(400),
        1,
    )
    .unwrap_err();
    assert_eq!(err, CodexError::Timeout);
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "the helper was killed, not awaited"
    );
}

#[test]
fn missing_binary_and_server_errors() {
    assert_eq!(
        fetch(Path::new("/nonexistent/codex"), Duration::from_secs(1), 1),
        Err(CodexError::NotFound)
    );
    let body = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  echo "{\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"not signed in\"}}"
done"#;
    let err = fetch(&fake_codex("err", body), Duration::from_secs(10), 1).unwrap_err();
    assert_eq!(err, CodexError::Rpc("not signed in".into()));
}

/// The real server answers `account/rateLimits/read` before `account/read`.
#[test]
fn out_of_order_responses_are_not_lost() {
    let body = r#"
[ "$1" = "--version" ] && { echo "codex-cli 9"; exit 0; }
while IFS= read -r line; do
  case "$line" in
    *'"initialize"'*) echo '{"id":1,"result":{}}';;
    *'"account/rateLimits/read"'*) echo '{"id":3,"result":{"rateLimits":{"primary":{"usedPercent":7,"windowDurationMins":300,"resetsAt":4102444800}}}}'
      echo '{"id":2,"result":{"account":{"type":"chatgpt","planType":"pro"}}}';;
  esac
done"#;
    let usage = fetch(&fake_codex("order", body), Duration::from_secs(10), 1).unwrap();
    assert_eq!(usage.plan.as_deref(), Some("Pro"));
    assert_eq!(usage.buckets[0].quotas[0].used_percent, 7.0);
}
