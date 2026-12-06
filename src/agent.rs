//! Agent integration that needs no GPUI: executable detection and opt-in Claude Code
//! lifecycle tracking through documented hooks. Running a process is the terminal's job
//! (`terminal.rs`); nothing here is needed to execute a shell or a CLI.
//!
//! Tracking works without a daemon or database. Foyer launches `claude --settings <file>`
//! with a Foyer-owned settings file (user and project settings are never touched). That
//! file registers this same binary as an async command hook (`aether-foyer --hook`), which
//! appends one line per event to `<config dir>/sessions/<launch id>.log`. Foyer folds those
//! lines into what it shows. Nothing is inferred beyond what the hooks reported.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

// ---- kinds and detection ------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentKind {
    Claude,
    Codex,
    /// Google's Antigravity CLI (`agy`).
    Antigravity,
    Shell,
    /// A user-written command line run through the login shell.
    Custom,
}

impl AgentKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::Shell => "Shell",
            Self::Custom => "Command",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Shell => "shell",
            Self::Custom => "custom",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        [
            Self::Claude,
            Self::Codex,
            Self::Antigravity,
            Self::Shell,
            Self::Custom,
        ]
            .into_iter()
            .find(|k| k.key() == key)
    }
}

/// Locally installed agent executables.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detected {
    pub claude: Option<PathBuf>,
    pub codex: Option<PathBuf>,
    /// The `agy` executable.
    pub antigravity: Option<PathBuf>,
}

impl Detected {
    pub fn detect() -> Self {
        let dirs = search_dirs();
        Self {
            claude: find_in(&dirs, "claude"),
            codex: find_in(&dirs, "codex"),
            antigravity: find_in(&dirs, "agy"),
        }
    }
    pub fn path(&self, kind: AgentKind) -> Option<&Path> {
        match kind {
            AgentKind::Claude => self.claude.as_deref(),
            AgentKind::Codex => self.codex.as_deref(),
            AgentKind::Antigravity => self.antigravity.as_deref(),
            AgentKind::Shell | AgentKind::Custom => None,
        }
    }
    /// A shell or custom command is always launchable; agents need an executable.
    pub fn available(&self, kind: AgentKind) -> bool {
        matches!(kind, AgentKind::Shell | AgentKind::Custom) || self.path(kind).is_some()
    }
}

/// `$PATH` plus the usual install locations: apps started from Finder get a minimal `PATH`.
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for rel in [
            ".local/bin",
            ".claude/local",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            ".cargo/bin",
        ] {
            dirs.push(home.join(rel));
        }
    }
    dirs.push("/opt/homebrew/bin".into());
    dirs.push("/usr/local/bin".into());
    dirs
}

pub fn find_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().map(|d| d.join(name)).find(|p| is_executable(p))
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

// ---- launching ----------------------------------------------------------

pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// What a tracked Claude Code launch needs to report back to Foyer.
pub struct Tracking<'a> {
    pub launch_id: &'a str,
    pub base_dir: &'a Path,
    pub settings_file: &'a Path,
}

/// Extra arguments for a launch. Only Claude Code takes any, and only when tracking is on:
/// Foyer's own hooks file is passed with `--settings`; the agent's own settings stay untouched.
pub fn launch_args(kind: AgentKind, tracking: Option<&Tracking>) -> Vec<String> {
    match (kind, tracking) {
        (AgentKind::Claude, Some(t)) => vec![
            "--settings".into(),
            t.settings_file.to_string_lossy().into_owned(),
        ],
        _ => Vec::new(),
    }
}

/// Environment the hook recorder needs to find its session log.
pub fn launch_env(tracking: Option<&Tracking>) -> Vec<(String, String)> {
    match tracking {
        Some(t) => vec![
            ("AETHER_FOYER_LAUNCH".into(), t.launch_id.into()),
            (
                "AETHER_FOYER_DIR".into(),
                t.base_dir.to_string_lossy().into_owned(),
            ),
        ],
        None => Vec::new(),
    }
}

// ---- sessions on disk ---------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub id: String,
    pub kind: AgentKind,
    pub project: PathBuf,
    pub tracked: bool,
    pub started_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    /// Nothing reported (untracked sessions, or tracked ones before the first event).
    Unknown,
    Starting,
    Working,
    Tool,
    NeedsInput,
    Idle,
    Ended,
}

impl Activity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "No data",
            Self::Starting => "Started",
            Self::Working => "Working",
            Self::Tool => "Running tool",
            Self::NeedsInput => "Needs input",
            Self::Idle => "Idle",
            Self::Ended => "Ended",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Observed {
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub activity: Activity,
    /// Tool name, or the text of an intervention request / end reason.
    pub detail: Option<String>,
    pub last_event: Option<String>,
    pub last_ms: Option<u64>,
}

impl Default for Observed {
    fn default() -> Self {
        Self {
            session_id: None,
            model: None,
            activity: Activity::Unknown,
            detail: None,
            last_event: None,
            last_ms: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub launch: Launch,
    pub observed: Observed,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn new_launch_id() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "{:x}-{:x}-{:x}",
        now_ms(),
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn sessions_dir(base: &Path) -> PathBuf {
    base.join("sessions")
}

fn log_path(base: &Path, id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| sessions_dir(base).join(format!("{id}.log")))
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "")
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

pub fn write_launch(base: &Path, launch: &Launch) -> std::io::Result<()> {
    let path = log_path(base, &launch.id)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad launch id"))?;
    fs::create_dir_all(sessions_dir(base))?;
    fs::write(
        path,
        format!(
            "launch\t{}\t{}\t{}\t{}\n",
            launch.kind.key(),
            u8::from(launch.tracked),
            launch.started_ms,
            esc(&launch.project.to_string_lossy()),
        ),
    )
}

/// Appends to an existing log only; never creates one (hooks outside a Foyer launch are no-ops).
fn append(path: &Path, line: &str) -> std::io::Result<()> {
    let mut f = fs::OpenOptions::new().append(true).open(path)?;
    f.write_all(line.as_bytes())
}

pub fn remove_session(base: &Path, id: &str) {
    if let Some(path) = log_path(base, id) {
        fs::remove_file(path).ok();
    }
    crate::usage::claude::remove_status(base, id);
}

/// Modification time and length of a hook log; compared before the file is read again.
pub type Stamp = (SystemTime, u64);

/// Re-reads only the logs of `ids` (the sessions Foyer launched with tracking) and only when
/// their stamp changed since `stamps` last saw them; unchanged sessions are copied from `prev`.
/// No directory scan, no read of a quiet log. Sessions whose log vanished are dropped.
pub fn refresh_tracked(
    base: &Path,
    ids: &[&str],
    prev: &[Session],
    stamps: &mut std::collections::HashMap<String, Stamp>,
) -> Vec<Session> {
    stamps.retain(|k, _| ids.contains(&k.as_str()));
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(path) = log_path(base, id) else {
            continue;
        };
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let stamp = (meta.modified().unwrap_or(UNIX_EPOCH), meta.len());
        if stamps.get(*id) == Some(&stamp) {
            if let Some(old) = prev.iter().find(|s| s.launch.id == *id) {
                out.push(old.clone());
                continue;
            }
        }
        if let Some(session) = fs::read_to_string(&path)
            .ok()
            .and_then(|t| parse_session(id, &t))
        {
            stamps.insert((*id).to_string(), stamp);
            out.push(session);
        }
    }
    out
}

/// Newest first. Unreadable or malformed logs are skipped.
#[cfg(test)]
pub fn load_sessions(base: &Path) -> Vec<Session> {
    let Ok(rd) = fs::read_dir(sessions_dir(base)) else {
        return Vec::new();
    };
    let mut out: Vec<Session> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let id = name.strip_suffix(".log")?;
            parse_session(id, &fs::read_to_string(e.path()).ok()?)
        })
        .collect();
    out.sort_by(|a, b| b.launch.started_ms.cmp(&a.launch.started_ms));
    out
}

/// Removes logs not touched for `max_age`.
pub fn prune(base: &Path, max_age: Duration) {
    let Ok(rd) = fs::read_dir(sessions_dir(base)) else {
        return;
    };
    for e in rd.filter_map(|e| e.ok()) {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > max_age);
        if old
            && e.path()
                .extension()
                .is_some_and(|x| x == "log" || x == "json")
        {
            fs::remove_file(e.path()).ok();
        }
    }
}

struct Event<'a> {
    ts: u64,
    name: &'a str,
    session: &'a str,
    model: &'a str,
    tool: &'a str,
    ntype: &'a str,
    message: &'a str,
    reason: &'a str,
}

pub fn parse_session(id: &str, text: &str) -> Option<Session> {
    let mut launch = None;
    let mut observed = Observed::default();
    let mut events: Vec<(u64, Vec<String>)> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.first().copied() {
            Some("launch") if f.len() >= 5 => {
                launch = Some(Launch {
                    id: id.to_string(),
                    kind: AgentKind::from_key(f[1])?,
                    tracked: f[2] == "1",
                    started_ms: f[3].parse().ok()?,
                    project: PathBuf::from(unesc(f[4])),
                });
            }
            Some("ev") if f.len() >= 9 => {
                events.push((
                    f[1].parse().unwrap_or(0),
                    f[2..].iter().map(|s| unesc(s)).collect(),
                ));
            }
            _ => {}
        }
    }
    // Async hooks may land out of order; the timestamp is the truth. Stable for ties.
    events.sort_by_key(|(ts, _)| *ts);
    for (ts, f) in &events {
        fold(
            &mut observed,
            &Event {
                ts: *ts,
                name: &f[0],
                session: &f[1],
                model: &f[2],
                tool: &f[3],
                ntype: &f[4],
                message: &f[5],
                reason: &f[6],
            },
        );
    }
    Some(Session {
        launch: launch?,
        observed,
    })
}

fn some(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

fn fold(o: &mut Observed, e: &Event) {
    if !e.session.is_empty() {
        o.session_id = some(e.session);
    }
    if !e.model.is_empty() && e.name != "PreModelSwitch" {
        o.model = some(e.model);
    }
    let (activity, detail) = match e.name {
        "SessionStart" => (Activity::Starting, None),
        "UserPromptSubmit" | "PostToolUse" => (Activity::Working, None),
        "PreToolUse" => (Activity::Tool, some(e.tool)),
        "PermissionRequest" => (
            Activity::NeedsInput,
            Some(if e.tool.is_empty() {
                "Permission requested".into()
            } else {
                format!("Permission to use {}", e.tool)
            }),
        ),
        "Notification" => {
            if e.ntype.contains("permission") || e.ntype.contains("elicitation") {
                (
                    Activity::NeedsInput,
                    Some(if e.message.is_empty() {
                        "Waiting for your response".into()
                    } else {
                        e.message.to_string()
                    }),
                )
            } else if e.ntype.contains("idle") {
                (Activity::Idle, some(e.message))
            } else {
                (o.activity, o.detail.clone())
            }
        }
        "Stop" => (Activity::Idle, None),
        "SessionEnd" => (Activity::Ended, some(e.reason)),
        _ => (o.activity, o.detail.clone()),
    };
    o.activity = activity;
    o.detail = detail;
    o.last_event = Some(e.name.to_string());
    o.last_ms = Some(e.ts);
}

// ---- Claude Code hooks --------------------------------------------------

/// Lifecycle events Foyer listens to (names from the Claude Code hooks reference).
const EVENTS: [&str; 9] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PermissionRequest",
    "Notification",
    "Stop",
    "SessionEnd",
    "PostModelSwitch",
];

fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Settings JSON for `claude --settings`. Handlers are async and print nothing, so they
/// never block Claude Code and never return a decision (permissions are left to Claude Code).
pub fn hooks_settings(exe: &Path) -> String {
    let command = format!("{} --hook", sh_quote(&exe.to_string_lossy()));
    let entries: Vec<String> = EVENTS
        .iter()
        .map(|ev| {
            format!(
                "\"{ev}\":[{{\"hooks\":[{{\"type\":\"command\",\"command\":{},\"async\":true}}]}}]",
                json_str(&command)
            )
        })
        .collect();
    format!("{{\"hooks\":{{{}}}}}\n", entries.join(","))
}

/// Writes Foyer's own settings file (atomically). Returns its path.
pub fn write_hooks_settings(base: &Path, exe: &Path) -> std::io::Result<PathBuf> {
    fs::create_dir_all(base)?;
    let path = base.join("claude-hooks.json");
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, hooks_settings(exe))?;
    fs::rename(&tmp, &path)?;
    Ok(path)
}

/// Entry point of `aether-foyer --hook`: reads the hook payload on stdin and appends a record.
/// Silent and always successful so it can never interfere with Claude Code.
pub fn run_hook() {
    let _ = hook_inner();
}

fn hook_inner() -> Option<()> {
    let id = std::env::var("AETHER_FOYER_LAUNCH").ok()?;
    let base = PathBuf::from(std::env::var_os("AETHER_FOYER_DIR")?);
    let path = log_path(&base, &id)?;
    let mut input = String::new();
    std::io::stdin()
        .take(1 << 20)
        .read_to_string(&mut input)
        .ok()?;
    let line = event_line(&input, now_ms())?;
    append(&path, &line).ok()
}

fn clip(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}

/// One log line for a hook payload. Prompts and tool inputs are deliberately not recorded.
pub fn event_line(input: &str, ts: u64) -> Option<String> {
    let json = Json::parse(input)?;
    let s = |k: &str| json.get(k).and_then(Json::as_str).unwrap_or("");
    let name = s("hook_event_name");
    if name.is_empty() {
        return None;
    }
    let model = if s("model").is_empty() {
        s("to_model")
    } else {
        s("model")
    };
    let reason = if s("reason").is_empty() {
        s("source")
    } else {
        s("reason")
    };
    Some(format!(
        "ev\t{ts}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        esc(name),
        esc(s("session_id")),
        esc(model),
        esc(s("tool_name")),
        esc(s("notification_type")),
        esc(&clip(s("message"), 300)),
        esc(reason),
    ))
}

// ---- minimal JSON reader (hook payloads only) ---------------------------

#[derive(Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Option<Json> {
        let mut p = Parser {
            b: text.as_bytes(),
            i: 0,
            depth: 0,
        };
        let v = p.value()?;
        p.ws();
        (p.i == p.b.len()).then_some(v)
    }
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    depth: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.b.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> Option<()> {
        self.ws();
        (self.b.get(self.i) == Some(&c)).then(|| self.i += 1)
    }
    fn lit(&mut self, word: &str, v: Json) -> Option<Json> {
        self.b[self.i..].starts_with(word.as_bytes()).then(|| {
            self.i += word.len();
            v
        })
    }
    fn value(&mut self) -> Option<Json> {
        self.ws();
        match *self.b.get(self.i)? {
            b'{' => {
                self.nest()?;
                self.i += 1;
                let mut m = Vec::new();
                if self.eat(b'}').is_none() {
                    loop {
                        self.ws();
                        let k = self.string()?;
                        self.eat(b':')?;
                        m.push((k, self.value()?));
                        if self.eat(b',').is_none() {
                            self.eat(b'}')?;
                            break;
                        }
                    }
                }
                self.depth -= 1;
                Some(Json::Obj(m))
            }
            b'[' => {
                self.nest()?;
                self.i += 1;
                let mut a = Vec::new();
                if self.eat(b']').is_none() {
                    loop {
                        a.push(self.value()?);
                        if self.eat(b',').is_none() {
                            self.eat(b']')?;
                            break;
                        }
                    }
                }
                self.depth -= 1;
                Some(Json::Arr(a))
            }
            b'"' => self.string().map(Json::Str),
            b't' => self.lit("true", Json::Bool(true)),
            b'f' => self.lit("false", Json::Bool(false)),
            b'n' => self.lit("null", Json::Null),
            _ => {
                let start = self.i;
                while self
                    .b
                    .get(self.i)
                    .is_some_and(|c| matches!(c, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
                {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[start..self.i])
                    .ok()?
                    .parse()
                    .ok()
                    .map(Json::Num)
            }
        }
    }
    fn nest(&mut self) -> Option<()> {
        self.depth += 1;
        (self.depth <= 64).then_some(())
    }
    fn hex4(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
    fn string(&mut self) -> Option<String> {
        if self.b.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp)
                                && self.b[self.i..].starts_with(b"\\u")
                            {
                                self.i += 2;
                                let lo = self.hex4()?;
                                cp = 0x10000
                                    + ((cp - 0xD800) << 10)
                                    + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            char::from_u32(cp).unwrap_or('\u{FFFD}')
                        }
                        other => other as char,
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("foyer-agent-{name}-{}", std::process::id()));
        fs::remove_dir_all(&d).ok();
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn json_reads_nested_payloads_and_rejects_garbage() {
        let j =
            Json::parse(r#"{"a":"x\ty\u00e9\ud83d\ude00","n":{"k":[1,2.5,null,true]},"m":"q\"z"}"#)
                .unwrap();
        assert_eq!(j.get("a").and_then(Json::as_str), Some("x\tyé😀"));
        assert_eq!(j.get("m").and_then(Json::as_str), Some("q\"z"));
        assert!(j.get("n").is_some());
        for bad in ["", "{", "{\"a\":}", "[1,]x", "{\"a\":\"\\"] {
            assert!(Json::parse(bad).is_none(), "{bad}");
        }
        assert!(Json::parse(&"[".repeat(500)).is_none(), "depth limited");
    }

    #[test]
    fn generated_hook_settings_are_valid_and_only_register_command_hooks() {
        let text = hooks_settings(Path::new("/Apps/it's/foyer"));
        let j = Json::parse(&text).expect("valid json");
        let Json::Obj(events) = j.get("hooks").unwrap() else {
            panic!()
        };
        assert_eq!(events.len(), EVENTS.len());
        let Json::Arr(groups) = &events[0].1 else {
            panic!()
        };
        let h = groups[0].get("hooks").unwrap();
        let Json::Arr(h) = h else { panic!() };
        assert_eq!(h[0].get("type").and_then(Json::as_str), Some("command"));
        assert_eq!(
            h[0].get("command").and_then(Json::as_str),
            Some("'/Apps/it'\\''s/foyer' --hook")
        );
        assert_eq!(h[0].get("async"), Some(&Json::Bool(true)));
        assert!(!text.contains("permissionDecision") && !text.contains("bypass"));
    }

    #[test]
    fn only_tracked_claude_gets_settings_and_env() {
        let t = Tracking {
            launch_id: "a-1",
            base_dir: Path::new("/cfg dir"),
            settings_file: Path::new("/cfg dir/h.json"),
        };
        assert_eq!(
            launch_args(AgentKind::Claude, Some(&t)),
            ["--settings", "/cfg dir/h.json"]
        );
        assert!(launch_args(AgentKind::Claude, None).is_empty());
        assert!(launch_args(AgentKind::Codex, Some(&t)).is_empty());
        assert!(launch_args(AgentKind::Antigravity, Some(&t)).is_empty());
        assert!(launch_args(AgentKind::Shell, None).is_empty());
        let env = launch_env(Some(&t));
        assert_eq!(
            env[0],
            ("AETHER_FOYER_LAUNCH".to_string(), "a-1".to_string())
        );
        assert_eq!(env[1].1, "/cfg dir");
        assert!(launch_env(None).is_empty());
    }

    #[test]
    fn antigravity_is_the_agy_executable() {
        assert_eq!(AgentKind::from_key("antigravity"), Some(AgentKind::Antigravity));
        assert_eq!(AgentKind::Antigravity.label(), "Antigravity");
        let d = Detected::default();
        assert!(!d.available(AgentKind::Antigravity));
        let d = Detected {
            antigravity: Some(PathBuf::from("/bin/agy")),
            ..Default::default()
        };
        assert_eq!(d.path(AgentKind::Antigravity), Some(Path::new("/bin/agy")));
    }

    #[test]
    fn detection_requires_an_executable_file() {
        let d = tmp("detect");
        fs::write(d.join("claude"), "#!/bin/sh\n").unwrap();
        fs::write(d.join("codex"), "x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(d.join("claude"), fs::Permissions::from_mode(0o755)).unwrap();
            fs::set_permissions(d.join("codex"), fs::Permissions::from_mode(0o644)).unwrap();
            let dirs = [PathBuf::from("/nonexistent"), d.clone()];
            assert_eq!(find_in(&dirs, "claude"), Some(d.join("claude")));
            assert_eq!(find_in(&dirs, "codex"), None, "not executable");
        }
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn hook_events_fold_into_observed_state() {
        let base = tmp("fold");
        let launch = Launch {
            id: "L1".into(),
            kind: AgentKind::Claude,
            project: "/p/x\ty".into(),
            tracked: true,
            started_ms: 1000,
        };
        write_launch(&base, &launch).unwrap();
        let log = log_path(&base, "L1").unwrap();
        let ev = |ts: u64, json: &str| append(&log, &event_line(json, ts).unwrap()).unwrap();
        // Written out of order on purpose: timestamps decide.
        ev(
            1100,
            r#"{"hook_event_name":"UserPromptSubmit","session_id":"s1","prompt":"SECRET PROMPT"}"#,
        );
        ev(
            1000,
            r#"{"hook_event_name":"SessionStart","session_id":"s1","model":"claude-opus-5-5","source":"startup"}"#,
        );
        ev(
            1200,
            r#"{"hook_event_name":"PreToolUse","session_id":"s1","tool_name":"Bash","tool_input":{"command":"rm -rf x"}}"#,
        );
        ev(
            1300,
            r#"{"hook_event_name":"PermissionRequest","session_id":"s1","tool_name":"Bash"}"#,
        );

        let s = &load_sessions(&base)[0];
        assert_eq!(s.launch, launch);
        assert_eq!(s.observed.session_id.as_deref(), Some("s1"));
        assert_eq!(s.observed.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(s.observed.activity, Activity::NeedsInput);
        assert_eq!(s.observed.detail.as_deref(), Some("Permission to use Bash"));
        assert_eq!(s.observed.last_ms, Some(1300));
        let raw = fs::read_to_string(&log).unwrap();
        assert!(
            !raw.contains("SECRET") && !raw.contains("rm -rf"),
            "prompts and tool input are not stored"
        );

        ev(
            1400,
            r#"{"hook_event_name":"PostToolUse","session_id":"s1","tool_name":"Bash"}"#,
        );
        ev(
            1500,
            r#"{"hook_event_name":"Notification","notification_type":"idle_prompt","message":"Claude is waiting for your input"}"#,
        );
        let s = &load_sessions(&base)[0];
        assert_eq!(
            (s.observed.activity, s.observed.detail.as_deref()),
            (Activity::Idle, Some("Claude is waiting for your input"))
        );
        ev(1600, r#"{"hook_event_name":"SessionEnd","reason":"other"}"#);
        let s = &load_sessions(&base)[0];
        assert_eq!(s.observed.activity, Activity::Ended);

        // Hooks never create logs for sessions Foyer did not launch.
        assert!(append(&log_path(&base, "nope").unwrap(), "x").is_err());
        assert!(log_path(&base, "../evil").is_none());
        // Incremental refresh: unchanged logs are not parsed again, changed ones are.
        let mut stamps = std::collections::HashMap::new();
        let first = refresh_tracked(&base, &["L1", "missing"], &[], &mut stamps);
        assert_eq!(first.len(), 1, "a session without a log is dropped");
        let mut tampered = first.clone();
        tampered[0].observed.model = Some("cached".into());
        let again = refresh_tracked(&base, &["L1"], &tampered, &mut stamps);
        assert_eq!(
            again[0].observed.model.as_deref(),
            Some("cached"),
            "unchanged log is served from the cache"
        );
        ev(
            1700,
            r#"{"hook_event_name":"SessionStart","model":"claude-new"}"#,
        );
        let changed = refresh_tracked(&base, &["L1"], &tampered, &mut stamps);
        assert_eq!(changed[0].observed.model.as_deref(), Some("claude-new"));
        assert!(refresh_tracked(&base, &[], &changed, &mut stamps).is_empty() && stamps.is_empty());

        remove_session(&base, "L1");
        assert!(load_sessions(&base).is_empty());
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn untracked_launch_reports_no_data_and_junk_is_ignored() {
        let s = parse_session("U", "launch\tcodex\t0\t5\t/p\nev\tnot-enough\ngarbage\n").unwrap();
        assert_eq!(s.observed, Observed::default());
        assert!(parse_session("U", "ev\t1\n").is_none());
        assert!(event_line("{}", 1).is_none() && event_line("nope", 1).is_none());
    }
}
