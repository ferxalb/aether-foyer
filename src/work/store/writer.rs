//! The store's only writer: a background thread fed through a channel, so no disk operation
//! runs on the UI thread. Failures are reported back once per session and that session stops
//! being written (a file with a gap would replay differently from what happened).

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::sync::mpsc;
use std::time::Duration;

use super::{StorePaths, open_private};
use crate::work::codec::{SessionHeader, encode_header};
use crate::work::ids::SessionId;

pub enum Op {
    /// Appends encoded events, creating the file (with its header) on first use. `sync`
    /// asks for an `fsync` after writing.
    Append {
        header: SessionHeader,
        lines: Vec<String>,
        sync: bool,
    },
    /// Removes a session's file.
    Delete(SessionId),
    /// Removes every session file and the state file.
    DeleteAll,
    /// Replaces `state.json` (temp file, then rename).
    State(String),
    /// Answers once every earlier operation is done.
    Flush(mpsc::Sender<()>),
    /// Answers once every earlier record of the session is written *and* synchronized to the
    /// storage device (`fsync`), or with the reason it is not. Used before side effects that
    /// must not start without a durable record of the intent to start them.
    Barrier {
        session: SessionId,
        done: async_channel::Sender<Result<(), String>>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct WriteFailure {
    /// The session that is no longer being saved; `None` for the state file or a deletion.
    pub session: Option<SessionId>,
    pub message: String,
}

pub struct Writer {
    tx: mpsc::Sender<Op>,
}

impl Writer {
    pub fn spawn(paths: StorePaths) -> (Self, async_channel::Receiver<WriteFailure>) {
        let (tx, rx) = mpsc::channel();
        let (fail_tx, fail_rx) = async_channel::unbounded();
        std::thread::Builder::new()
            .name("work-store".into())
            .spawn(move || Worker::new(paths, fail_tx).run(rx))
            .expect("spawn work-store thread");
        (Self { tx }, fail_rx)
    }

    pub fn send(&self, op: Op) {
        self.tx.send(op).ok();
    }

    /// Waits up to `timeout` for every queued operation; false if it did not finish.
    pub fn flush(&self, timeout: Duration) -> bool {
        let (tx, rx) = mpsc::channel();
        self.send(Op::Flush(tx));
        rx.recv_timeout(timeout).is_ok()
    }
}

struct Worker {
    paths: StorePaths,
    failures: async_channel::Sender<WriteFailure>,
    /// Sessions whose file was checked (and its last line terminated) in this run.
    opened: HashSet<SessionId>,
    failed: HashSet<SessionId>,
    prepared: bool,
}

impl Worker {
    fn new(paths: StorePaths, failures: async_channel::Sender<WriteFailure>) -> Self {
        Self {
            paths,
            failures,
            opened: HashSet::new(),
            failed: HashSet::new(),
            prepared: false,
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Op>) {
        while let Ok(op) = rx.recv() {
            match op {
                Op::Append {
                    header,
                    lines,
                    sync,
                } => self.append(&header, &lines, sync),
                Op::Delete(id) => {
                    self.opened.remove(&id);
                    self.failed.remove(&id);
                    let result = remove(&self.paths.session_file(id)).and_then(|_| self.sync_dir());
                    self.report(None, result);
                }
                Op::DeleteAll => {
                    self.opened.clear();
                    self.failed.clear();
                    let result = self.delete_all();
                    self.report(None, result);
                }
                Op::State(json) => {
                    let result = self.write_state(&json);
                    self.report(None, result);
                }
                Op::Flush(done) => {
                    done.send(()).ok();
                }
                Op::Barrier { session, done } => {
                    let result = self.barrier(session);
                    done.send_blocking(result).ok();
                }
            }
        }
    }

    fn report(&self, session: Option<SessionId>, result: io::Result<()>) {
        if let Err(error) = result {
            let message = error.to_string();
            self.failures
                .send_blocking(WriteFailure { session, message })
                .ok();
        }
    }

    fn prepare(&mut self) -> io::Result<()> {
        if !self.prepared {
            self.paths.prepare()?;
            self.prepared = true;
        }
        Ok(())
    }

    fn append(&mut self, header: &SessionHeader, lines: &[String], sync: bool) {
        if self.failed.contains(&header.id) {
            return;
        }
        let result = self
            .prepare()
            .and_then(|_| self.write_lines(header, lines, sync));
        if result.is_err() {
            self.failed.insert(header.id);
            self.report(Some(header.id), result);
        }
    }

    fn write_lines(
        &mut self,
        header: &SessionHeader,
        lines: &[String],
        sync: bool,
    ) -> io::Result<()> {
        let path = self.paths.session_file(header.id);
        let mut out = String::new();
        let mut created = false;
        if self.opened.insert(header.id) {
            match fs::metadata(&path) {
                Ok(meta) if meta.len() > 0 => {
                    same_session(&path, header)?;
                    if !ends_with_newline(&path)? {
                        out.push('\n');
                    }
                }
                Ok(_) | Err(_) => {
                    created = true;
                    out.push_str(&encode_header(header, None).to_string());
                    out.push('\n');
                }
            }
        }
        for line in lines {
            out.push_str(line);
            out.push('\n');
        }
        let mut file = open_private(&path, true)?;
        file.write_all(out.as_bytes())?;
        if sync || created {
            file.sync_data()?;
        }
        if created {
            // A new file is durable only once its directory entry is: a later barrier syncs
            // the file's data, not the directory.
            self.sync_dir()?;
        }
        Ok(())
    }

    /// Every earlier append is already written (operations run in order); this makes them
    /// durable. A session that failed, or has no file, is not durable.
    fn barrier(&mut self, session: SessionId) -> Result<(), String> {
        if self.failed.contains(&session) {
            return Err("this session's history can no longer be saved".into());
        }
        let file = fs::File::open(self.paths.session_file(session))
            .map_err(|e| format!("history file unavailable: {e}"))?;
        file.sync_data()
            .map_err(|e| format!("history could not be synchronized: {e}"))
    }

    fn write_state(&mut self, json: &str) -> io::Result<()> {
        self.prepare()?;
        let path = self.paths.state_file();
        let tmp = path.with_extension("tmp");
        remove(&tmp)?;
        let mut file = open_private(&tmp, true)?;
        file.write_all(json.as_bytes())?;
        file.sync_data()?;
        fs::rename(&tmp, &path)
    }

    fn delete_all(&mut self) -> io::Result<()> {
        match fs::read_dir(self.paths.sessions()) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|e| e == "jsonl") {
                        remove(&path)?;
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        remove(&self.paths.state_file())?;
        self.sync_dir()
    }

    /// Makes removals durable (the directory entry is what a deletion changes).
    fn sync_dir(&self) -> io::Result<()> {
        if cfg!(unix)
            && let Ok(dir) = fs::File::open(self.paths.sessions())
        {
            dir.sync_all().ok();
        }
        Ok(())
    }
}

/// Refuses to append to a file that is not this session (an id collision, or a file whose
/// header could not be read): its records would be mixed into someone else's history.
fn same_session(path: &std::path::Path, header: &SessionHeader) -> io::Result<()> {
    let mut first = String::new();
    io::BufRead::read_line(&mut io::BufReader::new(fs::File::open(path)?), &mut first)?;
    match crate::work::codec::decode(first.trim_end()) {
        crate::work::codec::Decoded::Header(found)
            if found.id == header.id && found.created_ms == header.created_ms =>
        {
            Ok(())
        }
        _ => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the history file for this session belongs to another session",
        )),
    }
}

fn ends_with_newline(path: &std::path::Path) -> io::Result<bool> {
    let mut file = fs::File::open(path)?;
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0u8; 1];
    file.read_exact(&mut last)?;
    Ok(last[0] == b'\n')
}

fn remove(path: &std::path::Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}
