//! Verified, resumable download: allowlisted hosts only (every redirect hop checked), disk space checked first,
//! SHA-256 checked before the file is given its final name. Port of desktop/ai/download.js.

use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const MAX_REDIRECTS: usize = 5;
const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Host,
    Http,
    Network,
    Disk,
    Checksum,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadError {
    pub code: Code,
    pub message: String,
}

impl DownloadError {
    fn new(code: Code) -> Self {
        let message = match code {
            Code::Host => "The download was sent to a website the app does not trust, so it was stopped.",
            Code::Disk => "There is not enough free disk space for this download. Free up some space and try again.",
            Code::Checksum => "The downloaded file did not match its expected checksum, so it was deleted. Try again later.",
            Code::Cancelled => "The download was cancelled. You can continue it later where it stopped.",
            Code::Network => "The connection broke. Check your internet and try again; the download continues where it stopped.",
            Code::Http => "The download site answered with an error.",
        };
        DownloadError { code, message: message.into() }
    }
    fn with(code: Code, message: String) -> Self {
        DownloadError { code, message }
    }
}

pub struct Reply {
    pub status: u16,
    pub location: Option<String>,
    pub content_length: Option<u64>,
    pub body: Box<dyn Read + Send>,
}

/// The request got no answer at all (not even an error answer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoAnswer;

/// One GET, redirects not followed (the downloader checks every hop itself).
pub trait Fetch: Send + Sync {
    fn get(&self, url: &str, range_from: Option<u64>) -> Result<Reply, NoAnswer>;
}

/// Trust the computer's own certificate store, like a browser does. School and company networks that inspect
/// secure connections install their certificate there; the built-in list of the TLS library would refuse it.
#[cfg(not(target_os = "android"))]
pub fn platform_tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build()
}

/// Android: the built-in list of trusted roots (see core/Cargo.toml).
#[cfg(target_os = "android")]
pub fn platform_tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::WebPki).build()
}

pub struct UreqFetch {
    agent: ureq::Agent,
}

impl Default for UreqFetch {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqFetch {
    pub fn new() -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .tls_config(platform_tls())
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .build()
            .into();
        UreqFetch { agent }
    }
}

impl Fetch for UreqFetch {
    fn get(&self, url: &str, range_from: Option<u64>) -> Result<Reply, NoAnswer> {
        let mut req = self.agent.get(url);
        if let Some(from) = range_from {
            req = req.header("range", format!("bytes={from}-"));
        }
        let res = req.call().map_err(|_| NoAnswer)?;
        let status = res.status().as_u16();
        let header = |name: &str| res.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        let location = header("location");
        let content_length = header("content-length").and_then(|v| v.parse().ok());
        Ok(Reply { status, location, content_length, body: Box::new(res.into_body().into_reader()) })
    }
}

pub struct Request<'a> {
    pub url: &'a str,
    pub dest: &'a Path,
    pub sha256: &'a str,
    pub size_bytes: u64,
}

pub struct Deps<'a> {
    pub fetch: &'a dyn Fetch,
    pub allowed: &'a dyn Fn(&str) -> bool,
    /// free bytes on the disk that holds the folder; None when unknown (the check is then skipped)
    pub free_bytes: &'a dyn Fn(&Path) -> Option<u64>,
    pub cancel: &'a AtomicBool,
    pub on_progress: &'a dyn Fn(u64, u64),
}

fn cancelled(d: &Deps) -> bool {
    d.cancel.load(Ordering::SeqCst)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Follows redirects by hand so each hop is checked against the allowlist.
fn open(d: &Deps, start: &str, range_from: Option<u64>) -> Result<Reply, DownloadError> {
    let mut url = start.to_string();
    for _ in 0..=MAX_REDIRECTS {
        if !(d.allowed)(&url) {
            return Err(DownloadError::new(Code::Host));
        }
        let res = match d.fetch.get(&url, range_from) {
            Ok(r) => r,
            Err(NoAnswer) => return Err(DownloadError::new(if cancelled(d) { Code::Cancelled } else { Code::Network })),
        };
        if [301, 302, 303, 307, 308].contains(&res.status) {
            let Some(loc) = res.location else {
                return Err(DownloadError::with(Code::Http, "The download site sent a redirect without an address.".into()));
            };
            url = url::Url::parse(&url).ok().and_then(|b| b.join(&loc).ok()).map(|u| u.to_string()).ok_or_else(|| DownloadError::new(Code::Host))?;
            continue;
        }
        return Ok(res);
    }
    Err(DownloadError::with(Code::Host, "The download site redirected too many times, so it was stopped.".into()))
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

pub fn download_verified(d: &Deps, r: &Request) -> Result<PathBuf, DownloadError> {
    if !(d.allowed)(r.url) {
        return Err(DownloadError::new(Code::Host));
    }
    let dir = r.dest.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(|_| DownloadError::new(Code::Disk))?;
    let part = part_path(r.dest);
    let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if let Some(free) = (d.free_bytes)(dir) {
        if (free as f64) < r.size_bytes.saturating_sub(have) as f64 * 1.1 {
            return Err(DownloadError::new(Code::Disk));
        }
    }
    if cancelled(d) {
        return Err(DownloadError::new(Code::Cancelled));
    }

    let mut res = open(d, r.url, (have > 0).then_some(have))?;
    if res.status == 416 && have > 0 {
        // the partial file does not fit the server's file: start over
        have = 0;
        let _ = fs::remove_file(&part);
        res = open(d, r.url, None)?;
    }
    if res.status != 200 && res.status != 206 {
        return Err(DownloadError::with(Code::Http, format!("The download site answered with an error ({}).", res.status)));
    }
    if res.status == 200 {
        // Range ignored
        have = 0;
        let _ = fs::remove_file(&part);
    }

    let mut hash = Sha256::new();
    if have > 0 {
        let mut f = File::open(&part).map_err(|_| DownloadError::new(Code::Disk))?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = f.read(&mut buf).map_err(|_| DownloadError::new(Code::Disk))?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
    }
    let total = have + res.content_length.unwrap_or(r.size_bytes.saturating_sub(have));
    let mut out = if have > 0 { OpenOptions::new().append(true).open(&part) } else { File::create(&part) }.map_err(|_| DownloadError::new(Code::Disk))?;
    let mut done = have;
    let mut buf = vec![0u8; CHUNK];
    loop {
        if cancelled(d) {
            return Err(DownloadError::new(Code::Cancelled));
        }
        let n = match res.body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(DownloadError::new(if cancelled(d) { Code::Cancelled } else { Code::Network })),
        };
        hash.update(&buf[..n]);
        if let Err(e) = out.write_all(&buf[..n]) {
            return Err(DownloadError::new(if e.kind() == std::io::ErrorKind::StorageFull || e.raw_os_error() == Some(28) { Code::Disk } else { Code::Network }));
        }
        done += n as u64;
        (d.on_progress)(done, total);
    }
    drop(out);

    if hex(&hash.finalize()) != r.sha256.to_lowercase() {
        let _ = fs::remove_file(&part);
        let _ = fs::remove_file(r.dest);
        return Err(DownloadError::new(Code::Checksum));
    }
    fs::rename(&part, r.dest).map_err(|_| DownloadError::new(Code::Disk))?;
    Ok(r.dest.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::Mutex;

    fn sha(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    fn data() -> Vec<u8> {
        (0..200_000u32).map(|i| (i % 251) as u8).collect()
    }

    /// A scripted server: path -> behaviour. Records every (url, range) it was asked for.
    struct Fake {
        file: Vec<u8>,
        ignore_range: bool,
        redirects: Vec<(String, String)>,
        always_416: bool,
        status_override: Option<u16>,
        asked: Mutex<Vec<(String, Option<u64>)>>,
    }

    impl Fake {
        fn new(file: Vec<u8>) -> Self {
            Fake { file, ignore_range: false, redirects: vec![], always_416: false, status_override: None, asked: Mutex::new(vec![]) }
        }
    }

    impl Fetch for Fake {
        fn get(&self, url: &str, range_from: Option<u64>) -> Result<Reply, NoAnswer> {
            self.asked.lock().unwrap().push((url.to_string(), range_from));
            if let Some((_, to)) = self.redirects.iter().find(|(from, _)| from == url) {
                return Ok(Reply { status: 302, location: Some(to.clone()), content_length: None, body: Box::new(Cursor::new(vec![])) });
            }
            if let Some(s) = self.status_override {
                return Ok(Reply { status: s, location: None, content_length: None, body: Box::new(Cursor::new(vec![])) });
            }
            if let Some(from) = range_from {
                if self.always_416 || from as usize > self.file.len() {
                    return Ok(Reply { status: 416, location: None, content_length: None, body: Box::new(Cursor::new(vec![])) });
                }
                if !self.ignore_range {
                    let rest = self.file[from as usize..].to_vec();
                    return Ok(Reply { status: 206, location: None, content_length: Some(rest.len() as u64), body: Box::new(Cursor::new(rest)) });
                }
            }
            Ok(Reply { status: 200, location: None, content_length: Some(self.file.len() as u64), body: Box::new(Cursor::new(self.file.clone())) })
        }
    }

    struct Run {
        cancel: AtomicBool,
        progress: Mutex<Vec<(u64, u64)>>,
    }

    fn go(fake: &Fake, dest: &Path, file: &[u8], free: Option<u64>, allowed: fn(&str) -> bool) -> (Result<PathBuf, DownloadError>, Run) {
        let run = Run { cancel: AtomicBool::new(false), progress: Mutex::new(vec![]) };
        let free_fn = move |_: &Path| free;
        let on = |a: u64, b: u64| run.progress.lock().unwrap().push((a, b));
        let deps = Deps { fetch: fake, allowed: &allowed, free_bytes: &free_fn, cancel: &run.cancel, on_progress: &on };
        let sum = sha(file);
        let r = download_verified(&deps, &Request { url: "https://huggingface.co/m/file.gguf", dest, sha256: &sum, size_bytes: file.len() as u64 });
        (r, run)
    }

    fn any(_: &str) -> bool {
        true
    }
    fn only_hf(u: &str) -> bool {
        u.starts_with("https://huggingface.co/") || u.starts_with("https://cdn.huggingface.co/")
    }

    #[test]
    fn a_full_download_is_verified_renamed_and_reported() {
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("m").join("file.gguf");
        let file = data();
        let (r, run) = go(&Fake::new(file.clone()), &dest, &file, Some(u64::MAX), any);
        assert_eq!(r.unwrap(), dest);
        assert_eq!(fs::read(&dest).unwrap(), file);
        assert!(!part_path(&dest).exists());
        let p = run.progress.lock().unwrap();
        assert_eq!(*p.last().unwrap(), (file.len() as u64, file.len() as u64));
        assert!(p.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn a_partial_file_is_continued_with_a_range_request() {
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("file.gguf");
        let file = data();
        fs::write(part_path(&dest), &file[..70_000]).unwrap();
        let fake = Fake::new(file.clone());
        let (r, run) = go(&fake, &dest, &file, Some(u64::MAX), any);
        r.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), file);
        assert_eq!(fake.asked.lock().unwrap()[0].1, Some(70_000));
        assert!(run.progress.lock().unwrap().first().unwrap().0 > 70_000);
    }

    #[test]
    fn a_server_that_ignores_range_restarts_the_file() {
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("file.gguf");
        let file = data();
        fs::write(part_path(&dest), &file[..5_000]).unwrap();
        let mut fake = Fake::new(file.clone());
        fake.ignore_range = true;
        go(&fake, &dest, &file, None, any).0.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), file);
    }

    #[test]
    fn a_range_the_server_refuses_starts_over() {
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("file.gguf");
        let file = data();
        fs::write(part_path(&dest), vec![9u8; 300_000]).unwrap(); // longer than the real file
        go(&Fake::new(file.clone()), &dest, &file, None, any).0.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), file);
    }

    #[test]
    fn a_wrong_checksum_deletes_everything() {
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("file.gguf");
        let file = data();
        let mut bad = file.clone();
        bad[10] ^= 1;
        let (r, _) = go(&Fake::new(bad), &dest, &file, None, any);
        assert_eq!(r.unwrap_err().code, Code::Checksum);
        assert!(!dest.exists() && !part_path(&dest).exists());
    }

    #[test]
    fn redirects_are_followed_only_to_allowed_hosts() {
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("file.gguf");
        let file = data();
        let mut ok = Fake::new(file.clone());
        ok.redirects = vec![("https://huggingface.co/m/file.gguf".into(), "https://cdn.huggingface.co/blob/x".into())];
        go(&ok, &dest, &file, None, only_hf).0.unwrap();

        let mut evil = Fake::new(file.clone());
        evil.redirects = vec![("https://huggingface.co/m/file.gguf".into(), "https://evil.example.com/x".into())];
        let dest2 = t.path().join("two.gguf");
        let (r, _) = go(&evil, &dest2, &file, None, only_hf);
        assert_eq!(r.unwrap_err().code, Code::Host);
        assert!(!dest2.exists());
        assert_eq!(evil.asked.lock().unwrap().len(), 1, "the evil host was never contacted");
    }

    #[test]
    fn too_many_redirects_stop() {
        let t = tempfile::tempdir().unwrap();
        let mut f = Fake::new(data());
        f.redirects = vec![("https://huggingface.co/m/file.gguf".into(), "https://huggingface.co/m/file.gguf".into())];
        let (r, _) = go(&f, &t.path().join("a.gguf"), &data(), None, any);
        assert_eq!(r.unwrap_err().code, Code::Host);
    }

    #[test]
    fn missing_disk_space_is_refused_before_any_request() {
        let t = tempfile::tempdir().unwrap();
        let file = data();
        let fake = Fake::new(file.clone());
        let (r, _) = go(&fake, &t.path().join("a.gguf"), &file, Some(file.len() as u64), any);
        assert_eq!(r.unwrap_err().code, Code::Disk);
        assert!(fake.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn a_server_error_is_reported_with_its_number() {
        let t = tempfile::tempdir().unwrap();
        let mut f = Fake::new(data());
        f.status_override = Some(503);
        let (r, _) = go(&f, &t.path().join("a.gguf"), &data(), None, any);
        let e = r.unwrap_err();
        assert_eq!(e.code, Code::Http);
        assert!(e.message.contains("503"));
    }

    #[test]
    fn cancelling_keeps_the_partial_file_for_later() {
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("file.gguf");
        let file = data();
        let fake = Fake::new(file.clone());
        let cancel = AtomicBool::new(false);
        let on = |done: u64, _t: u64| {
            if done > 100_000 {
                cancel.store(true, Ordering::SeqCst);
            }
        };
        let free = |_: &Path| None;
        let deps = Deps { fetch: &fake, allowed: &any, free_bytes: &free, cancel: &cancel, on_progress: &on };
        let sum = sha(&file);
        let e = download_verified(&deps, &Request { url: "https://huggingface.co/m/file.gguf", dest: &dest, sha256: &sum, size_bytes: file.len() as u64 }).unwrap_err();
        assert_eq!(e.code, Code::Cancelled);
        assert!(part_path(&dest).exists() && !dest.exists());
        // continuing later works
        cancel.store(false, Ordering::SeqCst);
        let on2 = |_: u64, _: u64| {};
        let deps2 = Deps { fetch: &fake, allowed: &any, free_bytes: &free, cancel: &cancel, on_progress: &on2 };
        download_verified(&deps2, &Request { url: "https://huggingface.co/m/file.gguf", dest: &dest, sha256: &sum, size_bytes: file.len() as u64 }).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), file);
    }

    #[test]
    fn the_real_client_resumes_over_a_real_socket() {
        use std::io::BufRead;
        use std::net::TcpListener;
        let file = data();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = file.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..1 {
                let (mut s, _) = listener.accept().unwrap();
                let mut reader = std::io::BufReader::new(s.try_clone().unwrap());
                let mut range = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = v.trim().trim_end_matches('-').parse().unwrap();
                    }
                }
                let body = &served[range..];
                let status = if range > 0 { "206 Partial Content" } else { "200 OK" };
                write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                s.write_all(body).unwrap();
            }
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f.gguf");
        fs::write(part_path(&dest), &file[..123_456]).unwrap();
        let cancel = AtomicBool::new(false);
        let on = |_: u64, _: u64| {};
        let free = |_: &Path| None;
        let fetch = UreqFetch::new();
        let deps = Deps { fetch: &fetch, allowed: &any, free_bytes: &free, cancel: &cancel, on_progress: &on };
        let url = format!("http://127.0.0.1:{port}/f.gguf");
        let sum = sha(&file);
        download_verified(&deps, &Request { url: &url, dest: &dest, sha256: &sum, size_bytes: file.len() as u64 }).unwrap();
        server.join().unwrap();
        assert_eq!(fs::read(&dest).unwrap(), file);
    }
}
