//! HTTP for both APIs (Chat Completions and Responses): one blocking request on a reader
//! thread, whose bytes reach the agent loop through a bounded channel. The loop wakes every [`POLL`] to notice a cancel, so
//! stopping never waits for the network. A reader checks Stop between reads; an in-flight
//! blocking operation can outlive the caller until it returns or the transport times out.
//!
//! Retries follow the OpenAI SDKs (see [`super::retry`]): only a failure that happened
//! *before any output* is retried; a failure after output is reported as partial and never
//! repeated. A server that ignored `stream: true` and answered with one JSON document is read
//! as a complete response.

use std::io::Read;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use super::assemble::Assemble;
use super::config::{Api, OpenAiConfig};
use super::errors;
use super::request::{body, headers};
use super::responses;
use super::retry::{Hints, jitter, unix_now};
use super::{cache, chunks};
use crate::harness::anthropic::sse::SseParser;
use crate::harness::provider::{
    Cancel, ErrorKind, ModelRequest, Provider, ProviderError, StreamEvent,
};

const POLL: Duration = Duration::from_millis(50);
const CHUNK: usize = 16 * 1024;
const QUEUE: usize = 64;
const ERROR_BODY: u64 = 64 * 1024;
/// The largest complete (non-streamed) response accepted.
const WHOLE_BODY: u64 = 32 << 20;

enum Msg {
    Chunk(Vec<u8>),
    /// A complete JSON response instead of an event stream.
    Whole(String),
    End,
    Failed(Failure),
}

/// A failed attempt with what the response headers said about trying again.
pub struct Failure {
    pub error: ProviderError,
    pub hints: Hints,
}

impl Failure {
    fn new(error: ProviderError) -> Self {
        Self {
            error,
            hints: Hints::default(),
        }
    }
}

pub struct OpenAi {
    config: OpenAiConfig,
    agent: ureq::Agent,
    readers: Arc<()>,
}

impl OpenAi {
    pub fn new(config: OpenAiConfig) -> Self {
        let mut builder = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout_read(config.stall)
            .timeout_write(Duration::from_secs(60))
            // The key travels in a header: never follow a redirect to another host.
            .redirects(0);
        // A server on this computer (or on a LAN, by opt-in) is reached directly, never
        // through a proxy named in the environment.
        if config.base_url.trim().starts_with("https://") {
            builder = builder.https_only(true).try_proxy_from_env(true);
        }
        Self {
            agent: builder.build(),
            config,
            readers: Arc::new(()),
        }
    }

    /// Reader workers that have not yet released their request and response.
    #[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
    pub(crate) fn active_readers(&self) -> usize {
        Arc::strong_count(&self.readers) - 1
    }

    fn secret(&self) -> Option<String> {
        let key = self.config.key.as_ref()?;
        Some(String::from_utf8_lossy(key.expose_for_storage()).into_owned())
    }

    fn attempt(
        &self,
        url: &str,
        payload: &str,
        cancel: &Cancel,
        out: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), Failure> {
        let (tx, rx) = sync_channel(QUEUE);
        let mut request = self.agent.post(url);
        for (name, value) in headers(&self.config) {
            request = request.set(&name, &value);
        }
        if cancel.stop().is_some() {
            return Err(Failure::new(cancel.provider_error(false)));
        }
        let payload = payload.to_string();
        let readers = self.readers.clone();
        let stop = cancel.clone();
        let secret = self.secret();
        let reader_secret = secret.clone();
        std::thread::spawn(move || {
            read(request, payload, tx, &stop, reader_secret.as_deref());
            drop(readers);
        });
        let mut assembler: Box<dyn Assemble> = match self.config.api {
            Api::Chat => Box::new(chunks::Assembler::new(secret)),
            Api::Responses => Box::new(responses::events::Assembler::new(secret)),
        };
        pump(&rx, cancel, out, assembler.as_mut())
    }

    /// The request body for the API in use.
    fn payload(&self, request: &ModelRequest) -> serde_json::Value {
        match self.config.api {
            Api::Chat => body(request, &self.config),
            Api::Responses => responses::request::body(request, &self.config),
        }
    }
}

impl Provider for OpenAi {
    fn name(&self) -> &'static str {
        self.config.name()
    }

    fn accepts_images(&self) -> bool {
        true
    }

    fn endpoint(&self) -> String {
        self.config.request_url().map_or_else(
            |_| "openai:invalid".into(),
            |u| crate::harness::provider::origin(&u),
        )
    }

    fn stream(&self, request: &ModelRequest, cancel: &Cancel, out: &mut dyn FnMut(StreamEvent)) {
        let url = match self.config.request_url() {
            Ok(url) => url,
            Err(e) => {
                return out(StreamEvent::Failed(ProviderError::new(
                    ErrorKind::InvalidRequest,
                    e,
                )));
            }
        };
        let payload = self.payload(request);
        let developer_prefix =
            self.config.api == Api::Responses && payload["input"][0]["role"] == "developer";
        let payload = payload.to_string();
        let mut out = |mut event| {
            if developer_prefix && let StreamEvent::Completed(done) = &mut event {
                cache::mark_developer_prefix(&mut done.message);
            }
            out(event);
        };
        let mut retries = 0;
        loop {
            let failure = match self.attempt(&url, &payload, cancel, &mut out) {
                Ok(()) => return,
                Err(failure) => failure,
            };
            if cancel.stop().is_some() {
                return out(StreamEvent::Failed(
                    cancel.provider_error(failure.error.partial),
                ));
            }
            let plan = self
                .config
                .retry
                .plan(&failure.error, &failure.hints, retries, jitter());
            let Some(wait) = plan else {
                return out(StreamEvent::Failed(failure.error));
            };
            retries += 1;
            out(StreamEvent::Retrying {
                attempt: retries,
                after: wait,
                reason: failure.error.message.clone(),
            });
            if cancel.sleep(wait) {
                return out(StreamEvent::Failed(cancel.provider_error(false)));
            }
        }
    }
}

fn fail<T>(assembler: &dyn Assemble, mut error: ProviderError) -> Result<T, Failure> {
    error.partial |= assembler.reported();
    Err(Failure::new(error))
}

/// Reports `events` unless a stop arrived; `Ok(true)` once `Completed` was reported.
fn emit(
    events: Vec<StreamEvent>,
    cancel: &Cancel,
    assembler: &dyn Assemble,
    out: &mut dyn FnMut(StreamEvent),
) -> Result<bool, Failure> {
    for event in events {
        if cancel.stop().is_some() {
            return fail(assembler, cancel.provider_error(false));
        }
        let done = matches!(event, StreamEvent::Completed(_));
        out(event);
        if done {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Feeds received bytes through the parser and assembler. `Ok` once `Completed` was reported.
fn pump(
    rx: &Receiver<Msg>,
    cancel: &Cancel,
    out: &mut dyn FnMut(StreamEvent),
    assembler: &mut dyn Assemble,
) -> Result<(), Failure> {
    let mut parser = SseParser::default();
    loop {
        if cancel.stop().is_some() {
            return fail(&*assembler, cancel.provider_error(false));
        }
        let received = rx.recv_timeout(cancel.wait_at_most(POLL));
        if cancel.stop().is_some() {
            return fail(&*assembler, cancel.provider_error(false));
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
                let events = match parser.push(&bytes) {
                    Ok(events) => events,
                    Err(e) => return fail(&*assembler, ProviderError::new(ErrorKind::Protocol, e)),
                };
                for event in events {
                    let reported = match assembler.take(&event.data) {
                        Ok(reported) => reported,
                        Err(e) => return fail(&*assembler, e),
                    };
                    if emit(reported, cancel, &*assembler, out)? {
                        return Ok(());
                    }
                }
            }
            Msg::Whole(text) => {
                let result = assembler.take(&text).and_then(|mut events| {
                    events.extend(assembler.end_of_stream()?);
                    Ok(events)
                });
                return match result {
                    Ok(events) => emit(events, cancel, &*assembler, out).map(|_| ()),
                    Err(e) => fail(&*assembler, e),
                };
            }
            Msg::End => {
                return match assembler.end_of_stream() {
                    Ok(events) => emit(events, cancel, &*assembler, out).map(|_| ()),
                    Err(e) => fail(&*assembler, e),
                };
            }
            Msg::Failed(mut failure) => {
                failure.error.partial |= assembler.reported();
                return Err(failure);
            }
        }
    }
}

/// The reader thread: sends the request and forwards the response body.
fn read(
    request: ureq::Request,
    payload: String,
    tx: SyncSender<Msg>,
    cancel: &Cancel,
    secret: Option<&str>,
) {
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
            let hints = Hints::parse(
                response.header("retry-after-ms"),
                response.header("retry-after"),
                response.header("x-should-retry"),
                unix_now(),
            );
            let mut text = String::new();
            let _ = response
                .into_reader()
                .take(ERROR_BODY)
                .read_to_string(&mut text);
            let error = errors::from_body(Some(status), &text, secret);
            let error = errors::with_retry_after(error, hints.retry_after);
            let _ = tx.send(Msg::Failed(Failure { error, hints }));
            return;
        }
        Err(ureq::Error::Transport(t)) => {
            let message = errors::scrub(&t.to_string(), secret);
            let _ = tx.send(Msg::Failed(Failure::new(transport_error(&message))));
            return;
        }
    };
    let content_type = response.content_type().to_ascii_lowercase();
    let mut reader = response.into_reader();
    if content_type == "application/json" {
        let mut text = String::new();
        let sent = match reader
            .by_ref()
            .take(WHOLE_BODY + 1)
            .read_to_string(&mut text)
        {
            Ok(_) if text.len() as u64 > WHOLE_BODY => {
                let e = ProviderError::new(ErrorKind::Protocol, "the response is too large");
                Msg::Failed(Failure::new(e))
            }
            Ok(_) => Msg::Whole(text),
            Err(e) => Msg::Failed(Failure::new(transport_error(&e.to_string()))),
        };
        let _ = tx.send(sent);
        return;
    }
    let mut buf = vec![0; CHUNK];
    while cancel.stop().is_none() {
        match reader.read(&mut buf) {
            Ok(0) => return drop(tx.send(Msg::End)),
            Ok(n) => {
                if tx.send(Msg::Chunk(buf[..n].to_vec())).is_err() {
                    return; // The loop stopped listening (cancelled).
                }
            }
            Err(e) => {
                let message = errors::scrub(&e.to_string(), secret);
                return drop(tx.send(Msg::Failed(Failure::new(transport_error(&message)))));
            }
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
