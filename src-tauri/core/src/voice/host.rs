//! Starts the voice helper process, keeps one model loaded in it, and makes one request at a time. Port of
//! desktop/voice/host.js. The helper is stopped after a quiet while, so a voice that is not used costs no memory or power.

use super::error::VoiceError;
use super::proto::{f32s_to_bytes, read_frame, write_frame, Frame};
use super::worker::Init;
use rand::RngCore;
use serde_json::{json, Value};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What to start: the program and its fixed arguments (the app's own executable with `--voice-worker`). The host adds the
/// port and the token.
pub type WorkerCommand = Box<dyn Fn() -> Command + Send + Sync>;

pub struct HostConfig {
    pub command: WorkerCommand,
    /// "voice" or "listener": used in the words of the errors
    pub noun: &'static str,
    pub failed: &'static str,
    pub slow: &'static str,
    pub start_timeout: Duration,
    pub request_timeout: Duration,
    pub idle: Duration,
}

impl HostConfig {
    pub fn voice(command: WorkerCommand) -> Self {
        HostConfig {
            command,
            noun: "voice",
            failed: "The voice could not read this text.",
            slow: "The voice took too long. Try a shorter text or a lighter voice.",
            start_timeout: Duration::from_secs(120),
            request_timeout: Duration::from_secs(120),
            idle: Duration::from_secs(5 * 60),
        }
    }
    pub fn listener(command: WorkerCommand) -> Self {
        HostConfig { noun: "listener", failed: "The listener could not understand this recording.", slow: "Listening took too long. Try a shorter answer.", ..Self::voice(command) }
    }
}

pub enum Request {
    Speak { text: String, sid: i32, speed: f32, lang: String, out: std::path::PathBuf },
    Hear { samples: Vec<f32> },
}

#[derive(Debug, Clone, Default)]
pub struct Reply {
    pub ms: u64,
    pub seconds: f64,
    pub text: String,
}

enum Incoming {
    Msg(Frame),
    Closed,
}

struct Live {
    key: String,
    write: TcpStream,
    rx: Receiver<Incoming>,
    alive: Arc<AtomicBool>,
    next_id: u64,
}

struct IdleState {
    due: Option<Instant>,
    quit: bool,
}

struct Inner {
    cfg: HostConfig,
    /// held by the request that is running; the next one waits here (one request at a time)
    run: Mutex<Option<Live>>,
    /// the process, kept apart so `stop` can end it while a request is waiting for its answer
    child: Mutex<Option<Child>>,
    loaded: Mutex<String>,
    /// the "still running" flag of the current helper, so ending it is seen at once (the reader thread notices later)
    cur_alive: Mutex<Option<Arc<AtomicBool>>>,
    gen: AtomicU64,
    idle: Mutex<IdleState>,
    wake: Condvar,
}

pub struct Host {
    inner: Arc<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn kill_child(&self) {
        let c = lock(&self.child).take();
        lock(&self.loaded).clear();
        if let Some(a) = lock(&self.cur_alive).take() {
            a.store(false, Ordering::SeqCst);
        }
        if let Some(mut c) = c {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn stopped(&self) -> VoiceError {
        VoiceError::cancelled(format!("The {} was stopped.", self.cfg.noun))
    }
    fn gone(&self) -> VoiceError {
        VoiceError::engine(format!("The {} engine stopped.", self.cfg.noun))
    }
    fn arm(&self) {
        lock(&self.idle).due = Some(Instant::now() + self.cfg.idle);
        self.wake.notify_all();
    }
    fn disarm(&self) {
        lock(&self.idle).due = None;
    }
}

fn token() -> String {
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn spawn_reader(mut s: TcpStream, tx: std::sync::mpsc::Sender<Incoming>, alive: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        loop {
            match read_frame(&mut s) {
                Ok(f) => {
                    if tx.send(Incoming::Msg(f)).is_err() {
                        return;
                    }
                }
                Err(_) => {
                    alive.store(false, Ordering::SeqCst);
                    let _ = tx.send(Incoming::Closed);
                    return;
                }
            }
        }
    });
}

fn lib_path_var() -> Option<&'static str> {
    if cfg!(windows) {
        None
    } else if cfg!(target_os = "macos") {
        Some("DYLD_LIBRARY_PATH")
    } else {
        Some("LD_LIBRARY_PATH")
    }
}

impl Host {
    pub fn new(cfg: HostConfig) -> Host {
        let inner = Arc::new(Inner {
            cfg,
            run: Mutex::new(None),
            child: Mutex::new(None),
            loaded: Mutex::new(String::new()),
            cur_alive: Mutex::new(None),
            gen: AtomicU64::new(0),
            idle: Mutex::new(IdleState { due: None, quit: false }),
            wake: Condvar::new(),
        });
        // the idle timer sleeps until it is due; it holds only a weak link, so dropping the host ends it
        let weak = Arc::downgrade(&inner);
        std::thread::spawn(move || loop {
            let Some(i) = weak.upgrade() else { return };
            let mut st = lock(&i.idle);
            if st.quit {
                return;
            }
            match st.due {
                None => {
                    let _ = i.wake.wait_timeout(st, Duration::from_secs(3600));
                }
                Some(due) => {
                    let now = Instant::now();
                    if now >= due {
                        st.due = None;
                        drop(st);
                        i.kill_child();
                    } else {
                        let _ = i.wake.wait_timeout(st, due - now);
                    }
                }
            }
            drop(i);
        });
        Host { inner }
    }

    /// The key of the model that is loaded right now, or an empty string.
    pub fn loaded(&self) -> String {
        lock(&self.inner.loaded).clone()
    }

    pub fn running(&self) -> bool {
        lock(&self.inner.child).is_some()
    }

    /// Ends the helper and cancels everything waiting for it.
    pub fn stop(&self) {
        self.inner.gen.fetch_add(1, Ordering::SeqCst);
        self.inner.disarm();
        self.inner.kill_child();
    }

    fn start(&self, key: &str, init: &Init, my_gen: u64) -> Result<Live, VoiceError> {
        let i = &self.inner;
        let noun = i.cfg.noun;
        let could_not = || VoiceError::engine(format!("The {noun} engine could not start."));
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| could_not())?;
        let port = listener.local_addr().map_err(|_| could_not())?.port();
        let tok = token();
        let mut cmd = (i.cfg.command)();
        cmd.arg(port.to_string()).arg(&tok).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Some(var) = lib_path_var() {
            let old = std::env::var_os(var).unwrap_or_default();
            let mut paths = vec![init.lib_dir.clone()];
            paths.extend(std::env::split_paths(&old));
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env(var, joined);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // no console window
        }
        let child = cmd.spawn().map_err(|_| could_not())?;
        *lock(&i.child) = Some(child);
        *lock(&i.loaded) = key.to_string();
        if i.gen.load(Ordering::SeqCst) != my_gen {
            i.kill_child();
            return Err(i.stopped());
        }
        let deadline = Instant::now() + i.cfg.start_timeout;
        listener.set_nonblocking(true).map_err(|_| could_not())?;
        let stream = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    let exited = lock(&i.child).as_mut().is_none_or(|c| c.try_wait().map(|s| s.is_some()).unwrap_or(true));
                    if exited || Instant::now() > deadline {
                        let stopped = i.gen.load(Ordering::SeqCst) != my_gen;
                        i.kill_child();
                        return Err(if stopped { i.stopped() } else if exited { could_not() } else { VoiceError::new("engine", format!("The {noun} took too long to start. Try again.")) });
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(_) => {
                    i.kill_child();
                    return Err(could_not());
                }
            }
        };
        stream.set_nonblocking(false).map_err(|_| could_not())?;
        let _ = stream.set_nodelay(true);
        let mut read = stream.try_clone().map_err(|_| could_not())?;
        // the first message must carry our token: only the process we started may talk to us
        let _ = read.set_read_timeout(Some(Duration::from_secs(10)));
        let hello = read_frame(&mut read);
        let _ = read.set_read_timeout(None);
        if !matches!(&hello, Ok(f) if f.head.get("type").and_then(|t| t.as_str()) == Some("hello") && f.head.get("token").and_then(|t| t.as_str()) == Some(tok.as_str())) {
            i.kill_child();
            return Err(could_not());
        }
        let (tx, rx) = channel();
        let alive = Arc::new(AtomicBool::new(true));
        spawn_reader(read, tx, alive.clone());
        *lock(&i.cur_alive) = Some(alive.clone());
        let mut live = Live { key: key.to_string(), write: stream, rx, alive, next_id: 1 };
        let mut head = serde_json::to_value(init).map_err(|_| could_not())?;
        head["type"] = json!("init");
        if write_frame(&mut live.write, &head, &[]).is_err() {
            i.kill_child();
            return Err(could_not());
        }
        match live.rx.recv_timeout(i.cfg.start_timeout) {
            Ok(Incoming::Msg(f)) if f.head.get("type").and_then(|t| t.as_str()) == Some("ready") => Ok(live),
            Ok(Incoming::Msg(f)) => {
                i.kill_child();
                Err(VoiceError::engine(f.head.get("message").and_then(|m| m.as_str()).filter(|m| !m.is_empty()).map(str::to_string).unwrap_or_else(|| format!("The {noun} engine could not start."))))
            }
            Ok(Incoming::Closed) | Err(RecvTimeoutError::Disconnected) => {
                let stopped = i.gen.load(Ordering::SeqCst) != my_gen;
                i.kill_child();
                Err(if stopped { i.stopped() } else { VoiceError::engine(format!("The {noun} engine stopped while starting.")) })
            }
            Err(RecvTimeoutError::Timeout) => {
                i.kill_child();
                Err(VoiceError::engine(format!("The {noun} took too long to start. Try again.")))
            }
        }
    }

    /// Runs one request. `key` names the model; a different key replaces the loaded model.
    pub fn request(&self, key: &str, init: &Init, req: &Request) -> Result<Reply, VoiceError> {
        let i = &self.inner;
        let my_gen = i.gen.load(Ordering::SeqCst); // a stop() after this request was queued cancels it
        let mut slot = lock(&i.run);
        if i.gen.load(Ordering::SeqCst) != my_gen {
            return Err(i.stopped());
        }
        i.disarm(); // never end the helper in the middle of a request
        let usable = matches!(&*slot, Some(l) if l.key == key && l.alive.load(Ordering::SeqCst));
        if !usable {
            *slot = None;
            i.kill_child();
            *slot = Some(self.start(key, init, my_gen)?);
        }
        let live = slot.as_mut().expect("a live helper was just made");
        let id = live.next_id;
        live.next_id += 1;
        let sent = match req {
            Request::Speak { text, sid, speed, lang, out } => write_frame(&mut live.write, &json!({"type": "speak", "id": id, "text": text, "sid": sid, "speed": speed, "lang": lang, "out": out}), &[]),
            Request::Hear { samples } => write_frame(&mut live.write, &json!({"type": "hear", "id": id}), &f32s_to_bytes(samples)),
        };
        let result = if sent.is_err() {
            Err(if i.gen.load(Ordering::SeqCst) != my_gen { i.stopped() } else { i.gone() })
        } else {
            self.await_reply(live, id, my_gen)
        };
        if result.is_err() && !live.alive.load(Ordering::SeqCst) {
            *slot = None; // the helper is gone or was stopped: the next request starts a fresh one
        }
        if lock(&i.child).is_some() {
            i.arm();
        }
        result
    }

    fn await_reply(&self, live: &mut Live, id: u64, my_gen: u64) -> Result<Reply, VoiceError> {
        let i = &self.inner;
        let deadline = Instant::now() + i.cfg.request_timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match live.rx.recv_timeout(left) {
                Ok(Incoming::Msg(f)) => {
                    if f.head.get("id").and_then(|v| v.as_u64()) != Some(id) {
                        continue; // an answer to something that already gave up
                    }
                    return match f.head.get("type").and_then(|t| t.as_str()) {
                        Some("done") => Ok(Reply {
                            ms: f.head.get("ms").and_then(Value::as_u64).unwrap_or(0),
                            seconds: f.head.get("seconds").and_then(Value::as_f64).unwrap_or(0.0),
                            text: f.head.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                        }),
                        _ => Err(VoiceError::engine(f.head.get("message").and_then(|m| m.as_str()).filter(|m| !m.is_empty()).map(str::to_string).unwrap_or_else(|| i.cfg.failed.to_string()))),
                    };
                }
                Ok(Incoming::Closed) | Err(RecvTimeoutError::Disconnected) => {
                    live.alive.store(false, Ordering::SeqCst);
                    let stopped = i.gen.load(Ordering::SeqCst) != my_gen;
                    i.kill_child();
                    return Err(if stopped { i.stopped() } else { i.gone() });
                }
                Err(RecvTimeoutError::Timeout) => {
                    live.alive.store(false, Ordering::SeqCst);
                    i.kill_child();
                    return Err(VoiceError::new("timeout", i.cfg.slow));
                }
            }
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        lock(&self.inner.idle).quit = true;
        self.inner.wake.notify_all();
        self.inner.kill_child();
    }
}

/// The app's own program as the helper: `<this program> --voice-worker`.
pub fn current_exe_worker() -> WorkerCommand {
    Box::new(|| {
        let exe = std::env::current_exe().unwrap_or_else(|_| "study-desk".into());
        let mut c = Command::new(exe);
        c.arg("--voice-worker");
        c
    })
}
