//! Claude Code status line adapter: parses the documented status line JSON and implements
//! `aether-foyer --statusline`. Opt-in; it never refreshes on a timer (Claude Code calls it
//! on its own events) and writes only into Foyer's own data directory.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::Value;

use super::{ClaudeSession, Context, Cost, Quota};

/// Upper bound for a status line payload.
const MAX_INPUT: u64 = 256 * 1024;

/// One parsed report: the session's own facts and the account windows it carried.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub session: ClaudeSession,
    /// `None` when the payload had no `rate_limits` (API-key users, or before the first reply).
    pub account: Option<Vec<Quota>>,
}

fn num(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0)
}

fn int(v: Option<&Value>) -> Option<u64> {
    v.and_then(|v| {
        v.as_u64().or_else(|| {
            v.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0 && f.fract() == 0.0)
                .map(|f| f as u64)
        })
    })
}

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(80).collect())
}

fn window(v: &Value, id: &str, label: &str, mins: Option<u64>) -> Option<Quota> {
    let used = num(v.get("used_percentage"))?;
    Some(Quota {
        id: id.into(),
        label: label.into(),
        used_percent: used,
        window_mins: mins,
        resets_at: int(v.get("resets_at")).filter(|r| *r > 0),
        detail: None,
    })
}

fn spend(v: &Value) -> Option<Quota> {
    let mut q = window(v, "spend", "Spend limit", None)?;
    let period = text(v.get("period"));
    q.detail = match (num(v.get("used_usd")), num(v.get("limit_usd"))) {
        (Some(u), Some(l)) => Some(format!(
            "{} of {}{}",
            super::format::usd(u),
            super::format::usd(l),
            period.map(|p| format!(" {p}")).unwrap_or_default()
        )),
        _ => None,
    };
    Some(q)
}

fn account_windows(limits: &Value) -> Vec<Quota> {
    let mut out = Vec::new();
    if let Some(q) = limits
        .get("five_hour")
        .and_then(|w| window(w, "five_hour", "Session", Some(300)))
    {
        out.push(q);
    }
    if let Some(q) = limits
        .get("seven_day")
        .and_then(|w| window(w, "seven_day", "Weekly", Some(10_080)))
    {
        out.push(q);
    }
    if let Some(q) = limits.get("spend_limit").and_then(spend) {
        out.push(q);
    }
    out
}

fn context(root: &Value) -> Option<Context> {
    let c = root.get("context_window")?;
    let used = num(c.get("used_percentage"));
    // Token counts are zero before the first response; only trust them once a percentage exists.
    let tokens = used.and(int(c.get("total_input_tokens")));
    let ctx = Context {
        used_percent: used,
        window_size: int(c.get("context_window_size")).filter(|n| *n > 0),
        snapshot_tokens: tokens,
    };
    (ctx.used_percent.is_some() || ctx.window_size.is_some()).then_some(ctx)
}

fn cost(root: &Value) -> Option<Cost> {
    let c = root.get("cost")?;
    Some(Cost {
        usd: num(c.get("total_cost_usd"))?,
        duration_ms: int(c.get("total_duration_ms")),
        lines_added: int(c.get("total_lines_added")),
        lines_removed: int(c.get("total_lines_removed")),
    })
}

/// Parses a status line payload. `None` for anything that is not a JSON object.
pub fn parse(input: &str, at_ms: u64) -> Option<Report> {
    let root: Value = serde_json::from_str(input).ok()?;
    root.is_object().then_some(())?;
    let model =
        text(root.pointer("/model/display_name")).or_else(|| text(root.pointer("/model/id")));
    Some(Report {
        session: ClaudeSession {
            model,
            effort: text(root.pointer("/effort/level")),
            context: context(&root),
            cost: cost(&root),
            version: text(root.get("version")),
            at_ms,
        },
        account: root
            .get("rate_limits")
            .filter(|l| l.is_object())
            .map(account_windows),
    })
}

// ---- files --------------------------------------------------------------

pub fn status_path(base: &Path, id: &str) -> Option<PathBuf> {
    crate::agent::valid_id(id)
        .then(|| crate::agent::sessions_dir(base).join(format!("{id}.status.json")))
}

pub fn remove_status(base: &Path, id: &str) {
    if let Some(path) = status_path(base, id) {
        fs::remove_file(&path).ok();
        // A bridge's per-launch settings file sits beside it.
        fs::remove_file(path.with_file_name(format!("{id}.settings.json"))).ok();
    }
}

/// Modification time and length of a status file; compared before it is read again.
pub type Stamp = (SystemTime, u64);

/// Reads the status file of `id` if it changed since `last`. The time of the report is the
/// file's modification time, which is when the status line command wrote it.
pub fn read_changed(base: &Path, id: &str, last: Option<Stamp>) -> Option<(Stamp, Report)> {
    let path = status_path(base, id)?;
    let meta = fs::metadata(&path).ok()?;
    let modified = meta.modified().ok()?;
    let stamp = (modified, meta.len());
    if last == Some(stamp) || meta.len() > MAX_INPUT {
        return None;
    }
    let at_ms = modified.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
    let text = fs::read_to_string(&path).ok()?;
    parse(&text, at_ms).map(|report| (stamp, report))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        fs::remove_file(&tmp).ok();
    })
}

// ---- `--statusline` ------------------------------------------------------

/// The line Claude Code shows: short, and only from fields that were reported.
pub fn status_text(report: &Report) -> String {
    let s = &report.session;
    let mut parts: Vec<String> = Vec::new();
    parts.extend(s.model.clone());
    parts.extend(s.effort.clone());
    if let Some(p) = s.context.as_ref().and_then(|c| c.used_percent) {
        parts.push(format!("ctx {}%", p.round() as u64));
    }
    parts.join(" · ")
}

/// Largest payload read from stdin; collection only looks at the first [`MAX_INPUT`] bytes
/// but a forwarded payload is passed on whole.
const MAX_FORWARD: u64 = 4 * 1024 * 1024;

/// Entry point of `aether-foyer --statusline [--forward <command>]`. Silent on failure, so it
/// can never get in the way of Claude Code. With `--forward` (the user's consented bridge) the
/// original stdin is passed unchanged to the user's own status line command, whose output
/// and exit status become ours; collection happens first and its failure is ignored.
pub fn run_statusline() {
    let mut args = std::env::args().skip(2);
    let forward = match args.next().as_deref() {
        Some("--forward") => args.next(),
        _ => None,
    };
    let mut input = Vec::new();
    std::io::stdin()
        .take(MAX_FORWARD)
        .read_to_end(&mut input)
        .ok();
    let report = (input.len() as u64 <= MAX_INPUT)
        .then(|| std::str::from_utf8(&input).ok())
        .flatten()
        .and_then(|text| parse(text, 0).map(|r| (text, r)));
    if let Some((text, _)) = &report {
        store_payload(text);
    }
    match forward {
        Some(command) => std::process::exit(forward_to(&command, &input)),
        None => {
            if let Some((_, report)) = report {
                println!("{}", status_text(&report));
            }
        }
    }
}

/// Runs the user's command through the shell with `input` on stdin; stdout and stderr are
/// inherited so its output reaches Claude Code untouched. Returns its exit code.
fn forward_to(command: &str, input: &[u8]) -> i32 {
    use std::process::{Command, Stdio};
    let (program, args) = if cfg!(windows) {
        crate::terminal::run_line(&crate::terminal::default_shell(), command, false)
    } else {
        ("/bin/sh".into(), vec!["-c".to_string(), command.to_string()])
    };
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
    else {
        return 0;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let data = input.to_vec();
        std::thread::spawn(move || {
            use std::io::Write;
            stdin.write_all(&data).ok();
        });
    }
    child.wait().ok().and_then(|s| s.code()).unwrap_or(0)
}

fn store_payload(input: &str) -> Option<()> {
    let id = std::env::var("AETHER_FOYER_LAUNCH").ok()?;
    let base = PathBuf::from(std::env::var_os("AETHER_FOYER_DIR")?);
    let path = status_path(&base, &id)?;
    // Only sessions Foyer launched have a directory; a stray run elsewhere writes nothing.
    path.parent()?.is_dir().then_some(())?;
    write_atomic(&path, input.as_bytes()).ok()
}

#[cfg(test)]
#[path = "claude_tests.rs"]
mod tests;
