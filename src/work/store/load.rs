//! Restoring sessions: read each file, replay its records through the reducer, and record an
//! interruption for commands that never ended. Reading is all this does; the recovery records
//! are left unsaved for the caller to append. Runs off the UI thread.

use std::fs;
use std::path::PathBuf;

use super::{MAX_LINE_BYTES, State, StorePaths};
use crate::work::codec::{Decoded, decode};
use crate::work::event::Interruption;
use crate::work::ids::SessionId;
use crate::work::session::WorkSession;

#[derive(Default)]
pub struct Loaded {
    /// Restored sessions, oldest first. Each one's unsaved records are recovery records.
    pub sessions: Vec<WorkSession>,
    /// Files in `sessions/` that are not a readable session. They are left untouched.
    pub unreadable: Vec<PathBuf>,
    pub state: State,
    /// Commands that were running when the log ended, now recorded as interrupted.
    pub recovered: usize,
    /// Readable sessions written before secrets were masked (left unchanged).
    pub unmasked: usize,
}

/// Loads every stored session. `now_ms` stamps the recovery records.
pub fn load(paths: &StorePaths, now_ms: u64) -> Loaded {
    let mut loaded = Loaded {
        state: fs::read_to_string(paths.state_file())
            .map(|text| State::decode(&text))
            .unwrap_or_default(),
        ..Loaded::default()
    };
    let Ok(entries) = fs::read_dir(paths.sessions()) else {
        return loaded;
    };
    for path in entries.flatten().map(|e| e.path()) {
        let Some(id) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".jsonl"))
            .and_then(SessionId::parse)
        else {
            continue;
        };
        let bytes = fs::read(&path).ok();
        let unmasked = bytes.as_deref().is_some_and(super::scan::holds_unmasked);
        match bytes.and_then(|bytes| restore(id, &bytes)) {
            Some(mut session) => {
                loaded.unmasked += unmasked as usize;
                let before = session.running_steps().count();
                session.mark_saved();
                session.interrupt_running(now_ms, Interruption::Unobserved);
                loaded.recovered += before;
                loaded.sessions.push(session);
            }
            None => loaded.unreadable.push(path),
        }
    }
    loaded.sessions.sort_by_key(|s| (s.created_ms, s.id));
    loaded
}

/// Rebuilds one session from its file, or `None` if it has no valid header for `id`.
pub(super) fn restore(id: SessionId, bytes: &[u8]) -> Option<WorkSession> {
    let text = String::from_utf8_lossy(bytes);
    let complete = text.ends_with('\n');
    let mut lines = text.split('\n').filter(|l| !l.trim().is_empty()).peekable();
    let header = match decode(lines.next()?) {
        Decoded::Header(header) if header.id == id => header,
        _ => return None,
    };
    let mut session = WorkSession::new(header.id, header.project, header.created_ms);
    while let Some(line) = lines.next() {
        let last = lines.peek().is_none();
        let decoded = if line.len() > MAX_LINE_BYTES {
            None
        } else {
            match decode(line) {
                Decoded::Event { at, event } => Some((at, event)),
                _ => None,
            }
        };
        match decoded {
            Some((at, event)) => {
                if session.replay(at, event).is_err() {
                    session.skipped.rejected += 1;
                }
            }
            None if last && !complete => session.skipped.incomplete = true,
            None => session.skipped.unsupported += 1,
        }
    }
    Some(session)
}
