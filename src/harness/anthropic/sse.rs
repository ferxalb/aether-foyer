//! Server-sent events from arbitrary byte chunks.
//!
//! Chunks can end anywhere: inside a line, inside a UTF-8 sequence, between `\r` and `\n`.
//! Bytes are buffered until a line ends, and only complete lines are decoded, so a multi-byte
//! character split across chunks is never mangled. A line is bounded by [`MAX_LINE`]; an event
//! (all its `data` lines) by [`MAX_EVENT`]. Exceeding either is a protocol error, never an
//! unbounded allocation.
//!
//! Lines end with `\n` (a preceding `\r` is dropped). The bare-`\r` terminator the SSE
//! specification also allows is not used by the providers Foyer talks to and is not supported.

pub const MAX_LINE: usize = 1 << 20;
pub const MAX_EVENT: usize = 4 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseEvent {
    /// The `event:` field, if any.
    pub name: Option<String>,
    pub data: String,
}

#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    name: Option<String>,
    data: String,
    has_data: bool,
}

impl SseParser {
    /// Feeds one chunk and returns the events it completed.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, String> {
        let mut events = Vec::new();
        for part in chunk.split_inclusive(|b| *b == b'\n') {
            self.line.extend_from_slice(part);
            if self.line.len() > MAX_LINE {
                return Err(format!(
                    "an event-stream line is longer than {MAX_LINE} bytes"
                ));
            }
            if self.line.last() != Some(&b'\n') {
                continue;
            }
            let mut raw = std::mem::take(&mut self.line);
            raw.pop();
            if raw.last() == Some(&b'\r') {
                raw.pop();
            }
            let line = String::from_utf8(raw).map_err(|_| "the event stream is not UTF-8")?;
            if let Some(event) = self.line_done(&line)? {
                events.push(event);
            }
        }
        Ok(events)
    }

    /// Whether bytes of an unfinished line or event are buffered (the stream ended mid-event).
    #[cfg_attr(not(test), allow(dead_code))] // Used by tests only.
    pub fn pending(&self) -> bool {
        !self.line.is_empty() || self.has_data
    }

    fn line_done(&mut self, line: &str) -> Result<Option<SseEvent>, String> {
        if line.is_empty() {
            if !self.has_data {
                self.name = None;
                return Ok(None);
            }
            self.has_data = false;
            return Ok(Some(SseEvent {
                name: self.name.take(),
                data: std::mem::take(&mut self.data),
            }));
        }
        if line.starts_with(':') {
            return Ok(None); // A comment (keep-alive).
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => self.name = Some(value.to_string()),
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
                if self.data.len() > MAX_EVENT {
                    return Err(format!("an event is larger than {MAX_EVENT} bytes"));
                }
            }
            _ => {} // `id`, `retry` and unknown fields carry nothing Foyer uses.
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_at_once(input: &[u8]) -> Vec<SseEvent> {
        SseParser::default().push(input).unwrap()
    }

    fn byte_by_byte(input: &[u8]) -> Vec<SseEvent> {
        let mut p = SseParser::default();
        let events = input.iter().flat_map(|b| p.push(&[*b]).unwrap()).collect();
        assert!(!p.pending());
        events
    }

    #[test]
    fn events_are_the_same_however_the_bytes_are_split() {
        let input = "event: a\ndata: {\"t\":\"héllo — 🦀\"}\n\n: ping\r\n\r\nevent: b\r\ndata: x\r\ndata: y\r\n\r\ndata:z\n\n"
            .as_bytes();
        let want = vec![
            SseEvent {
                name: Some("a".into()),
                data: "{\"t\":\"héllo — 🦀\"}".into(),
            },
            SseEvent {
                name: Some("b".into()),
                data: "x\ny".into(),
            },
            SseEvent {
                name: None,
                data: "z".into(),
            },
        ];
        assert_eq!(all_at_once(input), want);
        assert_eq!(byte_by_byte(input), want);
        for cut in 1..input.len() {
            let mut p = SseParser::default();
            let mut got = p.push(&input[..cut]).unwrap();
            got.extend(p.push(&input[cut..]).unwrap());
            assert_eq!(got, want, "split at {cut}");
        }
    }

    #[test]
    fn an_unfinished_event_is_pending_and_invalid_bytes_are_errors() {
        let mut p = SseParser::default();
        assert!(p.push(b"data: half").unwrap().is_empty());
        assert!(p.pending());
        assert!(SseParser::default().push(b"data: \xff\n\n").is_err());
        let long = vec![b'a'; MAX_LINE + 1];
        assert!(SseParser::default().push(&long).is_err(), "bounded line");
    }
}
