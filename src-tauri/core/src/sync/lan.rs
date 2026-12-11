//! The PC side of "Same Wi-Fi" sync: one small HTTP door, `POST /v1/x`, whose bodies are sealed messages (see SYNC.md).
//! Anything that is not a correctly sealed message from a private address gets nothing useful back.
//! Port of desktop/sync/lan-server.js on plain std sockets: no web framework, so the program stays small and every
//! time limit is ours.

use super::private_addr::is_private_ip;
use crate::sync_crypto::{open, seal, Envelope, Keys};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_HEAD: usize = 16 * 1024;
const FAIL_LIMIT: usize = 20;
const WINDOW: Duration = Duration::from_secs(60);
const HEADERS_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_CONNECTIONS: usize = 32;

pub type GetKeys = Arc<dyn Fn() -> Option<Keys> + Send + Sync>;
/// Gets the decrypted request; returns the reply (or an error text that is never sent to the phone).
pub type OnMessage = Arc<dyn Fn(Value) -> Result<Value, String> + Send + Sync>;

#[derive(Clone)]
pub struct LanConfig {
    pub host: IpAddr,
    pub port_start: u16,
    pub port_end: u16,
    /// How long the app window may take to answer before the phone gets 503.
    pub answer_timeout: Duration,
}

impl Default for LanConfig {
    fn default() -> Self {
        LanConfig { host: IpAddr::V4(Ipv4Addr::UNSPECIFIED), port_start: 47821, port_end: 47830, answer_timeout: Duration::from_secs(15) }
    }
}

/// Recent failures of one address, and until when it is blocked.
type Record = (Vec<Instant>, Option<Instant>);

#[derive(Default)]
struct Fails(Mutex<HashMap<IpAddr, Record>>);

impl Fails {
    fn blocked(&self, ip: IpAddr) -> bool {
        let m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        m.get(&ip).and_then(|f| f.1).is_some_and(|until| until > Instant::now())
    }
    /// Returns true when this address is now blocked.
    fn note(&self, ip: IpAddr) -> bool {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let f = m.entry(ip).or_default();
        let t = Instant::now();
        f.0.retain(|x| t.duration_since(*x) < WINDOW);
        f.0.push(t);
        if f.0.len() > FAIL_LIMIT {
            f.1 = Some(t + WINDOW);
            f.0.clear();
        }
        f.1.is_some_and(|u| u > t)
    }
}

struct Shared {
    get_keys: GetKeys,
    on_message: OnMessage,
    cfg: LanConfig,
    fails: Fails,
    active: AtomicUsize,
}

pub struct LanServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl LanServer {
    /// Tries the ports `port_start..=port_end` and keeps the first free one.
    pub fn start(cfg: LanConfig, get_keys: GetKeys, on_message: OnMessage) -> Result<LanServer, String> {
        let mut listener = None;
        for p in cfg.port_start..=cfg.port_end {
            if let Ok(l) = TcpListener::bind(SocketAddr::new(cfg.host, p)) {
                listener = Some(l);
                break;
            }
        }
        let Some(listener) = listener else {
            return Err(format!("No free port for sync on this device (tried {}-{}).", cfg.port_start, cfg.port_end));
        };
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared { get_keys, on_message, cfg, fails: Fails::default(), active: AtomicUsize::new(0) });
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("sync-lan".into())
            .spawn(move || {
                // A blocking accept: the thread sleeps until a phone calls, so an idle door costs nothing.
                for conn in listener.incoming() {
                    if stop2.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = conn else { continue };
                    if shared.active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                        shared.active.fetch_sub(1, Ordering::SeqCst);
                        let _ = respond(stream, 503, "");
                        continue;
                    }
                    let sh = shared.clone();
                    let spawned = std::thread::Builder::new().name("sync-lan-conn".into()).spawn(move || {
                        handle(&sh, stream);
                        sh.active.fetch_sub(1, Ordering::SeqCst);
                    });
                    if spawned.is_err() {
                        shared.active.fetch_sub(1, Ordering::SeqCst);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(LanServer { addr, stop, thread: Some(thread) })
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // wake the blocking accept so the thread can end
        let wake = if self.addr.ip().is_unspecified() { SocketAddr::new(Ipv4Addr::LOCALHOST.into(), self.addr.port()) } else { self.addr };
        let _ = TcpStream::connect_timeout(&wake, Duration::from_secs(1));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for LanServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

fn respond(mut s: TcpStream, status: u16, body: &str) -> std::io::Result<()> {
    let ct = if body.is_empty() { "" } else { "content-type: application/json\r\n" };
    let head = format!("HTTP/1.1 {status} {}\r\ncache-control: no-store\r\ncontent-length: {}\r\n{ct}connection: close\r\n\r\n", reason(status), body.len());
    s.write_all(head.as_bytes())?;
    s.write_all(body.as_bytes())?;
    s.flush()?;
    let _ = s.shutdown(std::net::Shutdown::Both);
    Ok(())
}

/// Reads and throws away what the client already sent, briefly. If a server closes a connection that still has unread
/// data, the system answers with a reset that can wipe out the reply, and the phone would see "connection lost"
/// instead of 404/429/413.
fn drain(s: &mut TcpStream) {
    let end = Instant::now() + Duration::from_secs(1);
    let mut buf = [0u8; 8192];
    let mut total = 0usize;
    let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
    while total < 512 * 1024 && Instant::now() < end {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
}

/// An early "no": the request may not have been read to the end.
fn reject(mut s: TcpStream, status: u16) {
    drain(&mut s);
    let _ = respond(s, status, "");
}

struct Head {
    method: String,
    path: String,
    content_length: Option<usize>,
    chunked: bool,
}

fn parse_head(text: &str) -> Option<Head> {
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target, version) = (first.next()?, first.next()?, first.next()?);
    if !version.starts_with("HTTP/1.") || first.next().is_some() {
        return None;
    }
    let (mut content_length, mut chunked) = (None, false);
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { continue };
        match k.trim().to_ascii_lowercase().as_str() {
            "content-length" => content_length = Some(v.trim().parse::<usize>().ok()?),
            "transfer-encoding" => chunked = v.to_ascii_lowercase().contains("chunked"),
            _ => {}
        }
    }
    Some(Head { method: method.to_string(), path: target.split('?').next().unwrap_or("").to_string(), content_length, chunked })
}

/// Reads the head (up to the blank line) and any body bytes that came with it.
fn read_head(s: &mut TcpStream, deadline: Instant) -> Option<(String, Vec<u8>)> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = buf.split_off(pos + 4);
            buf.truncate(pos);
            return Some((String::from_utf8(buf).ok()?, rest));
        }
        if buf.len() > MAX_HEAD {
            return None;
        }
        let left = deadline.checked_duration_since(Instant::now())?;
        s.set_read_timeout(Some(left.max(Duration::from_millis(1)))).ok()?;
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

fn read_body(s: &mut TcpStream, mut body: Vec<u8>, len: usize, deadline: Instant) -> Option<Vec<u8>> {
    let mut chunk = vec![0u8; 64 * 1024];
    while body.len() < len {
        let left = deadline.checked_duration_since(Instant::now())?;
        s.set_read_timeout(Some(left.max(Duration::from_millis(1)))).ok()?;
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    body.truncate(len);
    Some(body)
}

fn handle(sh: &Shared, mut stream: TcpStream) {
    let Ok(peer) = stream.peer_addr() else { return };
    let ip = peer.ip();
    if !is_private_ip(ip) {
        return reject(stream, 403);
    }
    if sh.fails.blocked(ip) {
        return reject(stream, 429);
    }
    let started = Instant::now();
    let Some((head_text, rest)) = read_head(&mut stream, started + HEADERS_TIMEOUT) else {
        return reject(stream, 400);
    };
    let Some(head) = parse_head(&head_text) else {
        return reject(stream, 400);
    };
    if head.method != "POST" || head.path != "/v1/x" {
        return reject(stream, 404);
    }
    let len = head.content_length.unwrap_or(0);
    if len > MAX_BODY {
        return reject(stream, 413);
    }
    if head.chunked && head.content_length.is_none() {
        return reject(stream, 400); // the phone sends a length; chunked bodies are not accepted
    }
    let Some(body) = read_body(&mut stream, rest, len, started + REQUEST_TIMEOUT) else {
        let _ = respond(stream, 400, "");
        return;
    };
    let env: Envelope = match serde_json::from_slice::<Value>(&body) {
        Ok(v) if v.is_object() => match serde_json::from_value(v.clone()) {
            Ok(e) => e,
            // an object that is not an envelope is "malformed" for the framing, but unreadable for the crypto: same as Node (decrypt fails)
            Err(_) => Envelope { v: 0, i: String::new(), c: String::new() },
        },
        _ => {
            let _ = respond(stream, 400, "");
            return;
        }
    };
    let Some(keys) = (sh.get_keys)() else {
        let _ = respond(stream, 503, "");
        return;
    };
    let msg = match open(&keys, &env) {
        Ok(m) => m,
        Err(_) => {
            let blocked = sh.fails.note(ip);
            let _ = respond(stream, if blocked { 429 } else { 401 }, "");
            return;
        }
    };
    // the app window answers; give it a limited time
    let (tx, rx) = mpsc::channel();
    let on_message = sh.on_message.clone();
    let spawned = std::thread::Builder::new().name("sync-lan-answer".into()).spawn(move || {
        let _ = tx.send(on_message(msg));
    });
    if spawned.is_err() {
        let _ = respond(stream, 500, "");
        return;
    }
    match rx.recv_timeout(sh.cfg.answer_timeout) {
        Ok(Ok(reply)) => {
            let reply = if reply.is_null() { serde_json::json!({ "ok": true }) } else { reply };
            let sealed = seal(&keys, &reply);
            let _ = respond(stream, 200, &serde_json::to_string(&sealed).unwrap_or_default());
        }
        Ok(Err(_)) => {
            let _ = respond(stream, 500, "");
        }
        Err(_) => {
            let _ = respond(stream, 503, "");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_crypto::{derive_keys, seal as seal_msg};
    use serde_json::json;

    fn keys() -> Keys {
        derive_keys(&[9u8; 32]).unwrap()
    }

    fn start(on: impl Fn(Value) -> Result<Value, String> + Send + Sync + 'static, with_keys: bool, timeout_ms: u64) -> LanServer {
        let k = keys();
        let cfg = LanConfig { host: Ipv4Addr::LOCALHOST.into(), port_start: 0, port_end: 0, answer_timeout: Duration::from_millis(timeout_ms) };
        LanServer::start(cfg, Arc::new(move || with_keys.then(|| k.clone())), Arc::new(on)).unwrap()
    }

    /// A tiny HTTP client: returns (status, body).
    fn post(port: u16, method: &str, path: &str, body: &[u8]) -> (u16, String) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let head = format!("{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len());
        s.write_all(head.as_bytes()).unwrap();
        s.write_all(body).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        let text = String::from_utf8_lossy(&out).to_string();
        let status = text.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        (status, text.split("\r\n\r\n").nth(1).unwrap_or("").to_string())
    }

    fn sealed(msg: &Value) -> Vec<u8> {
        serde_json::to_vec(&seal_msg(&keys(), msg)).unwrap()
    }

    #[test]
    fn answers_a_sealed_message_with_a_sealed_reply() {
        let s = start(|m| Ok(json!({"ok": true, "echo": m["op"]})), true, 5000);
        let (code, body) = post(s.port(), "POST", "/v1/x", &sealed(&json!({"op": "peek", "t": 1, "from": "p"})));
        assert_eq!(code, 200);
        let reply = open(&keys(), &serde_json::from_str::<Envelope>(&body).unwrap()).unwrap();
        assert_eq!(reply, json!({"ok": true, "echo": "peek"}));
        s.stop();
    }

    #[test]
    fn a_null_reply_becomes_ok_true() {
        let s = start(|_| Ok(Value::Null), true, 5000);
        let (_, body) = post(s.port(), "POST", "/v1/x", &sealed(&json!({"op": "x"})));
        assert_eq!(open(&keys(), &serde_json::from_str(&body).unwrap()).unwrap(), json!({"ok": true}));
    }

    #[test]
    fn only_post_v1_x_exists_and_the_query_is_ignored() {
        let s = start(|_| Ok(json!({"ok": true})), true, 5000);
        for (m, p) in [("GET", "/v1/x"), ("POST", "/"), ("POST", "/v1/y"), ("PUT", "/v1/x"), ("OPTIONS", "/v1/x"), ("POST", "/v1/x/")] {
            assert_eq!(post(s.port(), m, p, b"{}"), (404, String::new()), "{m} {p}");
        }
        assert_eq!(post(s.port(), "POST", "/v1/x?a=1", &sealed(&json!({"op": "x"}))).0, 200);
    }

    #[test]
    fn framing_and_crypto_errors_use_the_documented_codes() {
        let s = start(|_| Ok(json!({"ok": true})), true, 5000);
        assert_eq!(post(s.port(), "POST", "/v1/x", b"not json").0, 400);
        assert_eq!(post(s.port(), "POST", "/v1/x", b"[1,2]").0, 400);
        assert_eq!(post(s.port(), "POST", "/v1/x", b"{\"a\":1}").0, 401); // an object that is no envelope fails to decrypt
        let other = derive_keys(&[1u8; 32]).unwrap();
        assert_eq!(post(s.port(), "POST", "/v1/x", &serde_json::to_vec(&seal_msg(&other, &json!({"op": "x"}))).unwrap()).0, 401);
        let mut tampered = serde_json::to_value(seal_msg(&keys(), &json!({"op": "x"}))).unwrap();
        tampered["c"] = json!("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        assert_eq!(post(s.port(), "POST", "/v1/x", &serde_json::to_vec(&tampered).unwrap()).0, 401);
    }

    #[test]
    fn no_pairing_gives_503_and_a_stuck_window_gives_503() {
        let none = start(|_| Ok(json!({})), false, 5000);
        assert_eq!(post(none.port(), "POST", "/v1/x", b"{}").0, 503);
        let slow = start(|_| { std::thread::sleep(Duration::from_millis(600)); Ok(json!({})) }, true, 100);
        assert_eq!(post(slow.port(), "POST", "/v1/x", &sealed(&json!({"op": "x"}))).0, 503);
    }

    #[test]
    fn a_failing_answer_is_500_and_never_leaks_its_text() {
        let s = start(|_| Err("secret path C:\\Users\\x".into()), true, 5000);
        assert_eq!(post(s.port(), "POST", "/v1/x", &sealed(&json!({"op": "x"}))), (500, String::new()));
    }

    #[test]
    fn too_big_is_413_before_the_body_is_read() {
        let s = start(|_| Ok(json!({})), true, 5000);
        let mut c = TcpStream::connect(("127.0.0.1", s.port())).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(format!("POST /v1/x HTTP/1.1\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1).as_bytes()).unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        assert!(out.starts_with("HTTP/1.1 413"), "{out}");
    }

    #[test]
    fn twenty_one_failures_block_the_address_for_a_minute() {
        let s = start(|_| Ok(json!({})), true, 5000);
        let mut codes = Vec::new();
        for _ in 0..22 {
            codes.push(post(s.port(), "POST", "/v1/x", b"{\"v\":1,\"i\":\"AAAA\",\"c\":\"AAAA\"}").0);
        }
        assert!(codes[..20].iter().all(|c| *c == 401), "{codes:?}");
        assert_eq!(codes[20], 429);
        assert_eq!(codes[21], 429);
        // even a correct message is refused while blocked
        assert_eq!(post(s.port(), "POST", "/v1/x", &sealed(&json!({"op": "x"}))).0, 429);
    }

    #[test]
    fn picks_the_next_free_port_and_reports_when_none() {
        let a = start(|_| Ok(json!({})), true, 1000);
        let busy = a.port();
        let cfg = |end| LanConfig { host: Ipv4Addr::LOCALHOST.into(), port_start: busy, port_end: end, answer_timeout: Duration::from_secs(1) };
        let k: GetKeys = Arc::new(|| None);
        let m: OnMessage = Arc::new(|_| Ok(json!({})));
        let err = LanServer::start(cfg(busy), k.clone(), m.clone()).err().unwrap();
        assert_eq!(err, format!("No free port for sync on this device (tried {busy}-{busy})."));
        let b = LanServer::start(cfg(busy.saturating_add(8)), k, m).unwrap();
        assert!(b.port() > busy);
    }

    #[test]
    fn stop_frees_the_port() {
        let s = start(|_| Ok(json!({})), true, 1000);
        let port = s.port();
        s.stop();
        assert!(TcpListener::bind(("127.0.0.1", port)).is_ok());
    }

    #[test]
    fn head_parser() {
        let h = parse_head("POST /v1/x?q=1 HTTP/1.1\r\nHost: a\r\nCONTENT-LENGTH: 12\r\nTransfer-Encoding: chunked").unwrap();
        assert_eq!((h.method.as_str(), h.path.as_str(), h.content_length, h.chunked), ("POST", "/v1/x", Some(12), true));
        assert!(parse_head("garbage").is_none());
        assert!(parse_head("POST /v1/x HTTP/2.0").is_none());
        assert!(parse_head("POST /v1/x HTTP/1.1 extra").is_none());
        assert!(parse_head("POST /v1/x HTTP/1.1\r\nContent-Length: abc").is_none());
    }
}
