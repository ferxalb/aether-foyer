use super::*;

/// The documented example payload (trimmed to the fields Foyer reads).
const FULL: &str = r#"{
  "session_id": "abc123", "version": "2.1.90",
  "model": {"id": "claude-opus-5-5", "display_name": "Opus"},
  "cost": {"total_cost_usd": 0.01234, "total_duration_ms": 45000, "total_lines_added": 156, "total_lines_removed": 23},
  "context_window": {"total_input_tokens": 15500, "total_output_tokens": 1200, "context_window_size": 200000,
    "used_percentage": 8, "remaining_percentage": 92,
    "current_usage": {"input_tokens": 8500, "output_tokens": 1200, "cache_creation_input_tokens": 5000, "cache_read_input_tokens": 2000}},
  "effort": {"level": "high"},
  "rate_limits": {
    "five_hour": {"used_percentage": 23.5, "resets_at": 1738425600},
    "seven_day": {"used_percentage": 41.2, "resets_at": 1738857600},
    "spend_limit": {"used_percentage": 62.8, "resets_at": 1740787200, "used_usd": 314.12, "limit_usd": 500, "period": "monthly"}}
}"#;

#[test]
fn parses_the_documented_payload() {
    let r = parse(FULL, 5).unwrap();
    let s = &r.session;
    assert_eq!(s.model.as_deref(), Some("Opus"));
    assert_eq!(s.effort.as_deref(), Some("high"));
    assert_eq!(s.version.as_deref(), Some("2.1.90"));
    let ctx = s.context.as_ref().unwrap();
    assert_eq!(ctx.used_percent, Some(8.0));
    assert_eq!(ctx.window_size, Some(200_000));
    assert_eq!(ctx.snapshot_tokens, Some(15_500));
    let cost = s.cost.as_ref().unwrap();
    assert!((cost.usd - 0.01234).abs() < 1e-9);
    assert_eq!(cost.lines_added, Some(156));
    let q = r.account.unwrap();
    assert_eq!(q.len(), 3);
    assert_eq!(
        (q[0].window_mins, q[0].resets_at),
        (Some(300), Some(1_738_425_600))
    );
    assert_eq!(q[1].window_mins, Some(10_080));
    assert_eq!(q[2].detail.as_deref(), Some("$314.12 of $500.00 monthly"));
}

#[test]
fn missing_values_stay_missing() {
    // Before the first response: null percentages, zero tokens, no rate limits, no cost.
    let early = r#"{"model":{"display_name":"Sonnet"},
        "context_window":{"total_input_tokens":0,"context_window_size":200000,"used_percentage":null,"current_usage":null}}"#;
    let r = parse(early, 1).unwrap();
    let ctx = r.session.context.unwrap();
    assert_eq!(ctx.used_percent, None);
    assert_eq!(
        ctx.snapshot_tokens, None,
        "zero tokens before a reply are not a measurement"
    );
    assert_eq!(ctx.window_size, Some(200_000));
    assert!(r.session.cost.is_none());
    assert!(r.account.is_none());
    assert_eq!(r.session.effort, None);
}

#[test]
fn windows_are_independent_and_junk_is_dropped() {
    let one = r#"{"rate_limits":{"seven_day":{"used_percentage":10,"resets_at":99}}}"#;
    let q = parse(one, 1).unwrap().account.unwrap();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].id, "seven_day");
    let bad = r#"{"rate_limits":{"five_hour":{"used_percentage":-4,"resets_at":1},"seven_day":{"resets_at":5}}}"#;
    assert_eq!(parse(bad, 1).unwrap().account.unwrap().len(), 0);
    assert!(parse("[1]", 1).is_none());
    assert!(parse("not json", 1).is_none());
}

#[test]
fn status_text_uses_only_reported_fields() {
    assert_eq!(
        status_text(&parse(FULL, 1).unwrap()),
        "Opus · high · ctx 8%"
    );
    assert_eq!(status_text(&parse("{}", 1).unwrap()), "");
}

#[test]
fn status_files_round_trip_and_skip_unchanged() {
    let dir = std::env::temp_dir().join(format!("foyer-status-{}", std::process::id()));
    let sessions = crate::agent::sessions_dir(&dir);
    fs::create_dir_all(&sessions).unwrap();
    let path = status_path(&dir, "ab-1").unwrap();
    write_atomic(&path, FULL.as_bytes()).unwrap();
    let (stamp, report) = read_changed(&dir, "ab-1", None).unwrap();
    assert_eq!(report.session.model.as_deref(), Some("Opus"));
    assert!(
        read_changed(&dir, "ab-1", Some(stamp)).is_none(),
        "unchanged files are not re-read"
    );
    assert!(status_path(&dir, "../x").is_none());
    remove_status(&dir, "ab-1");
    assert!(read_changed(&dir, "ab-1", None).is_none());
    fs::remove_dir_all(&dir).ok();
}
