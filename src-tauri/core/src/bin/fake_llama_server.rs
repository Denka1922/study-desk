//! A stand-in for llama-server, used only by the tests of the engine code. It reads `fake.cfg` (key=value lines) from
//! the folder it runs in, so tests can run side by side without sharing environment variables.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

fn cfg(key: &str) -> Option<String> {
    let text = std::fs::read_to_string("fake.cfg").ok()?;
    text.lines().find_map(|l| l.strip_prefix(&format!("{key}=")).map(str::to_string))
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(out) = cfg("args_out") {
        let _ = std::fs::write(out, args.join("\n"));
    }
    let port: u16 = arg(&args, "--port").and_then(|p| p.parse().ok()).unwrap_or(0);
    let key = arg(&args, "--api-key").unwrap_or_default();
    if let Some(marker) = cfg("fail_first") {
        if !std::path::Path::new(&marker).exists() {
            let _ = std::fs::write(&marker, "x");
            eprintln!("couldn't bind HTTP server socket, hostname: 127.0.0.1, port: {port}");
            std::process::exit(1);
        }
    }
    if cfg("crash").is_some() {
        eprintln!("boom: the model file is broken");
        std::process::exit(3);
    }
    if let Some(ms) = cfg("health_delay_ms").and_then(|v| v.parse().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    if let Some(ms) = cfg("die_after_ms").and_then(|v| v.parse::<u64>().ok()) {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            std::process::exit(9);
        });
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind");
    for conn in listener.incoming().flatten() {
        let key = key.clone();
        std::thread::spawn(move || {
            let mut s = conn;
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            let _ = r.read_line(&mut first);
            let (mut auth, mut len) = (String::new(), 0usize);
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("authorization:") {
                    auth = line[14..].trim().to_string();
                }
            }
            let mut body = vec![0u8; len];
            let _ = r.read_exact(&mut body);
            let (status, text) = if first.starts_with("GET /health") {
                ("200 OK", "{\"status\":\"ok\"}")
            } else if first.starts_with("POST /v1/chat/completions") {
                if auth == format!("Bearer {key}") {
                    ("200 OK", "{\"choices\":[{\"message\":{\"content\":\"pong\"},\"finish_reason\":\"stop\"}]}")
                } else {
                    ("401 Unauthorized", "{}")
                }
            } else {
                ("404 Not Found", "{}")
            };
            let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
        });
    }
}
