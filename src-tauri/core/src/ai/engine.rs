//! Installs the llama.cpp server (llama-server) and runs it for the local AI. The server listens on 127.0.0.1 only.
//! Port of desktop/ai/engine.js.

use super::catalog::{Asset, Catalog};
use super::error::AiError;
use super::hardware::{engine_asset_for, Hardware};
use super::levels::budget_for;
use super::local_http::request;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const UNSAFE_NAME: &str = "The engine download contains an unsafe file name, so it was not installed.";

pub struct ServerArgs<'a> {
    pub model_path: &'a Path,
    pub ctx: u32,
    pub threads: usize,
    pub gpu_layers: &'a str,
    pub port: u16,
    pub token: &'a str,
}

pub fn build_server_args(o: &ServerArgs) -> Vec<String> {
    let s = |x: &str| x.to_string();
    vec![
        s("-m"), o.model_path.to_string_lossy().into_owned(),
        s("--host"), s("127.0.0.1"),
        s("--port"), o.port.to_string(),
        s("--api-key"), s(o.token),
        s("--ctx-size"), o.ctx.to_string(),
        s("--threads"), o.threads.to_string(),
        s("--gpu-layers"), s(o.gpu_layers),
        s("--parallel"), s("1"),
        s("--jinja"),
        s("--reasoning-format"), s("deepseek"), // thinking goes to reasoning_content, not into the answer
        s("--no-webui"),
    ]
}

// ---- extraction -------------------------------------------------------------------------------------------------

/// Unpacks a zip. Writes only inside `dest`: any entry name that is absolute or climbs out is refused.
pub fn extract_zip(archive: &Path, dest: &Path) -> Result<(), AiError> {
    let broken = || AiError::engine("The engine download is not a valid zip file.");
    let file = fs::File::open(archive).map_err(|_| broken())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| broken())?;
    fs::create_dir_all(dest).map_err(|_| AiError::new("disk", "The engine could not be unpacked. Check free disk space."))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| broken())?;
        let raw = entry.name().to_string();
        if raw.contains('\0') || raw.contains('\\') && raw.split(['/', '\\']).any(|p| p == "..") {
            return Err(AiError::engine(UNSAFE_NAME));
        }
        let Some(rel) = entry.enclosed_name() else { return Err(AiError::engine(UNSAFE_NAME)) };
        let target = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|_| broken())?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|_| broken())?;
        }
        let mut out = fs::File::create(&target).map_err(|_| AiError::new("disk", "The engine could not be unpacked. Check free disk space."))?;
        std::io::copy(&mut entry, &mut out).map_err(|_| AiError::engine("The engine download is damaged or uses an unsupported zip method."))?;
    }
    Ok(())
}

fn tool(cmd: &str, args: &[&std::ffi::OsStr]) -> Result<(), AiError> {
    let out = Command::new(cmd).args(args).stdin(Stdio::null()).output().map_err(|e| AiError::engine(format!("Could not run {cmd}: {e}")))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(AiError::engine(format!("Could not run {cmd}: {}", String::from_utf8_lossy(&out.stderr).trim())))
    }
}

pub fn extract_archive(archive: &Path, dest: &Path, format: &str) -> Result<(), AiError> {
    match format {
        "zip" => extract_zip(archive, dest),
        "tar.gz" => {
            fs::create_dir_all(dest).map_err(|_| AiError::new("disk", "The engine could not be unpacked. Check free disk space."))?;
            tool("tar", &["-xzf".as_ref(), archive.as_os_str(), "-C".as_ref(), dest.as_os_str()])
        }
        other => Err(AiError::engine(format!("Unknown engine archive format: {other}"))),
    }
}

/// macOS only: ad-hoc sign the server and its libraries so Gatekeeper lets a locally unpacked program run.
pub fn sign_mac(dir: &Path, server: &Path) -> Result<(), AiError> {
    fn walk(d: &Path, libs: &mut Vec<PathBuf>) {
        if let Ok(rd) = fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, libs);
                } else if p.extension().is_some_and(|x| x == "dylib") {
                    libs.push(p);
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, &mut files);
    files.push(server.to_path_buf());
    for f in files {
        tool("codesign", &["--force".as_ref(), "-s".as_ref(), "-".as_ref(), f.as_os_str()])?;
    }
    Ok(())
}

// ---- install ----------------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Installed {
    pub server_path: PathBuf,
    pub asset_id: &'static str,
}

pub struct InstallDeps<'a> {
    /// downloads and verifies the archive to the given path
    pub download: &'a dyn Fn(&Asset, &Path) -> Result<(), AiError>,
    pub extract: &'a dyn Fn(&Path, &Path, &str) -> Result<(), AiError>,
    pub sign: &'a dyn Fn(&Path, &Path) -> Result<(), AiError>,
}

pub fn engine_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("engine")
}

pub fn ensure_engine(data_dir: &Path, hw: &Hardware, catalog: &Catalog, d: &InstallDeps) -> Result<Installed, AiError> {
    let Some(asset_id) = engine_asset_for(hw) else { return Err(AiError::engine("Local AI is not available on this device.")) };
    let Some(asset) = catalog.engine.assets.get(asset_id) else { return Err(AiError::engine("Local AI is not available on this device.")) };
    let root = engine_dir(data_dir).join(&catalog.engine.tag);
    let dir = root.join(asset_id);
    let server = dir.join(&asset.server_path);
    let marker = dir.join("installed.json");
    if marker.exists() && server.exists() {
        return Ok(Installed { server_path: server, asset_id });
    }
    let disk = |_| AiError::new("disk", "The engine could not be installed. Check free disk space.");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&root).map_err(disk)?;
    let archive = root.join(&asset.file);
    (d.download)(asset, &archive)?;
    let tmp = PathBuf::from(format!("{}.tmp", dir.display()));
    let _ = fs::remove_dir_all(&tmp);
    let unpacked = (d.extract)(&archive, &tmp, &asset.format).and_then(|()| fs::rename(&tmp, &dir).map_err(disk));
    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_file(&archive);
    unpacked?;
    if !server.exists() {
        return Err(AiError::engine("The engine download did not contain the expected program."));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&server, fs::Permissions::from_mode(0o755));
    }
    if hw.platform == "darwin" {
        (d.sign)(&dir, &server)?;
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|t| t.as_millis()).unwrap_or(0);
    let note = serde_json::json!({ "tag": catalog.engine.tag, "assetId": asset_id, "at": at });
    fs::write(&marker, note.to_string()).map_err(disk)?;
    Ok(Installed { server_path: server, asset_id })
}

// ---- running ----------------------------------------------------------------------------------------------------

/// The CPU builds and Intel Macs keep every layer on the processor; Vulkan and Apple builds let the engine choose.
pub fn gpu_layers_for(hw: &Hardware) -> &'static str {
    match engine_asset_for(hw) {
        Some("win-x64-cpu") | Some("mac-x64") => "0",
        _ => "auto",
    }
}

fn free_port() -> Result<u16, AiError> {
    let l = std::net::TcpListener::bind("127.0.0.1:0").map_err(|_| AiError::engine("The AI engine could not find a free port."))?;
    l.local_addr().map(|a| a.port()).map_err(|_| AiError::engine("The AI engine could not find a free port."))
}

// ---- an engine left behind by a crashed or killed app ----------------------------------------------------------
// The running engine's process id and program name are written to a small file. If the app is killed, the next run
// finds the file and ends the leftover engine, but only if that process id still belongs to a program with the same
// name (ids get reused by other programs).

pub fn default_probe(pid: u32) -> Option<String> {
    use crate::settings::meters::run;
    let base = |s: &str| Path::new(s.trim()).file_name().map(|n| n.to_string_lossy().into_owned());
    if cfg!(windows) {
        let out = run("tasklist", &["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])?;
        let line = out.lines().next()?;
        let mut parts = line.trim().trim_matches('"').split("\",\"");
        let name = parts.next()?;
        (parts.next()?.parse::<u32>().ok()? == pid).then(|| name.to_string())
    } else if cfg!(target_os = "linux") {
        let l = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        base(l.to_string_lossy().trim_end_matches(" (deleted)"))
    } else {
        base(&run("ps", &["-p", &pid.to_string(), "-o", "comm="])?)
    }
}

pub fn default_kill(pid: u32) {
    let (cmd, args): (&str, Vec<String>) = if cfg!(windows) { ("taskkill", vec!["/pid".into(), pid.to_string(), "/T".into(), "/F".into()]) } else { ("kill", vec!["-9".into(), pid.to_string()]) };
    let _ = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

pub fn reap_stale(pid_file: &Path, probe: &dyn Fn(u32) -> Option<String>, kill: &dyn Fn(u32)) {
    let rec: Option<serde_json::Value> = fs::read_to_string(pid_file).ok().and_then(|t| serde_json::from_str(&t).ok());
    let _ = fs::remove_file(pid_file);
    let Some(rec) = rec else { return };
    let (Some(pid), Some(exe)) = (rec["pid"].as_u64().filter(|p| *p > 1 && *p < u32::MAX as u64), rec["exe"].as_str().filter(|e| !e.is_empty())) else { return };
    let pid = pid as u32;
    if pid == std::process::id() {
        return;
    }
    if probe(pid).is_some_and(|name| name.eq_ignore_ascii_case(exe)) {
        kill(pid);
    }
}

pub struct StartOpts<'a> {
    pub server_path: &'a Path,
    pub model_path: &'a Path,
    pub level: &'a str,
    pub hardware: &'a Hardware,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conn {
    pub port: u16,
    pub token: String,
}

pub struct EngineConfig {
    pub pid_file: Option<PathBuf>,
    pub poll: Duration,
    pub health_timeout: Duration,
    pub probe: Arc<dyn Fn(u32) -> Option<String> + Send + Sync>,
    pub kill: Arc<dyn Fn(u32) + Send + Sync>,
}

impl EngineConfig {
    pub fn new(pid_file: Option<PathBuf>) -> Self {
        EngineConfig { pid_file, poll: Duration::from_millis(500), health_timeout: Duration::from_secs(5 * 60), probe: Arc::new(default_probe), kill: Arc::new(default_kill) }
    }
}

struct Live {
    child: Child,
    gen: u64,
}

type ExitCb = Box<dyn Fn(Option<i32>) + Send + Sync>;

struct Shared {
    live: Mutex<Option<Live>>,
    gen: AtomicU64,
    reaped: AtomicBool,
    exit_cbs: Mutex<Vec<ExitCb>>,
    cfg: EngineConfig,
}

#[derive(Clone)]
pub struct Engine {
    s: Arc<Shared>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn tail_of(buf: &Mutex<String>) -> String {
    let t = lock(buf).clone();
    let lines: Vec<&str> = t.trim().lines().collect();
    lines[lines.len().saturating_sub(3)..].join(" ")
}

fn drain(mut r: impl Read + Send + 'static, tail: Arc<Mutex<String>>) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut t = lock(&tail);
            t.push_str(&String::from_utf8_lossy(&buf[..n]));
            if t.len() > 4000 {
                let mut cut = t.len() - 4000;
                while !t.is_char_boundary(cut) {
                    cut += 1;
                }
                t.drain(..cut);
            }
        }
    });
}

impl Engine {
    pub fn new(cfg: EngineConfig) -> Self {
        Engine { s: Arc::new(Shared { live: Mutex::new(None), gen: AtomicU64::new(0), reaped: AtomicBool::new(false), exit_cbs: Mutex::new(Vec::new()), cfg }) }
    }

    pub fn on_exit(&self, cb: impl Fn(Option<i32>) + Send + Sync + 'static) {
        lock(&self.s.exit_cbs).push(Box::new(cb));
    }

    pub fn running(&self) -> bool {
        match lock(&self.s.live).as_mut() {
            Some(l) => matches!(l.child.try_wait(), Ok(None)),
            None => false,
        }
    }

    fn forget_pid(&self) {
        if let Some(f) = &self.s.cfg.pid_file {
            let _ = fs::remove_file(f);
        }
    }

    fn reap(&self) {
        if let Some(f) = &self.s.cfg.pid_file {
            reap_stale(f, &*self.s.cfg.probe, &*self.s.cfg.kill);
        }
    }

    pub fn start(&self, o: &StartOpts) -> Result<Conn, AiError> {
        if !self.s.reaped.swap(true, Ordering::SeqCst) {
            self.reap();
        }
        if lock(&self.s.live).is_some() {
            self.stop();
        }
        let token: String = {
            use rand::RngCore;
            let mut b = [0u8; 24];
            rand::thread_rng().fill_bytes(&mut b);
            b.iter().map(|x| format!("{x:02x}")).collect()
        };
        let mut last = None;
        for _ in 0..3 {
            let port = free_port()?;
            match self.start_once(o, port, &token) {
                Ok(()) => return Ok(Conn { port, token }),
                Err((e, bind)) => {
                    last = Some(e);
                    if !bind {
                        break;
                    }
                }
            }
        }
        Err(last.unwrap_or_else(|| AiError::engine("The AI engine could not be started.")))
    }

    /// Err((error, was_a_port_clash))
    fn start_once(&self, o: &StartOpts, port: u16, token: &str) -> Result<(), (AiError, bool)> {
        let b = budget_for(o.level, o.hardware).ok_or_else(|| (AiError::bad("Unknown power level."), false))?;
        let args = build_server_args(&ServerArgs { model_path: o.model_path, ctx: b.ctx, threads: b.threads, gpu_layers: gpu_layers_for(o.hardware), port, token });
        let mut cmd = Command::new(o.server_path);
        cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(dir) = o.server_path.parent() {
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // no console window
        }
        let mut child = cmd.spawn().map_err(|e| (AiError::engine(format!("The AI engine could not be started: {e}")), false))?;
        let tail = Arc::new(Mutex::new(String::new()));
        if let Some(out) = child.stdout.take() {
            drain(out, tail.clone());
        }
        if let Some(err) = child.stderr.take() {
            drain(err, tail.clone());
        }
        let pid = child.id();
        let gen = self.s.gen.fetch_add(1, Ordering::SeqCst) + 1;
        *lock(&self.s.live) = Some(Live { child, gen });
        if let Some(f) = &self.s.cfg.pid_file {
            // the file only helps cleanup, so a failure to write it is ignored
            if let Some(dir) = f.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let exe = o.server_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let _ = fs::write(f, serde_json::json!({ "pid": pid, "exe": exe }).to_string());
        }
        let never = AtomicBool::new(false);
        let deadline = Instant::now() + self.s.cfg.health_timeout;
        let mut first = true;
        loop {
            // give a server that cannot bind its port time to exit before asking /health
            std::thread::sleep(if first { self.s.cfg.poll.min(Duration::from_millis(200)) } else { self.s.cfg.poll });
            first = false;
            let exited = {
                let mut g = lock(&self.s.live);
                match g.as_mut() {
                    Some(l) if l.gen == gen => matches!(l.child.try_wait(), Ok(Some(_)) | Err(_)),
                    _ => return Err((AiError::engine("The AI engine was stopped while starting."), false)), // stop() was called meanwhile
                }
            };
            if exited {
                let mut g = lock(&self.s.live);
                if g.as_ref().is_some_and(|l| l.gen == gen) {
                    *g = None;
                }
                drop(g);
                self.forget_pid();
                std::thread::sleep(Duration::from_millis(50)); // let the output readers catch the last lines
                let t = tail_of(&tail);
                let lower = t.to_lowercase();
                let bind = lower.contains("bind") || lower.contains("address already in use") || lower.contains("eaddrinuse");
                return Err((AiError::engine(format!("The AI engine stopped while starting. {t}")), bind));
            }
            if let Ok((200, _)) = request(port, "GET", "/health", &[], None, &never, Duration::from_secs(2)) {
                break;
            }
            if Instant::now() > deadline {
                self.stop();
                return Err((AiError::engine("The AI engine did not become ready in time. Try a smaller model or a lower power level."), false));
            }
        }
        self.watch(gen);
        Ok(())
    }

    /// Tells the exit callbacks when an engine that was running ends by itself (a crash, or killed from outside).
    fn watch(&self, gen: u64) {
        let me = self.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500));
            let code = {
                let mut g = lock(&me.s.live);
                match g.as_mut() {
                    Some(l) if l.gen == gen => match l.child.try_wait() {
                        Ok(None) => continue,
                        Ok(Some(st)) => st.code(),
                        Err(_) => None,
                    },
                    _ => return, // stopped on purpose, or replaced by a newer engine
                }
            };
            *lock(&me.s.live) = None;
            me.forget_pid();
            for cb in lock(&me.s.exit_cbs).iter() {
                cb(code);
            }
            return;
        });
    }

    pub fn stop(&self) {
        let live = lock(&self.s.live).take();
        match live {
            None => self.reap(),
            Some(mut l) => {
                self.forget_pid();
                let _ = l.child.kill();
                let _ = l.child.wait();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::hardware::test_hardware;
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::io::Write;

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            z.start_file(*name, o).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn arguments_bind_to_this_device_only_and_use_the_token() {
        let a = build_server_args(&ServerArgs { model_path: Path::new("/m/x.gguf"), ctx: 8192, threads: 4, gpu_layers: "auto", port: 5000, token: "t0k" });
        let at = |n: &str| a[a.iter().position(|x| x == n).unwrap() + 1].clone();
        assert_eq!((at("-m").as_str(), at("--host").as_str(), at("--port").as_str(), at("--api-key").as_str()), ("/m/x.gguf", "127.0.0.1", "5000", "t0k"));
        assert_eq!((at("--ctx-size").as_str(), at("--threads").as_str(), at("--gpu-layers").as_str(), at("--reasoning-format").as_str()), ("8192", "4", "auto", "deepseek"));
        assert!(a.contains(&"--no-webui".to_string()));
    }

    #[test]
    fn a_zip_is_unpacked_with_its_folders() {
        let t = tempfile::tempdir().unwrap();
        let z = t.path().join("a.zip");
        make_zip(&z, &[("llama-server.exe", b"EXE"), ("lib/ggml.dll", b"DLL")]);
        let out = t.path().join("out");
        extract_zip(&z, &out).unwrap();
        assert_eq!(fs::read(out.join("llama-server.exe")).unwrap(), b"EXE");
        assert_eq!(fs::read(out.join("lib").join("ggml.dll")).unwrap(), b"DLL");
    }

    #[test]
    fn a_zip_cannot_write_outside_its_folder() {
        let t = tempfile::tempdir().unwrap();
        for bad in ["../evil.txt", "a/../../evil.txt", "/abs/evil.txt", "..\\evil.txt"] {
            let z = t.path().join("bad.zip");
            make_zip(&z, &[(bad, b"x")]);
            let out = t.path().join("out");
            let err = extract_zip(&z, &out).unwrap_err();
            assert_eq!(err.kind, "engine", "{bad}");
            assert!(!t.path().join("evil.txt").exists() && !t.path().parent().unwrap().join("evil.txt").exists(), "{bad}");
            let _ = fs::remove_dir_all(&out);
        }
    }

    #[test]
    fn a_file_that_is_not_a_zip_is_refused() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("a.zip"), "nope").unwrap();
        assert_eq!(extract_zip(&t.path().join("a.zip"), &t.path().join("o")).unwrap_err().kind, "engine");
        assert_eq!(extract_archive(&t.path().join("a.zip"), &t.path().join("o"), "rar").unwrap_err().kind, "engine");
    }

    #[cfg(unix)]
    #[test]
    fn a_tar_gz_is_unpacked_with_the_system_tar() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src").join("llama-b1");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("llama-server"), "BIN").unwrap();
        let tgz = t.path().join("a.tar.gz");
        assert!(Command::new("tar").args(["-czf"]).arg(&tgz).arg("-C").arg(t.path().join("src")).arg("llama-b1").status().unwrap().success());
        let out = t.path().join("out");
        extract_archive(&tgz, &out, "tar.gz").unwrap();
        assert_eq!(fs::read(out.join("llama-b1").join("llama-server")).unwrap(), b"BIN");
    }

    fn fake_install<'a>(downloads: &'a Cell<u32>, signed: &'a Cell<u32>, server_inside: bool) -> impl Fn(&Asset, &Path) -> Result<(), AiError> + 'a {
        let _ = (signed, server_inside);
        move |_a: &Asset, dest: &Path| {
            downloads.set(downloads.get() + 1);
            fs::write(dest, "archive").unwrap();
            Ok(())
        }
    }

    #[test]
    fn the_engine_is_installed_once_and_found_again() {
        let cat = Catalog::shipped();
        let hw = test_hardware("win32", "x64", 16.0, 12.0, true);
        let t = tempfile::tempdir().unwrap();
        let (downloads, signed) = (Cell::new(0), Cell::new(0));
        let dl = fake_install(&downloads, &signed, true);
        let extract = |_a: &Path, dest: &Path, fmt: &str| -> Result<(), AiError> {
            assert_eq!(fmt, "zip");
            fs::create_dir_all(dest).unwrap();
            fs::write(dest.join("llama-server.exe"), "EXE").unwrap();
            Ok(())
        };
        let sign = |_d: &Path, _s: &Path| -> Result<(), AiError> {
            signed.set(signed.get() + 1);
            Ok(())
        };
        let deps = InstallDeps { download: &dl, extract: &extract, sign: &sign };
        let first = ensure_engine(t.path(), &hw, &cat, &deps).unwrap();
        assert_eq!(first.asset_id, "win-x64-vulkan");
        assert!(first.server_path.ends_with("llama-server.exe") && first.server_path.exists());
        assert!(first.server_path.parent().unwrap().join("installed.json").exists());
        let again = ensure_engine(t.path(), &hw, &cat, &deps).unwrap();
        assert_eq!(again.server_path, first.server_path);
        assert_eq!((downloads.get(), signed.get()), (1, 0), "a second call downloads nothing, and Windows is never signed");
        // the archive and the temporary folder are gone
        let root = first.server_path.parent().unwrap().parent().unwrap();
        let left: Vec<String> = fs::read_dir(root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, vec!["win-x64-vulkan".to_string()]);
    }

    #[test]
    fn a_mac_engine_is_signed_after_unpacking() {
        let cat = Catalog::shipped();
        let hw = test_hardware("darwin", "arm64", 16.0, 8.0, false);
        let t = tempfile::tempdir().unwrap();
        let signed = RefCell::new(Vec::<PathBuf>::new());
        let dl = |_a: &Asset, dest: &Path| -> Result<(), AiError> {
            fs::write(dest, "x").unwrap();
            Ok(())
        };
        let extract = |_a: &Path, dest: &Path, fmt: &str| -> Result<(), AiError> {
            assert_eq!(fmt, "tar.gz");
            fs::create_dir_all(dest.join("llama-b12360")).unwrap();
            fs::write(dest.join("llama-b12360").join("llama-server"), "BIN").unwrap();
            Ok(())
        };
        let sign = |_d: &Path, s: &Path| -> Result<(), AiError> {
            signed.borrow_mut().push(s.to_path_buf());
            Ok(())
        };
        let r = ensure_engine(t.path(), &hw, &cat, &InstallDeps { download: &dl, extract: &extract, sign: &sign }).unwrap();
        assert_eq!(r.asset_id, "mac-arm64");
        assert_eq!(*signed.borrow(), vec![r.server_path.clone()]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&r.server_path).unwrap().permissions().mode() & 0o111, 0o111);
        }
    }

    #[test]
    fn install_failures_leave_nothing_half_installed() {
        let cat = Catalog::shipped();
        let hw = test_hardware("win32", "x64", 16.0, 12.0, false);
        let t = tempfile::tempdir().unwrap();
        let dl_fail = |_a: &Asset, _d: &Path| -> Result<(), AiError> { Err(AiError::new("network", "down")) };
        let ok_extract = |_a: &Path, d: &Path, _f: &str| -> Result<(), AiError> {
            fs::create_dir_all(d).unwrap();
            Ok(())
        };
        let nosign = |_d: &Path, _s: &Path| -> Result<(), AiError> { Ok(()) };
        let e = ensure_engine(t.path(), &hw, &cat, &InstallDeps { download: &dl_fail, extract: &ok_extract, sign: &nosign }).unwrap_err();
        assert_eq!(e.kind, "network");

        // an archive without the program inside
        let dl = |_a: &Asset, d: &Path| -> Result<(), AiError> {
            fs::write(d, "x").unwrap();
            Ok(())
        };
        let e = ensure_engine(t.path(), &hw, &cat, &InstallDeps { download: &dl, extract: &ok_extract, sign: &nosign }).unwrap_err();
        assert_eq!(e.kind, "engine");
        assert!(e.message.contains("did not contain the expected program"));
        let marker = engine_dir(t.path()).join(&cat.engine.tag).join("win-x64-cpu").join("installed.json");
        assert!(!marker.exists(), "no marker, so the next try installs again");

        // no local AI on Linux
        let lin = test_hardware("linux", "x64", 16.0, 12.0, false);
        assert_eq!(ensure_engine(t.path(), &lin, &cat, &InstallDeps { download: &dl, extract: &ok_extract, sign: &nosign }).unwrap_err().kind, "engine");
    }

    #[test]
    fn gpu_layers_follow_the_engine_build() {
        assert_eq!(gpu_layers_for(&test_hardware("win32", "x64", 16.0, 8.0, true)), "auto");
        assert_eq!(gpu_layers_for(&test_hardware("win32", "x64", 16.0, 8.0, false)), "0");
        assert_eq!(gpu_layers_for(&test_hardware("darwin", "x64", 16.0, 8.0, false)), "0");
        assert_eq!(gpu_layers_for(&test_hardware("darwin", "arm64", 16.0, 8.0, false)), "auto");
    }

    #[test]
    fn a_leftover_engine_is_ended_only_if_the_process_still_has_the_same_name() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("engine.pid");
        let killed = RefCell::new(Vec::<u32>::new());
        let kill = |p: u32| killed.borrow_mut().push(p);

        fs::write(&f, r#"{"pid":4242,"exe":"llama-server.exe"}"#).unwrap();
        reap_stale(&f, &|_| Some("LLAMA-SERVER.EXE".into()), &kill);
        assert_eq!(*killed.borrow(), vec![4242]);
        assert!(!f.exists());

        // the id now belongs to another program: leave it alone
        fs::write(&f, r#"{"pid":4243,"exe":"llama-server.exe"}"#).unwrap();
        reap_stale(&f, &|_| Some("chrome.exe".into()), &kill);
        // the process is gone
        fs::write(&f, r#"{"pid":4244,"exe":"llama-server.exe"}"#).unwrap();
        reap_stale(&f, &|_| None, &kill);
        // never ourselves, never pid 0/1, never junk
        fs::write(&f, format!(r#"{{"pid":{},"exe":"llama-server.exe"}}"#, std::process::id())).unwrap();
        reap_stale(&f, &|_| Some("llama-server.exe".into()), &kill);
        for junk in [r#"{"pid":1,"exe":"x"}"#, r#"{"pid":5,"exe":""}"#, r#"{"pid":"5","exe":"x"}"#, "not json"] {
            fs::write(&f, junk).unwrap();
            reap_stale(&f, &|_| Some("x".into()), &kill);
            assert!(!f.exists());
        }
        reap_stale(&f, &|_| Some("x".into()), &kill); // no file at all
        assert_eq!(*killed.borrow(), vec![4242]);
    }
}
