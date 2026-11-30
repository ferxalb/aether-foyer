//! The output path: the VT engine's event listener and the PTY reader thread.

use super::*;

/// Receives what the VT engine wants to tell the host. Answers to terminal queries
/// (device attributes, cursor position, ...) go straight back into the PTY.
///
/// Events that carry no new information are not forwarded, so a program flooding the
/// terminal with them cannot grow the UI channel while the view is busy or hidden: a bell is
/// reported once until the next paint (see [`Core::take_dirty`]), and a title is reported only
/// when it changes.
#[derive(Clone)]
pub struct Proxy {
    pub(super) tx: Sender<Msg>,
    pub(super) writer: Writer,
    pub(super) bell: Arc<AtomicBool>,
    pub(super) title: Arc<Mutex<Option<String>>>,
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        let msg = match event {
            // Never blocks: this runs on the reader thread under the VT lock. If the child is
            // not reading its input the answer is dropped, which is what it asked for anyway.
            Event::PtyWrite(text) => {
                self.writer.send(text.as_bytes());
                return;
            }
            Event::Title(t) => {
                let mut last = lock(&self.title);
                if last.as_deref() == Some(t.as_str()) {
                    return;
                }
                *last = Some(t.clone());
                Msg::Title(Some(t))
            }
            Event::ResetTitle => {
                if lock(&self.title).take().is_none() {
                    return;
                }
                Msg::Title(None)
            }
            Event::Bell => {
                if self.bell.swap(true, Ordering::AcqRel) {
                    return;
                }
                Msg::Bell
            }
            Event::ClipboardStore(_, text) => Msg::ClipboardStore(text),
            Event::ColorRequest(i, f) => Msg::ColorRequest(i, f),
            Event::TextAreaSizeRequest(f) => Msg::SizeRequest(f),
            _ => return,
        };
        self.tx.send_blocking(msg).ok();
    }
}

pub(super) fn read_loop(
    mut reader: Box<dyn Read + Send>,
    term: Arc<Mutex<Term<Proxy>>>,
    tx: Sender<Msg>,
    dirty: Arc<AtomicBool>,
    metrics: Option<Arc<Mutex<metrics::Metrics>>>,
) {
    let mut parser: Processor = Processor::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                {
                    let mut term = lock(&term);
                    if let Some(metrics) = &metrics {
                        lock(metrics).output(n);
                    }
                    parser.advance(&mut *term, &buf[..n]);
                }
                if !dirty.swap(true, Ordering::AcqRel) && tx.send_blocking(Msg::Wakeup).is_err() {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // EIO is how a PTY reports that the child side closed.
            Err(_) => break,
        }
    }
}
