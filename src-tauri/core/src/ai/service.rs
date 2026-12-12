//! Puts the pieces together for the page: install, start/stop, chat (Local or CLI), idle stop and clean-up.
//! Port of desktop/ai/service.js. Everything slow (network, processes) sits behind the `Backend` trait, so this
//! logic is tested with a fake backend; `RealBackend` wires the real downloader, engine and tools.

use super::catalog::{Catalog, Model};
use super::cli::{self, Detected};
use super::download::{self, UreqFetch};
use super::engine::{self, Conn, Engine, EngineConfig, InstallDeps, Installed, StartOpts};
use super::error::AiError;
use super::hardware::{engine_asset_for, read_hardware, Hardware};
use super::levels::{budget_for, is_level, Budget};
use super::localchat::{self, Chat, Message, Reply};
use super::picker::{estimate_need_bytes, fits, language_fit, recommend as pick_model, Recommendation};
use super::usage::estimate_tokens;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

type Progress<'a> = &'a dyn Fn(u64, u64);

/// Everything that touches the network, a process or the machine.
pub trait Backend: Send + Sync {
    fn hardware(&self) -> Hardware;
    fn free_bytes(&self, dir: &Path) -> Option<u64>;
    fn ensure_engine(&self, data_dir: &Path, hw: &Hardware, catalog: &Catalog, cancel: &AtomicBool, progress: Progress) -> Result<Installed, AiError>;
    fn download_model(&self, m: &Model, dest: &Path, cancel: &AtomicBool, progress: Progress) -> Result<(), AiError>;
    fn engine_start(&self, o: &StartOpts) -> Result<Conn, AiError>;
    fn engine_stop(&self);
    fn engine_running(&self) -> bool;
    /// Called when the engine ends by itself.
    fn on_engine_exit(&self, cb: Box<dyn Fn() + Send + Sync>);
    fn chat_local(&self, conn: &Conn, system: &str, messages: &[Message], max_tokens: u32, json: bool, cancel: &AtomicBool) -> Result<Reply, AiError>;
    fn run_cli(&self, tool_id: &str, prompt: &str, cancel: &AtomicBool) -> Result<Reply, AiError>;
    fn detect_tools(&self) -> Vec<Detected>;
}

pub struct RealBackend {
    engine: Engine,
}

impl RealBackend {
    pub fn new(data_dir: &Path) -> Self {
        let pid_file = data_dir.join("engine.pid");
        RealBackend { engine: Engine::new(EngineConfig::new(Some(pid_file))) }
    }

    fn download(&self, url: &str, dest: &Path, sha256: &str, size: u64, cancel: &AtomicBool, progress: Progress) -> Result<(), AiError> {
        let fetch = UreqFetch::new();
        let free = |d: &Path| crate::settings::service::disk_space(d).map(|(f, _)| f);
        let deps = download::Deps { fetch: &fetch, allowed: &super::catalog::host_allowed, free_bytes: &free, cancel, on_progress: progress };
        download::download_verified(&deps, &download::Request { url, dest, sha256, size_bytes: size })?;
        Ok(())
    }
}

impl Backend for RealBackend {
    fn hardware(&self) -> Hardware {
        read_hardware()
    }
    fn free_bytes(&self, dir: &Path) -> Option<u64> {
        crate::settings::service::disk_space(dir).map(|(f, _)| f)
    }
    fn ensure_engine(&self, data_dir: &Path, hw: &Hardware, catalog: &Catalog, cancel: &AtomicBool, progress: Progress) -> Result<Installed, AiError> {
        let dl = |a: &super::catalog::Asset, dest: &Path| self.download(&a.url, dest, &a.sha256, a.size_bytes, cancel, progress);
        let extract = |archive: &Path, dest: &Path, format: &str| engine::extract_archive(archive, dest, format);
        let sign = |dir: &Path, server: &Path| engine::sign_mac(dir, server);
        engine::ensure_engine(data_dir, hw, catalog, &InstallDeps { download: &dl, extract: &extract, sign: &sign })
    }
    fn download_model(&self, m: &Model, dest: &Path, cancel: &AtomicBool, progress: Progress) -> Result<(), AiError> {
        self.download(m.url.as_deref().unwrap_or(""), dest, m.sha256.as_deref().unwrap_or(""), m.size_bytes, cancel, progress)
    }
    fn engine_start(&self, o: &StartOpts) -> Result<Conn, AiError> {
        self.engine.start(o)
    }
    fn engine_stop(&self) {
        self.engine.stop();
    }
    fn engine_running(&self) -> bool {
        self.engine.running()
    }
    fn on_engine_exit(&self, cb: Box<dyn Fn() + Send + Sync>) {
        self.engine.on_exit(move |_| cb());
    }
    fn chat_local(&self, conn: &Conn, system: &str, messages: &[Message], max_tokens: u32, json: bool, cancel: &AtomicBool) -> Result<Reply, AiError> {
        Ok(localchat::chat_local(&Chat { port: conn.port, token: &conn.token, system, messages, max_tokens, json, timeout: Duration::from_secs(15 * 60) }, cancel)?)
    }
    fn run_cli(&self, tool_id: &str, prompt: &str, cancel: &AtomicBool) -> Result<Reply, AiError> {
        cli::run_cli(&cli::Run::new(tool_id, prompt, cancel))
    }
    fn detect_tools(&self) -> Vec<Detected> {
        cli::detect_tools(None)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub model_id: String,
    pub level: String,
}

impl Choice {
    fn json(&self) -> Value {
        json!({ "modelId": self.model_id, "level": self.level })
    }
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    /// "local" or "cli"
    pub mode: String,
    pub cli_id: Option<String>,
    pub system: String,
    pub messages: Vec<Message>,
    pub max_tokens: u32,
    pub json: bool,
}

#[derive(Default)]
struct State {
    choice: Option<Choice>,
    running: Option<Choice>,
    conn: Option<Conn>,
    install_cancel: Option<Arc<AtomicBool>>,
    chat_cancel: Option<Arc<AtomicBool>>,
    idle_at: Option<Instant>,
    shutting_down: bool,
}

struct Inner {
    data_dir: PathBuf,
    catalog: Catalog,
    backend: Arc<dyn Backend>,
    emit: Arc<dyn Fn(Value) + Send + Sync>,
    idle: Duration,
    progress_gap: Duration,
    last_progress: Mutex<HashMap<String, Instant>>,
    state: Mutex<State>,
    wake: Condvar,
    /// one start at a time: a second call waits for the first and then finds the engine already running
    starting: Mutex<()>,
}

#[derive(Clone)]
pub struct AiService {
    inner: Arc<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn compose_prompt(system: &str, messages: &[Message], json: bool) -> String {
    let turns: Vec<String> = messages.iter().map(|m| format!("{}{}", if m.role == "user" { "Student: " } else { "Tutor: " }, m.text)).collect();
    format!("{system}\n\n{}\n\nTutor:{}", turns.join("\n\n"), if json { "\n\nReply with valid JSON only, nothing else." } else { "" })
}

impl AiService {
    pub fn new(data_dir: PathBuf, catalog: Catalog, backend: Arc<dyn Backend>, emit: Arc<dyn Fn(Value) + Send + Sync>) -> Self {
        Self::with_timing(data_dir, catalog, backend, emit, Duration::from_secs(10 * 60), Duration::from_millis(250))
    }

    pub fn with_timing(data_dir: PathBuf, catalog: Catalog, backend: Arc<dyn Backend>, emit: Arc<dyn Fn(Value) + Send + Sync>, idle: Duration, progress_gap: Duration) -> Self {
        let inner = Arc::new(Inner { data_dir, catalog, backend, emit, idle, progress_gap, last_progress: Mutex::new(HashMap::new()), state: Mutex::new(State::default()), wake: Condvar::new(), starting: Mutex::new(()) });
        let weak: Weak<Inner> = Arc::downgrade(&inner);
        inner.backend.on_engine_exit(Box::new({
            let weak = weak.clone();
            move || {
                if let Some(i) = weak.upgrade() {
                    let mut s = lock(&i.state);
                    s.running = None;
                    s.conn = None;
                }
            }
        }));
        // the idle timer: ends the engine when nobody has asked it anything for a while (no polling: it sleeps until due)
        std::thread::spawn(move || loop {
            let Some(i) = weak.upgrade() else { return };
            let mut s = lock(&i.state);
            if s.shutting_down {
                return;
            }
            match s.idle_at {
                None => {
                    let _ = i.wake.wait_timeout(s, Duration::from_secs(3600));
                }
                Some(at) if Instant::now() >= at => {
                    s.idle_at = None;
                    s.running = None;
                    s.conn = None;
                    drop(s);
                    i.backend.engine_stop();
                }
                Some(at) => {
                    let _ = i.wake.wait_timeout(s, at - Instant::now());
                }
            }
        });
        AiService { inner }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        lock(&self.inner.state)
    }

    fn clear_idle(&self) {
        self.st().idle_at = None;
        self.inner.wake.notify_all();
    }

    fn arm_idle(&self) {
        let mut s = self.st();
        s.idle_at = Some(Instant::now() + self.inner.idle);
        drop(s);
        self.inner.wake.notify_all();
    }

    fn model_file(&self, m: &Model) -> Result<PathBuf, AiError> {
        m.file_name().map(|f| self.inner.data_dir.join("models").join(f)).ok_or_else(|| AiError::bad("That model is not available."))
    }

    fn emit_progress(&self, phase: &str, model_id: &str, done: u64, total: u64) {
        let key = format!("{phase}:{model_id}");
        let finished = total > 0 && done >= total;
        let now = Instant::now();
        let mut last = lock(&self.inner.last_progress);
        if finished || last.get(&key).is_none_or(|t| now.duration_since(*t) >= self.inner.progress_gap) {
            last.insert(key, now);
            drop(last);
            (self.inner.emit)(json!({ "phase": phase, "modelId": model_id, "done": done, "total": total }));
        }
    }

    fn check_level(level: &str) -> Result<(), AiError> {
        if is_level(level) {
            Ok(())
        } else {
            Err(AiError::bad("Unknown power level."))
        }
    }

    fn suggestion(&self, hw: &Hardware, level: &str, language: Option<&str>) -> Value {
        match pick_model(hw, level, language.or(Some("English")), &self.inner.catalog.models) {
            Recommendation::Ok { model, .. } => json!({ "modelId": model.id, "level": level }),
            Recommendation::No { reason, raise_to, .. } => json!({ "modelId": null, "raiseTo": raise_to, "advice": reason }),
        }
    }

    fn check_fits(&self, m: &Model, level: &str) -> Result<(Hardware, Budget), AiError> {
        let hw = self.inner.backend.hardware();
        let b = budget_for(level, &hw).ok_or_else(|| AiError::bad("Unknown power level."))?;
        if hw.total_ram_bytes < m.min_ram_bytes || estimate_need_bytes(m, b.ctx) > b.ram_bytes {
            let s = self.suggestion(&hw, level, None);
            let smaller = s["modelId"].as_str().and_then(|id| self.inner.catalog.by_id(id)).map(|x| x.name.clone());
            let advice = match smaller {
                Some(name) => format!("A smaller model fits: {name}."),
                None => "Raise the power level or use a command-line AI tool.".to_string(),
            };
            return Err(AiError::new("ram", format!("{} needs more memory than the {level} power level allows on this device. {advice}", m.name)).with_suggestion(s));
        }
        Ok((hw, b))
    }

    pub fn get_hardware(&self) -> Value {
        serde_json::to_value(self.inner.backend.hardware()).unwrap_or(Value::Null)
    }

    pub fn recommend(&self, level: &str, language: Option<&str>) -> Result<Value, AiError> {
        Self::check_level(level)?;
        let hw = self.inner.backend.hardware();
        let catalog = &self.inner.catalog;
        let b = budget_for(level, &hw).ok_or_else(|| AiError::bad("Unknown power level."))?;
        let mut out = match pick_model(&hw, level, language, &catalog.models) {
            Recommendation::Ok { model, engine_asset, budget, language_fit, reasons, upgrade } => {
                json!({ "ok": true, "model": model, "engineAsset": engine_asset, "budget": budget, "languageFit": language_fit, "reasons": reasons, "upgrade": upgrade })
            }
            Recommendation::No { reason, suggest, raise_to } => {
                let mut v = json!({ "ok": false, "reason": reason, "suggest": suggest });
                if let Some(r) = raise_to {
                    v["raiseTo"] = json!(r);
                }
                v
            }
        };
        // the page lets the student choose another model, so it gets every enabled one with a plain fits flag (no internal fields)
        let mut models: Vec<Value> = catalog
            .models
            .iter()
            .filter(|m| m.enabled)
            .map(|m| {
                json!({ "id": m.id, "name": m.name, "params": m.params, "sizeBytes": m.size_bytes, "line": m.line, "tier": m.tier,
                    "license": { "name": m.license.name, "url": m.license.url }, "fit": language_fit(m, language), "fits": fits(m, &hw, &b) })
            })
            .collect();
        // models no normal PC can run are listed too, so the student sees why they are not offered
        for m in catalog.models.iter().filter(|x| x.list_only) {
            models.push(json!({ "id": m.id, "name": m.name, "params": m.params, "sizeBytes": null, "line": m.line, "tier": m.tier,
                "license": { "name": m.license.name, "url": m.license.url }, "fit": language_fit(m, language), "fits": false, "tooBig": true, "needs": m.needs }));
        }
        out["models"] = Value::Array(models);
        Ok(out)
    }

    pub fn local_status(&self) -> Value {
        let hw = self.inner.backend.hardware();
        let catalog = &self.inner.catalog;
        let mut installed = Vec::new();
        for m in catalog.models.iter().filter(|m| !m.list_only) {
            if let Ok(f) = self.model_file(m) {
                if let Ok(meta) = fs::metadata(&f) {
                    if meta.is_file() {
                        installed.push(json!({ "modelId": m.id, "sizeBytes": meta.len() }));
                    }
                }
            }
        }
        let engine_installed = engine_asset_for(&hw).is_some_and(|a| engine::engine_dir(&self.inner.data_dir).join(&catalog.engine.tag).join(a).join("installed.json").exists());
        let _ = fs::create_dir_all(&self.inner.data_dir);
        let disk_free = self.inner.backend.free_bytes(&self.inner.data_dir).unwrap_or(0);
        let running = self.st().running.as_ref().map(Choice::json);
        json!({ "installed": installed, "engineInstalled": engine_installed, "running": running, "diskFreeBytes": disk_free })
    }

    pub fn install(&self, model_id: &str, level: &str) -> Result<Value, AiError> {
        let m = self.inner.catalog.downloadable(model_id).filter(|m| m.enabled).ok_or_else(|| AiError::bad("That model is not available."))?;
        Self::check_level(level)?;
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut s = self.st();
            if s.install_cancel.is_some() {
                return Err(AiError::bad("A download is already running."));
            }
            s.install_cancel = Some(cancel.clone());
        }
        let result = (|| {
            let (hw, _) = self.check_fits(m, level)?;
            let id = m.id.as_str();
            self.inner.backend.ensure_engine(&self.inner.data_dir, &hw, &self.inner.catalog, &cancel, &|d, t| self.emit_progress("engine", id, d, t))?;
            self.inner.backend.download_model(m, &self.model_file(m)?, &cancel, &|d, t| self.emit_progress("model", id, d, t))?;
            self.st().choice = Some(Choice { model_id: m.id.clone(), level: level.into() });
            Ok(json!({ "modelId": m.id }))
        })();
        self.st().install_cancel = None;
        result
    }

    pub fn cancel_install(&self) {
        if let Some(c) = &self.st().install_cancel {
            c.store(true, Ordering::SeqCst);
        }
    }

    pub fn stop(&self) {
        self.clear_idle();
        {
            let mut s = self.st();
            s.running = None;
            s.conn = None;
        }
        self.inner.backend.engine_stop();
    }

    pub fn start(&self, model_id: &str, level: &str) -> Result<Value, AiError> {
        let _one_at_a_time = lock(&self.inner.starting);
        self.start_now(model_id, level)
    }

    fn start_now(&self, model_id: &str, level: &str) -> Result<Value, AiError> {
        let m = self.inner.catalog.downloadable(model_id).filter(|m| m.enabled).ok_or_else(|| AiError::bad("That model is not available."))?;
        Self::check_level(level)?;
        let file = self.model_file(m)?;
        if !file.exists() {
            return Err(AiError::bad("That model is not installed yet."));
        }
        let want = Choice { model_id: m.id.clone(), level: level.into() };
        if self.st().running.as_ref() == Some(&want) && self.inner.backend.engine_running() {
            return Ok(json!({ "running": want.json() }));
        }
        // another model or level: end the running engine first, so its own memory is not counted against the new one
        if self.st().running.is_some() || self.inner.backend.engine_running() {
            self.stop();
        }
        let (hw, _) = self.check_fits(m, level)?; // free memory is read again every time
        let never = AtomicBool::new(false);
        let installed = self.inner.backend.ensure_engine(&self.inner.data_dir, &hw, &self.inner.catalog, &never, &|_, _| {})?;
        let conn = self.inner.backend.engine_start(&StartOpts { server_path: &installed.server_path, model_path: &file, level, hardware: &hw }).inspect_err(|_| {
            let mut s = self.st();
            s.running = None;
            s.conn = None;
        })?;
        let mut s = self.st();
        s.conn = Some(conn);
        s.running = Some(want.clone());
        s.choice = Some(want.clone());
        Ok(json!({ "running": want.json() }))
    }

    fn ensure_running(&self) -> Result<(), AiError> {
        if self.st().running.is_some() && self.inner.backend.engine_running() {
            return Ok(());
        }
        let Some(choice) = self.st().choice.clone() else {
            return Err(AiError::bad("Choose and install a model first, on the Local screen."));
        };
        match self.start(&choice.model_id, &choice.level) {
            Ok(_) => Ok(()),
            Err(e) if e.kind == "ram" || e.kind == "bad" => Err(e),
            Err(e) => Err(AiError::engine(format!("The local AI could not be restarted. {}", e.message))),
        }
    }

    pub fn chat(&self, req: &ChatRequest) -> Result<Reply, AiError> {
        if self.st().shutting_down {
            return Err(AiError::bad("The app is closing."));
        }
        if req.mode != "local" && req.mode != "cli" {
            return Err(AiError::bad("Unknown AI source."));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut s = self.st();
            if s.chat_cancel.is_some() {
                return Err(AiError::bad("The AI is still answering the last question."));
            }
            s.chat_cancel = Some(cancel.clone());
        }
        self.clear_idle();
        let result = self.chat_inner(req, &cancel);
        let mut s = self.st();
        s.chat_cancel = None;
        let arm = s.running.is_some() && !s.shutting_down;
        drop(s);
        if arm {
            self.arm_idle();
        }
        result
    }

    fn chat_inner(&self, req: &ChatRequest, cancel: &AtomicBool) -> Result<Reply, AiError> {
        if req.mode == "cli" {
            let id = req.cli_id.as_deref().unwrap_or("");
            return self.inner.backend.run_cli(id, &compose_prompt(&req.system, &req.messages, req.json), cancel);
        }
        self.ensure_running()?;
        let (running, conn) = {
            let s = self.st();
            (s.running.clone(), s.conn.clone())
        };
        let (Some(running), Some(conn)) = (running, conn) else { return Err(AiError::engine("The local AI stopped unexpectedly. Send your message again to restart it.")) };
        let b = budget_for(&running.level, &self.inner.backend.hardware()).ok_or_else(|| AiError::bad("Unknown power level."))?;
        let input = estimate_tokens(&req.system) + req.messages.iter().map(|m| estimate_tokens(&m.text)).sum::<u64>();
        // the page may ask for more answer than fits; the answer allowance shrinks, the question is never cut
        let room = b.ctx as i64 - input as i64 - 64;
        if room < 256 {
            return Err(AiError::bad(format!("This conversation is too long for the {} power level. Start a new chat, or choose a higher level.", running.level)));
        }
        let max_tokens = (req.max_tokens as i64).min(room) as u32;
        self.inner.backend.chat_local(&conn, &req.system, &req.messages, max_tokens, req.json, cancel).map_err(|e| {
            if !self.inner.backend.engine_running() && e.kind != "cancelled" {
                let mut s = self.st();
                s.running = None;
                s.conn = None;
                return AiError::engine("The local AI stopped unexpectedly. Send your message again to restart it.");
            }
            e
        })
    }

    pub fn cancel_chat(&self) {
        if let Some(c) = &self.st().chat_cancel {
            c.store(true, Ordering::SeqCst);
        }
    }

    pub fn remove(&self, model_id: &str) -> Result<Value, AiError> {
        let m = self.inner.catalog.downloadable(model_id).ok_or_else(|| AiError::bad("That model is not known."))?;
        if self.st().running.as_ref().is_some_and(|r| r.model_id == m.id) {
            self.stop();
        }
        let f = self.model_file(m)?;
        let _ = fs::remove_file(&f);
        let mut part = f.into_os_string();
        part.push(".part");
        let _ = fs::remove_file(PathBuf::from(part));
        Ok(json!({ "modelId": m.id }))
    }

    pub fn remove_all(&self) -> Value {
        self.stop();
        let _ = fs::remove_dir_all(self.inner.data_dir.join("models"));
        let _ = fs::remove_dir_all(engine::engine_dir(&self.inner.data_dir));
        self.st().choice = None;
        json!({})
    }

    pub fn cli_detect(&self) -> Value {
        serde_json::to_value(self.inner.backend.detect_tools()).unwrap_or(Value::Null)
    }

    /// The program is closing: end any download, answer and the engine.
    pub fn shutdown(&self) {
        {
            let mut s = self.st();
            s.shutting_down = true;
            s.idle_at = None;
            s.running = None;
            s.conn = None;
            for c in [&s.install_cancel, &s.chat_cancel].into_iter().flatten() {
                c.store(true, Ordering::SeqCst);
            }
        }
        self.inner.wake.notify_all();
        self.inner.backend.engine_stop();
    }
}

/// Settings removes files through this: the AI engine ends first, so nothing holds the files open.
pub struct AiHandlers {
    pub files: crate::settings::handlers::DirHandlers,
    pub ai: AiService,
}

impl crate::settings::storage::Handlers for AiHandlers {
    fn remove_ai_model(&self, id: &str) -> Result<(), String> {
        self.ai.remove(id).map(|_| ()).map_err(|e| e.message)
    }
    fn remove_ai_engine(&self) -> Result<(), String> {
        self.ai.stop();
        self.files.remove_ai_engine()
    }
    fn remove_voice_pack(&self, id: &str) -> Result<(), String> {
        self.files.remove_voice_pack(id)
    }
    fn remove_listen_pack(&self, id: &str) -> Result<(), String> {
        self.files.remove_listen_pack(id)
    }
    fn clear_voice_cache(&self) -> Result<(), String> {
        self.files.clear_voice_cache()
    }
}

#[cfg(test)]
mod tests;
