//! Fixed-size metadata mailbox. Producers never wait for channel capacity or UI work.
//! Output bytes stay in the VT grid, not in this mailbox. Superseded metadata is replaced.
use super::*;
use std::collections::VecDeque;

pub const MAX_CLIPBOARD_BYTES: usize = 1 << 20;
const MAX_TITLE_BYTES: usize = 4096;
// Leave room for normal full-palette discovery (256 colors plus default colors/size).
const MAX_QUERIES: usize = 1024;

#[derive(Default)]
struct Pending {
    wakeup: bool,
    bell: bool,
    title: Option<Option<String>>,
    last_title: Option<Option<String>>,
    clipboard: Option<String>,
    queries: VecDeque<Msg>,
    exit: Option<Exit>,
    next: usize,
}

impl Pending {
    fn push(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Wakeup => self.wakeup = true,
            Msg::Bell => self.bell = true,
            Msg::Exited(e) => self.exit = Some(e),
            Msg::Title(mut title) => {
                if let Some(t) = &mut title {
                    let mut end = t.len().min(MAX_TITLE_BYTES);
                    while !t.is_char_boundary(end) {
                        end -= 1;
                    }
                    if t.len() > end || t.capacity() > MAX_TITLE_BYTES {
                        *t = t[..end].to_owned();
                    }
                }
                if self.last_title.as_ref() == Some(&title) {
                    return false;
                }
                self.last_title = Some(title.clone());
                self.title = Some(title);
            }
            Msg::ClipboardStore(text) => {
                if text.len() > MAX_CLIPBOARD_BYTES {
                    return false;
                }
                self.clipboard = Some(text);
            }
            // Query replies are best effort under overload, just like a full PTY input queue.
            query => {
                if self.queries.len() >= MAX_QUERIES {
                    return false;
                }
                self.queries.push_back(query);
            }
        }
        true
    }

    fn pop(&mut self) -> Option<Msg> {
        if let Some(e) = self.exit.take() {
            return Some(Msg::Exited(e));
        }
        // Rotate slots so continuous queries/titles cannot starve other metadata.
        for offset in 0..5 {
            let slot = (self.next + offset) % 5;
            let msg = match slot {
                0 if std::mem::take(&mut self.wakeup) => Some(Msg::Wakeup),
                1 => self.title.take().map(Msg::Title),
                2 => self.clipboard.take().map(Msg::ClipboardStore),
                3 if std::mem::take(&mut self.bell) => Some(Msg::Bell),
                4 => self.queries.pop_front(),
                _ => None,
            };
            if msg.is_some() {
                self.next = (slot + 1) % 5;
                return msg;
            }
        }
        None
    }
}

#[derive(Clone)]
pub(super) struct EventSender {
    pending: Arc<Mutex<Pending>>,
    signal: async_channel::Sender<()>,
}

pub struct EventReceiver {
    pending: Arc<Mutex<Pending>>,
    signal: async_channel::Receiver<()>,
}

pub(super) fn channel() -> (EventSender, EventReceiver) {
    let pending = Arc::new(Mutex::new(Pending::default()));
    let (tx, rx) = async_channel::bounded(1);
    (
        EventSender {
            pending: pending.clone(),
            signal: tx,
        },
        EventReceiver {
            pending,
            signal: rx,
        },
    )
}

impl EventSender {
    pub fn send(&self, msg: Msg) -> Result<(), ()> {
        if self.signal.is_closed() {
            return Err(());
        }
        if !lock(&self.pending).push(msg) {
            return Ok(());
        }
        // Full means a wakeup is already outstanding. No send_blocking under the VT lock.
        match self.signal.try_send(()) {
            Err(async_channel::TrySendError::Closed(_)) => Err(()),
            _ => Ok(()),
        }
    }
}

impl EventReceiver {
    pub fn try_recv(&self) -> Result<Msg, async_channel::TryRecvError> {
        loop {
            if let Some(msg) = lock(&self.pending).pop() {
                return Ok(msg);
            }
            self.signal.try_recv()?;
        }
    }

    pub async fn recv(&self) -> Result<Msg, async_channel::RecvError> {
        loop {
            if let Ok(msg) = self.try_recv() {
                return Ok(msg);
            }
            self.signal.recv().await?;
        }
    }

    #[allow(dead_code)] // Used by the GPUI-free benchmark.
    pub fn recv_blocking(&self) -> Result<Msg, async_channel::RecvError> {
        loop {
            if let Ok(msg) = self.try_recv() {
                return Ok(msg);
            }
            self.signal.recv_blocking()?;
        }
    }
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
