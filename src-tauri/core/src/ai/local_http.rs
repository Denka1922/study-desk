//! A tiny HTTP client for the engine on this device (127.0.0.1). It exists because the answer can take many minutes
//! (a slow processor sends nothing until the whole answer is ready) and because a cancel must really close the
//! connection, so the engine stops working on it. One request per connection, `Connection: close`.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MAX_RESPONSE: usize = 64 * 1024 * 1024;
const TICK: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    Cancelled,
    Timeout,
    Network,
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Decodes a chunked body. None when it is not complete yet.
fn dechunk(mut raw: &[u8]) -> Option<Result<Vec<u8>, ()>> {
    let mut out = Vec::new();
    loop {
        let eol = find(raw, b"\r\n")?;
        let size_text = std::str::from_utf8(&raw[..eol]).ok().and_then(|s| s.split(';').next()).map(str::trim);
        let Some(size) = size_text.and_then(|s| usize::from_str_radix(s, 16).ok()) else { return Some(Err(())) };
        raw = &raw[eol + 2..];
        if size == 0 {
            return Some(Ok(out));
        }
        if raw.len() < size + 2 {
            return None;
        }
        out.extend_from_slice(&raw[..size]);
        raw = &raw[size + 2..];
    }
}

/// Some((status, body)) once the whole answer has arrived; None while more is needed (or Err when it cannot be read).
fn parse(buf: &[u8], eof: bool) -> Option<Result<(u16, Vec<u8>), ()>> {
    let head_end = find(buf, b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let status: Option<u16> = lines.next().and_then(|l| l.split(' ').nth(1)).and_then(|s| s.parse().ok());
    let Some(status) = status else { return Some(Err(())) };
    let header = |name: &str| lines.clone().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
    let body = &buf[head_end + 4..];
    if header("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
        return match dechunk(body) {
            Some(Ok(b)) => Some(Ok((status, b))),
            Some(Err(())) => Some(Err(())),
            None if eof => Some(Err(())),
            None => None,
        };
    }
    if let Some(len) = header("content-length").and_then(|v| v.parse::<usize>().ok()) {
        if body.len() >= len {
            return Some(Ok((status, body[..len].to_vec())));
        }
        return if eof { Some(Err(())) } else { None };
    }
    eof.then(|| Ok((status, body.to_vec())))
}

pub fn request(port: u16, method: &str, path: &str, headers: &[(&str, String)], body: Option<&[u8]>, cancel: &AtomicBool, timeout: Duration) -> Result<(u16, Vec<u8>), Fail> {
    request_with_connect(port, method, path, headers, body, cancel, timeout, Duration::from_secs(5))
}

/// Same, with its own limit for making the connection. A program on this device accepts at once, but on Windows a connection
/// to a port nobody listens on is refused only after about two seconds, so a quick "is anybody there?" check sets a short one.
#[allow(clippy::too_many_arguments)]
pub fn request_with_connect(port: u16, method: &str, path: &str, headers: &[(&str, String)], body: Option<&[u8]>, cancel: &AtomicBool, timeout: Duration, connect: Duration) -> Result<(u16, Vec<u8>), Fail> {
    let deadline = Instant::now() + timeout;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, connect).map_err(|_| Fail::Network)?;
    let _ = s.set_read_timeout(Some(TICK));
    let _ = s.set_write_timeout(Some(Duration::from_secs(30)));
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        head.push_str(&format!("Content-Length: {}\r\n", b.len())); // a plain length, never chunked
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).map_err(|_| Fail::Network)?;
    if let Some(b) = body {
        s.write_all(b).map_err(|_| Fail::Network)?;
    }
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Fail::Cancelled); // dropping the socket tells the engine to stop
        }
        if Instant::now() >= deadline {
            return Err(Fail::Timeout);
        }
        let mut eof = false;
        match s.read(&mut chunk) {
            Ok(0) => eof = true,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > MAX_RESPONSE {
                    return Err(Fail::Network);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(_) => return Err(Fail::Network),
        }
        match parse(&buf, eof) {
            Some(Ok(r)) => return Ok(r),
            Some(Err(())) => return Err(Fail::Network),
            None if eof => return Err(Fail::Network),
            None => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    /// One-shot server: reads a request (returning head+body text through the join handle), waits `delay_ms`, then writes `reply` raw.
    pub fn serve_once(reply: Vec<u8>, delay_ms: u64) -> (u16, JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut head = String::new();
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut body = vec![0u8; len];
            r.read_exact(&mut body).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            let _ = s.write_all(&reply);
            format!("{head}\n{}", String::from_utf8_lossy(&body))
        });
        (port, h)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::serve_once;
    use super::*;
    use std::sync::Arc;

    fn no_cancel() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn a_plain_length_answer_is_read_and_the_request_is_well_formed() {
        let (port, h) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello".to_vec(), 0);
        let r = request(port, "POST", "/x", &[("authorization", "Bearer t".into())], Some(b"{\"a\":1}"), &no_cancel(), Duration::from_secs(5)).unwrap();
        assert_eq!(r, (200, b"hello".to_vec()));
        let seen = h.join().unwrap();
        assert!(seen.starts_with("POST /x HTTP/1.1"));
        assert!(seen.contains("authorization: Bearer t") && seen.contains("Content-Length: 7"));
        assert!(seen.ends_with("{\"a\":1}"));
    }

    #[test]
    fn a_chunked_answer_is_decoded() {
        let (port, _h) = serve_once(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n4\r\ndefg\r\n0\r\n\r\n".to_vec(), 0);
        let r = request(port, "GET", "/", &[], None, &no_cancel(), Duration::from_secs(5)).unwrap();
        assert_eq!(r, (200, b"abcdefg".to_vec()));
    }

    #[test]
    fn an_answer_without_length_ends_when_the_server_closes() {
        let (port, _h) = serve_once(b"HTTP/1.1 503 Busy\r\n\r\nwait".to_vec(), 0);
        assert_eq!(request(port, "GET", "/", &[], None, &no_cancel(), Duration::from_secs(5)).unwrap(), (503, b"wait".to_vec()));
    }

    #[test]
    fn a_closed_port_is_a_network_failure() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        assert_eq!(request(port, "GET", "/", &[], None, &no_cancel(), Duration::from_secs(2)), Err(Fail::Network));
    }

    #[test]
    fn a_slow_answer_times_out() {
        let (port, _h) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec(), 1500);
        let t = Instant::now();
        assert_eq!(request(port, "GET", "/", &[], None, &no_cancel(), Duration::from_millis(400)), Err(Fail::Timeout));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn cancel_returns_quickly_while_the_engine_is_still_thinking() {
        let (port, _h) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec(), 2000);
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            c2.store(true, Ordering::SeqCst);
        });
        let t = Instant::now();
        assert_eq!(request(port, "GET", "/", &[], None, &cancel, Duration::from_secs(30)), Err(Fail::Cancelled));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn broken_chunks_and_garbage_are_network_failures() {
        let (port, _h) = serve_once(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nabc".to_vec(), 0);
        assert_eq!(request(port, "GET", "/", &[], None, &no_cancel(), Duration::from_secs(2)), Err(Fail::Network));
        let (port2, _h2) = serve_once(b"garbage\r\n\r\n".to_vec(), 0);
        assert_eq!(request(port2, "GET", "/", &[], None, &no_cancel(), Duration::from_secs(2)), Err(Fail::Network));
    }
}
