//! Bounded HTTPS transport for the manifest and the update archive (blocking; run it on a
//! background thread). Redirects are followed because release downloads redirect to a CDN;
//! nothing secret is ever sent, and plain HTTP is refused.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Archives larger than this are refused, whatever the server claims.
pub const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    Status(u16),
    Transport(String),
    TooLarge,
    Cancelled,
    Io(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Status(code) => write!(f, "the update server answered {code}"),
            FetchError::Transport(e) => write!(f, "could not reach the update server: {e}"),
            FetchError::TooLarge => f.write_str("the download is larger than allowed"),
            FetchError::Cancelled => f.write_str("the download was cancelled"),
            FetchError::Io(e) => write!(f, "could not store the download: {e}"),
        }
    }
}

impl std::error::Error for FetchError {}

pub struct Fetcher {
    agent: ureq::Agent,
}

impl Fetcher {
    pub fn new() -> Fetcher {
        Fetcher::with(true)
    }

    pub(crate) fn with(https_only: bool) -> Fetcher {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(30))
            .timeout_write(Duration::from_secs(30))
            .redirects(5)
            .https_only(https_only)
            // Tests talk to loopback servers and must not be routed through a proxy.
            .try_proxy_from_env(https_only)
            .build();
        Fetcher { agent }
    }

    /// GET a small text document, refusing more than `max` bytes.
    pub fn text(&self, url: &str, max: usize) -> Result<String, FetchError> {
        let response = self.get(url)?;
        if too_big(&response, max as u64) {
            return Err(FetchError::TooLarge);
        }
        let mut body = Vec::new();
        response
            .into_reader()
            .take(max as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|e| FetchError::Transport(e.to_string()))?;
        if body.len() > max {
            return Err(FetchError::TooLarge);
        }
        String::from_utf8(body).map_err(|_| FetchError::Transport("response is not UTF-8".into()))
    }

    /// GET `url` into `dest`, reporting `(received, total)` after each chunk. A partial file is
    /// removed on any failure. Returns the number of bytes written.
    pub fn file(
        &self,
        url: &str,
        dest: &Path,
        max: u64,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<u64, FetchError> {
        let response = self.get(url)?;
        if too_big(&response, max) {
            return Err(FetchError::TooLarge);
        }
        let total = length(&response);
        let mut file = std::fs::File::create(dest).map_err(|e| FetchError::Io(e.to_string()))?;
        let result = copy(response.into_reader(), &mut file, max, total, cancel, progress);
        drop(file);
        if result.is_err() {
            let _ = std::fs::remove_file(dest);
        }
        result
    }

    fn get(&self, url: &str) -> Result<ureq::Response, FetchError> {
        match self.agent.get(url).call() {
            Ok(response) => Ok(response),
            Err(ureq::Error::Status(code, _)) => Err(FetchError::Status(code)),
            Err(ureq::Error::Transport(t)) => Err(FetchError::Transport(t.to_string())),
        }
    }
}

fn length(response: &ureq::Response) -> Option<u64> {
    response.header("Content-Length").and_then(|v| v.trim().parse().ok())
}

fn too_big(response: &ureq::Response, max: u64) -> bool {
    length(response).is_some_and(|n| n > max)
}

fn copy(
    mut from: impl Read,
    to: &mut impl Write,
    max: u64,
    total: Option<u64>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<u64, FetchError> {
    let mut buf = [0u8; 64 * 1024];
    let mut received = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(FetchError::Cancelled);
        }
        let n = from.read(&mut buf).map_err(|e| FetchError::Transport(e.to_string()))?;
        if n == 0 {
            break;
        }
        received += n as u64;
        if received > max {
            return Err(FetchError::TooLarge);
        }
        to.write_all(&buf[..n]).map_err(|e| FetchError::Io(e.to_string()))?;
        progress(received, total);
    }
    to.flush().map_err(|e| FetchError::Io(e.to_string()))?;
    // A body shorter than it promised was cut off; the signature check would fail anyway.
    if total.is_some_and(|t| received != t) {
        return Err(FetchError::Transport("the download ended early".into()));
    }
    Ok(received)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Serves `response` once on loopback and returns the URL.
    pub(crate) fn serve(response: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut seen = Vec::new();
                let mut byte = [0u8; 1];
                while !seen.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                    seen.push(byte[0]);
                }
                let _ = stream.write_all(&response);
            }
        });
        url
    }

    pub(crate) fn ok(body: &[u8], with_length: bool) -> Vec<u8> {
        let mut out = b"HTTP/1.1 200 OK\r\nConnection: close\r\n".to_vec();
        if with_length {
            out.extend(format!("Content-Length: {}\r\n", body.len()).as_bytes());
        }
        out.extend(b"\r\n");
        out.extend(body);
        out
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("foyer-fetch-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn plain_http_is_refused_by_default() {
        let url = serve(ok(b"hi", true));
        assert!(matches!(Fetcher::new().text(&url, 100), Err(FetchError::Transport(_))));
    }

    #[test]
    fn reads_text_and_reports_status_and_size_limits() {
        let fetcher = Fetcher::with(false);
        assert_eq!(fetcher.text(&serve(ok(b"hello", true)), 100).unwrap(), "hello");
        let missing = serve(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec());
        assert_eq!(fetcher.text(&missing, 100), Err(FetchError::Status(404)));
        assert_eq!(fetcher.text(&serve(ok(b"0123456789", true)), 5), Err(FetchError::TooLarge));
        assert_eq!(fetcher.text(&serve(ok(b"0123456789", false)), 5), Err(FetchError::TooLarge));
    }

    #[test]
    fn downloads_a_file_with_progress() {
        let dir = temp("ok");
        let dest = dir.join("a.tar.gz");
        let body = vec![7u8; 200_000];
        let mut last = (0, None);
        let n = Fetcher::with(false)
            .file(&serve(ok(&body, true)), &dest, 1 << 20, &AtomicBool::new(false), &mut |r, t| last = (r, t))
            .unwrap();
        assert_eq!((n, last), (200_000, (200_000, Some(200_000))));
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn oversized_cancelled_and_truncated_downloads_leave_no_file() {
        let dir = temp("bad");
        let dest = dir.join("a.tar.gz");
        let fetcher = Fetcher::with(false);
        let idle = AtomicBool::new(false);
        let body = vec![1u8; 100_000];
        let r = fetcher.file(&serve(ok(&body, false)), &dest, 50_000, &idle, &mut |_, _| {});
        assert_eq!(r, Err(FetchError::TooLarge));
        assert!(!dest.exists());
        let r = fetcher.file(&serve(ok(&body, true)), &dest, 1 << 20, &AtomicBool::new(true), &mut |_, _| {});
        assert_eq!(r, Err(FetchError::Cancelled));
        assert!(!dest.exists());
        let mut cut = ok(&body, true);
        cut.truncate(cut.len() - 10);
        let r = fetcher.file(&serve(cut), &dest, 1 << 20, &idle, &mut |_, _| {});
        assert!(r.is_err());
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
