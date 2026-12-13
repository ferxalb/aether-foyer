//! A loopback HTTP server that answers with scripted, deliberately fragmented responses, for
//! testing the real adapter (HTTP, SSE parsing, assembly, retries, cancellation) without a
//! network or credentials. It listens on 127.0.0.1 only and records each request it receives.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// Body pieces, each written after its delay.
    pub chunks: Vec<(Duration, Vec<u8>)>,
}

impl Reply {
    /// A 200 event stream, written in pieces of `split` bytes (0: all at once).
    pub fn stream(body: &str, split: usize) -> Self {
        let bytes = body.as_bytes();
        let size = if split == 0 {
            bytes.len().max(1)
        } else {
            split
        };
        Self {
            status: 200,
            headers: vec![("content-type".into(), "text/event-stream".into())],
            chunks: bytes
                .chunks(size)
                .map(|c| (Duration::ZERO, c.to_vec()))
                .collect(),
        }
    }

    #[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
    pub fn error(status: u16, kind: &str, message: &str) -> Self {
        let body = json!({"type": "error", "error": {"type": kind, "message": message}});
        Self {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            chunks: vec![(Duration::ZERO, body.to_string().into_bytes())],
        }
    }

    #[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
pub struct Received {
    /// The request target, e.g. `/v1/messages`.
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

pub struct Server {
    pub endpoint: String,
    pub received: Arc<Mutex<Vec<Received>>>,
}

impl Server {
    /// Serves `replies` to consecutive connections, then stops accepting.
    pub fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let received = Arc::new(Mutex::new(Vec::new()));
        let log = received.clone();
        std::thread::spawn(move || {
            for reply in replies {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                serve(stream, &reply, &log);
            }
        });
        Self { endpoint, received }
    }

    pub fn requests(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }
}

fn serve(mut stream: TcpStream, reply: &Reply, log: &Mutex<Vec<Received>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut headers = Vec::new();
    let mut length = 0;
    let mut path = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let line = line.trim_end();
        if path.is_none() {
            // The request line: `POST /v1/messages HTTP/1.1`.
            path = Some(line.split(' ').nth(1).unwrap_or_default().to_string());
            continue;
        }
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let (name, value) = (name.trim().to_lowercase(), value.trim().to_string());
            if name == "content-length" {
                length = value.parse().unwrap_or(0);
            }
            headers.push((name, value));
        }
    }
    let mut body = vec![0; length];
    let _ = reader.read_exact(&mut body);
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let path = path.unwrap_or_default();
    log.lock().unwrap().push(Received {
        path,
        headers,
        body,
    });
    let mut head = format!("HTTP/1.1 {} Fixture\r\nconnection: close\r\n", reply.status);
    for (name, value) in &reply.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    for (delay, chunk) in &reply.chunks {
        std::thread::sleep(*delay);
        if stream
            .write_all(chunk)
            .and_then(|_| stream.flush())
            .is_err()
        {
            return;
        }
    }
}

/// One server-sent event.
pub fn event(name: &str, data: Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// A complete response: optional thinking, text, then tool calls `(id, name, input JSON)`.
pub fn response(text: &str, tools: &[(&str, &str, &str)], stop: &str) -> String {
    let mut s = event(
        "message_start",
        json!({"type": "message_start", "message": {"id": "msg_1", "role": "assistant",
            "content": [], "usage": {"input_tokens": 120, "cache_read_input_tokens": 100,
            "cache_creation_input_tokens": 0, "output_tokens": 1}}}),
    );
    s += &event("ping", json!({"type": "ping"}));
    s += &event(
        "content_block_start",
        json!({"type": "content_block_start", "index": 0,
        "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
    );
    s += &event(
        "content_block_delta",
        json!({"type": "content_block_delta", "index": 0,
        "delta": {"type": "signature_delta", "signature": "sig=="}}),
    );
    s += &event(
        "content_block_stop",
        json!({"type": "content_block_stop", "index": 0}),
    );
    let mut index = 1;
    if !text.is_empty() {
        s += &event(
            "content_block_start",
            json!({"type": "content_block_start", "index": 1,
            "content_block": {"type": "text", "text": ""}}),
        );
        let mid = text
            .char_indices()
            .nth(text.chars().count() / 2)
            .map_or(0, |(i, _)| i);
        for part in [&text[..mid], &text[mid..]] {
            s += &event(
                "content_block_delta",
                json!({"type": "content_block_delta",
                "index": 1, "delta": {"type": "text_delta", "text": part}}),
            );
        }
        s += &event(
            "content_block_stop",
            json!({"type": "content_block_stop", "index": 1}),
        );
        index = 2;
    }
    for (id, name, input) in tools {
        s += &event(
            "content_block_start",
            json!({"type": "content_block_start",
            "index": index, "content_block": {"type": "tool_use", "id": id, "name": name,
            "input": {}}}),
        );
        let mid = input.len() / 2;
        for part in [&input[..mid], &input[mid..]] {
            s += &event(
                "content_block_delta",
                json!({"type": "content_block_delta",
                "index": index, "delta": {"type": "input_json_delta", "partial_json": part}}),
            );
        }
        s += &event(
            "content_block_stop",
            json!({"type": "content_block_stop", "index": index}),
        );
        index += 1;
    }
    s += &event(
        "message_delta",
        json!({"type": "message_delta",
        "delta": {"stop_reason": stop, "stop_sequence": null}, "usage": {"output_tokens": 42}}),
    );
    s + &event("message_stop", json!({"type": "message_stop"}))
}
