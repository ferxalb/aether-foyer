//! The output path: the VT engine's event listener and the PTY reader thread.

use super::*;

/// Receives what the VT engine wants to tell the host. Answers to terminal queries
/// (device attributes, cursor position, ...) go straight back into the PTY.
///
/// Events that carry no new information are not forwarded, so a program flooding the
/// terminal with them cannot grow the UI channel while the view is busy or hidden: a bell is
/// reported once until the next paint (see [`Core::take_dirty`]); the mailbox keeps only
/// the latest title and clipboard request, with fixed payload and query limits.
#[derive(Clone)]
pub struct Proxy {
    pub(super) tx: EventSender,
    pub(super) writer: Writer,
    pub(super) bell: Arc<AtomicBool>,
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
            Event::Title(t) => Msg::Title(Some(t)),
            Event::ResetTitle => Msg::Title(None),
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
        self.tx.send(msg).ok();
    }
}

pub(super) fn read_loop(
    mut reader: Box<dyn Read + Send>,
    term: Arc<Mutex<Term<Proxy>>>,
    tx: EventSender,
    dirty: Arc<AtomicBool>,
    metrics: Option<Arc<Mutex<metrics::Metrics>>>,
) {
    let mut parser: Processor = Processor::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let sync_active = {
                    let mut term = lock(&term);
                    if let Some(metrics) = &metrics {
                        lock(metrics).output(n);
                    }
                    parser.advance(&mut *term, &buf[..n]);
                    match parser.sync_timeout().sync_timeout() {
                        Some(deadline) if std::time::Instant::now() >= deadline => {
                            parser.stop_sync(&mut *term);
                            false
                        }
                        Some(_) => true,
                        None => false,
                    }
                };
                if !sync_active
                    && !dirty.swap(true, Ordering::AcqRel)
                    && tx.send(Msg::Wakeup).is_err()
                {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // EIO is how a PTY reports that the child side closed.
            Err(_) => break,
        }
    }
}
