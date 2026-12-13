//! Read-only client for the installed Codex App Server over stdio.
//!
//! Exactly four messages are ever sent: `initialize`, `initialized`, `account/read` and
//! `account/rateLimits/read`. No thread, turn or login method exists in this module, so no
//! model request can be made. Sign-in is whatever the Codex CLI already has; Foyer reads no
//! credential file. The helper is always shut down and reaped, whatever happens.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{CodexUsage, codex};

/// Longest accepted response line.
const MAX_LINE: u64 = 1 << 20;
const GRACE: Duration = Duration::from_millis(1200);

#[derive(Clone, Debug, PartialEq)]
pub enum CodexError {
    NotFound,
    Spawn(String),
    Timeout,
    /// The installed Codex does not offer a method this adapter needs.
    Unsupported(String),
    Rpc(String),
    Protocol(String),
}

impl std::fmt::Display for CodexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "Codex was not found on this Mac."),
            Self::Spawn(e) => write!(f, "Could not start the Codex app-server ({e})."),
            Self::Timeout => write!(f, "Codex did not answer in time."),
            Self::Unsupported(m) => write!(f, "This Codex version does not support {m}."),
            Self::Rpc(e) => write!(f, "Codex reported an error: {e}"),
            Self::Protocol(e) => write!(f, "Unexpected response from Codex ({e})."),
        }
    }
}

/// Kills and reaps the helper on every exit path.
struct Helper(Child);

impl Drop for Helper {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let end = Instant::now() + GRACE;
        while Instant::now() < end {
            if matches!(self.0.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn request(id: u64, method: &str, params: Value) -> String {
    format!(
        "{}\n",
        json!({"id": id, "method": method, "params": params})
    )
}

/// Reads bounded lines so a misbehaving helper cannot exhaust memory.
fn spawn_reader(out: impl Read + Send + 'static) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(out);
        loop {
            let mut line = String::new();
            let r = reader.by_ref().take(MAX_LINE).read_line(&mut line);
            match r {
                Ok(0) | Err(_) => break,
                Ok(_) if tx.send(line).is_err() => break,
                Ok(_) => {}
            }
        }
    });
    rx
}

struct Wire<W: Write> {
    tx: W,
    rx: Receiver<String>,
    end: Instant,
    /// Responses that arrived before their turn (the server answers in any order).
    early: Vec<Value>,
}

impl<W: Write> Wire<W> {
    fn send(&mut self, line: &str) -> Result<(), CodexError> {
        self.tx
            .write_all(line.as_bytes())
            .and_then(|_| self.tx.flush())
            .map_err(|e| CodexError::Protocol(format!("write: {e}")))
    }

    /// The `result` of the response to `id`; notifications and unrelated messages are skipped.
    fn response(&mut self, id: u64, method: &str) -> Result<Value, CodexError> {
        let is_mine = |m: &Value| m.get("id").and_then(Value::as_u64) == Some(id);
        if let Some(i) = self.early.iter().position(is_mine) {
            return reply(self.early.swap_remove(i), method);
        }
        loop {
            let left = self.end.saturating_duration_since(Instant::now());
            let line = match self.rx.recv_timeout(left) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => return Err(CodexError::Timeout),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(CodexError::Protocol("the helper exited".into()));
                }
            };
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if msg.get("method").is_some() {
                // A request from the server (never expected): decline it, never act on it.
                if let Some(sid) = msg.get("id") {
                    let err =
                        json!({"id": sid, "error": {"code": -32601, "message": "not supported"}});
                    self.send(&format!("{err}\n"))?;
                }
                continue;
            }
            if !is_mine(&msg) {
                if msg.get("id").is_some() {
                    self.early.push(msg);
                }
                continue;
            }
            return reply(msg, method);
        }
    }
}

/// The `result` of a response, or the error it carries.
fn reply(msg: Value, method: &str) -> Result<Value, CodexError> {
    if let Some(err) = msg.get("error") {
        let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
        let message = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return Err(if code == -32601 {
            CodexError::Unsupported(method.into())
        } else {
            CodexError::Rpc(message.chars().take(160).collect())
        });
    }
    msg.get("result")
        .cloned()
        .ok_or_else(|| CodexError::Protocol(format!("{method}: no result")))
}

/// The whole read-only conversation over an established channel.
fn converse<W: Write>(
    wire: &mut Wire<W>,
    version: Option<String>,
    now_ms: u64,
) -> Result<CodexUsage, CodexError> {
    let info = json!({"name": "aether-foyer", "title": "AETHER Foyer", "version": env!("CARGO_PKG_VERSION")});
    wire.send(&request(1, "initialize", json!({"clientInfo": info})))?;
    wire.response(1, "initialize")?;
    wire.send(&format!("{}\n", json!({"method": "initialized"})))?;
    wire.send(&request(2, "account/read", json!({"refreshToken": false})))?;
    wire.send(&request(3, "account/rateLimits/read", Value::Null))?;
    let account = wire.response(2, "account/read")?;
    let limits = wire.response(3, "account/rateLimits/read")?;
    Ok(codex::assemble(&account, &limits, version, now_ms))
}

/// `codex-cli 0.172.0`, from `codex --version`, within a second or two.
pub fn installed_version(codex: &Path) -> Option<String> {
    let mut child = Command::new(codex)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let rx = spawn_reader(child.stdout.take()?);
    let line = rx.recv_timeout(Duration::from_secs(3)).ok();
    child.kill().ok();
    child.wait().ok();
    line.map(|l| l.trim().chars().take(60).collect())
        .filter(|l: &String| !l.is_empty())
}

/// Runs one read-only observation. Blocking: call it from a background thread.
pub fn fetch(codex: &Path, timeout: Duration, now_ms: u64) -> Result<CodexUsage, CodexError> {
    if !codex.exists() {
        return Err(CodexError::NotFound);
    }
    let version = installed_version(codex);
    let mut child = Command::new(codex)
        .args(["app-server", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| CodexError::Spawn(e.to_string()))?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let helper = Helper(child);
    let (Some(tx), Some(out)) = (stdin, stdout) else {
        return Err(CodexError::Spawn("no stdio".into()));
    };
    let mut wire = Wire {
        tx,
        rx: spawn_reader(out),
        end: Instant::now() + timeout,
        early: Vec::new(),
    };
    let result = converse(&mut wire, version, now_ms);
    drop(wire);
    drop(helper);
    result
}

#[cfg(all(test, unix))]
#[path = "codex_rpc_tests.rs"]
mod tests;
