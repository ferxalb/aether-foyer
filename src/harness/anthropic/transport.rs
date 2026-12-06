//! HTTP for the Messages API: one blocking request on a reader thread, whose bytes reach the
//! agent loop through a bounded channel. The loop wakes every [`POLL`] to notice a cancel, so
//! stopping never waits for the network. A reader checks Stop between reads; an in-flight
//! blocking operation can outlive the caller until it returns or the transport times out.
//!
//! Retries: only a transient failure that happened *before any output* is retried, at most
//! `max_retries` times, after the provider's `retry-after` (when it asks for no more than
//! [`MAX_WAIT`]) or an exponential backoff. A failure after output is reported as partial and
//! never repeated.

use std::io::Read;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use super::assemble::Assembler;
use super::errors;
use super::request::{AnthropicConfig, body, has_edit, headers};
use super::sse::SseParser;
use crate::harness::provider::{
    Cancel, ErrorKind, ModelRequest, Provider, ProviderError, StreamEvent,
};

const POLL: Duration = Duration::from_millis(50);
const MAX_WAIT: Duration = Duration::from_secs(60);
const CHUNK: usize = 16 * 1024;
const QUEUE: usize = 64;
const ERROR_BODY: u64 = 64 * 1024;

enum Msg {
    Chunk(Vec<u8>),
    End,
    Failed(ProviderError),
}

pub struct Anthropic {
    config: AnthropicConfig,
    agent: ureq::Agent,
    readers: Arc<()>,
}

impl Anthropic {
    pub fn new(config: AnthropicConfig) -> Self {
        let mut builder = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout_read(config.stall)
            .timeout_write(Duration::from_secs(60))
            // The key travels in a header: never follow a redirect to another host.
            .redirects(0);
        if !config.is_loopback() {
            builder = builder.https_only(true).try_proxy_from_env(true);
        }
        Self {
            agent: builder.build(),
            config,
            readers: Arc::new(()),
        }
    }

    /// Reader workers that have not yet released their request and response.
    pub(crate) fn active_readers(&self) -> usize {
        Arc::strong_count(&self.readers) - 1
    }

    fn attempt(
        &self,
        url: &str,
        payload: &str,
        cancel: &Cancel,
        out: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), ProviderError> {
        let (tx, rx) = sync_channel(QUEUE);
        let mut request = self.agent.post(url);
        for (name, value) in headers(&self.config, has_edit(payload)) {
            request = request.set(name, &value);
        }
        let payload = payload.to_string();
        if cancel.stop().is_some() {
            return Err(cancel.provider_error(false));
        }
        let readers = self.readers.clone();
        let stop = cancel.clone();
        std::thread::spawn(move || {
            read(request, payload, tx, &stop);
            drop(readers);
        });
        pump(&rx, cancel, out)
    }
}

impl Provider for Anthropic {
    fn name(&self) -> &'static str {
        "anthropic"
    }

    fn accepts_images(&self) -> bool {
        true
    }

    fn endpoint(&self) -> String {
        self.config.url().map_or_else(
            |_| "anthropic:invalid".into(),
            |u| crate::harness::provider::origin(&u),
        )
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        let url = match self.config.url() {
            Ok(url) => url,
            Err(e) => {
                return out(StreamEvent::Failed(ProviderError::new(
                    ErrorKind::InvalidRequest,
                    e,
                )));
            }
        };
        let payload = body(request, &self.config).to_string();
        let mut attempt = 0;
        loop {
            let Err(error) = self.attempt(&url, &payload, cancel, out) else {
                return;
            };
            if cancel.stop().is_some() {
                return out(StreamEvent::Failed(cancel.provider_error(error.partial)));
            }
            let wait = error
                .retry_after
                .unwrap_or(Duration::from_secs(1 << attempt.min(5)));
            let retry = !error.partial
                && error.kind.transient()
                && attempt < self.config.max_retries
                && wait <= MAX_WAIT;
            if !retry {
                return out(StreamEvent::Failed(error));
            }
            attempt += 1;
            out(StreamEvent::Retrying {
                attempt,
                after: wait,
                reason: error.message.clone(),
            });
            if cancel.sleep(wait) {
                return out(StreamEvent::Failed(cancel.provider_error(false)));
            }
        }
    }
}

/// Feeds received bytes through the parser and assembler. `Ok` once `Completed` was reported.
fn pump(
    rx: &Receiver<Msg>,
    cancel: &Cancel,
    out: &mut dyn FnMut(StreamEvent),
) -> Result<(), ProviderError> {
    let mut parser = SseParser::default();
    let mut assembler = Assembler::default();
    loop {
        if cancel.stop().is_some() {
            return fail(&assembler, cancel.provider_error(false));
        }
        let received = rx.recv_timeout(cancel.wait_at_most(POLL));
        if cancel.stop().is_some() {
            return fail(&assembler, cancel.provider_error(false));
        }
        let msg = match received {
            Ok(msg) => msg,
            Err(RecvTimeoutError::Timeout) => {
                out(StreamEvent::Idle);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => Msg::End,
        };
        match msg {
            Msg::Chunk(bytes) => {
                let events = parser
                    .push(&bytes)
                    .map_err(|e| ProviderError::new(ErrorKind::Protocol, e));
                for event in events.or_else(|e| fail(&assembler, e))? {
                    if cancel.stop().is_some() {
                        return fail(&assembler, cancel.provider_error(false));
                    }
                    for reported in assembler.take(&event).or_else(|e| fail(&assembler, e))? {
                        if cancel.stop().is_some() {
                            return fail(&assembler, cancel.provider_error(false));
                        }
                        let done = matches!(reported, StreamEvent::Completed(_));
                        out(reported);
                        if done {
                            return Ok(());
                        }
                    }
                }
            }
            Msg::End => {
                let e = ProviderError::new(
                    ErrorKind::Network,
                    "The connection closed before the response was complete.",
                );
                return fail(&assembler, e);
            }
            Msg::Failed(e) => return fail(&assembler, e),
        }
    }
}

fn fail<T>(assembler: &Assembler, mut e: ProviderError) -> Result<T, ProviderError> {
    e.partial |= assembler.reported;
    Err(e)
}

/// The reader thread: sends the request and forwards the response body.
fn read(request: ureq::Request, payload: String, tx: SyncSender<Msg>, cancel: &Cancel) {
    if cancel.stop().is_some() {
        return;
    }
    let request = match cancel.remaining() {
        Some(remaining) if remaining.is_zero() => return,
        Some(remaining) => request.timeout(remaining),
        None => request,
    };
    if cancel.stop().is_some() {
        return;
    }
    let response = match request.send_string(&payload) {
        Ok(response) => response,
        Err(ureq::Error::Status(status, response)) => {
            if cancel.stop().is_some() {
                return;
            }
            let retry = errors::retry_after(response.header("retry-after"));
            let mut text = String::new();
            let _ = response
                .into_reader()
                .take(ERROR_BODY)
                .read_to_string(&mut text);
            let _ = tx.send(Msg::Failed(errors::from_body(Some(status), &text, retry)));
            return;
        }
        Err(ureq::Error::Transport(t)) => {
            let _ = tx.send(Msg::Failed(transport_error(&t.to_string())));
            return;
        }
    };
    let mut reader = response.into_reader();
    let mut buf = vec![0; CHUNK];
    while !cancel.stop().is_some() {
        match reader.read(&mut buf) {
            Ok(0) => return drop(tx.send(Msg::End)),
            Ok(n) => {
                if tx.send(Msg::Chunk(buf[..n].to_vec())).is_err() {
                    return; // The loop stopped listening (cancelled).
                }
            }
            Err(e) => return drop(tx.send(Msg::Failed(transport_error(&e.to_string())))),
        }
    }
}

fn transport_error(message: &str) -> ProviderError {
    let kind = if message.contains("timed out") || message.contains("Timeout") {
        ErrorKind::Stalled
    } else {
        ErrorKind::Network
    };
    ProviderError::new(kind, format!("Could not reach the provider: {message}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_or_deadline_does_not_deliver_a_tool_or_completion_already_buffered() {
        use crate::harness::anthropic::fixture::response;

        let bytes = response(
            "visible",
            &[("call", "read_file", r#"{"path":"file"}"#)],
            "tool_use",
        )
        .into_bytes();
        for expected in [ErrorKind::Cancelled, ErrorKind::Deadline]
            .into_iter()
            .cycle()
            .take(32)
        {
            let (tx, rx) = sync_channel(1);
            tx.send(Msg::Chunk(bytes.clone()))
                .unwrap_or_else(|_| panic!("receiver dropped"));
            let budget = Duration::from_secs(1);
            let cancel = Cancel::manual().with_budget(budget);
            let mut text = String::new();
            let error = pump(&rx, &cancel, &mut |event| match event {
                StreamEvent::Text { text: delta, .. } => {
                    text.push_str(&delta);
                    if expected == ErrorKind::Deadline {
                        cancel.advance(budget);
                    } else {
                        cancel.request();
                    }
                }
                other => panic!("unexpected event: {other:?}"),
            })
            .unwrap_err();
            assert!(!text.is_empty());
            assert_eq!(error.kind, expected);
            assert!(error.partial);
        }
    }
}
