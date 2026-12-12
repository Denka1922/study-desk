//! The voice service the page talks to (through api.rs): which voices are installed, installing and removing them,
//! turning one line of text into a WAV, and turning a recording into words. Two sources of speech: downloaded voice packs,
//! and VoiceStudio if it is running here. Port of desktop/voice/service.js. All blocking; the shell runs it off the UI thread.

use super::cache::{key_for, Cache};
use super::catalog::{platform_key, Catalog, EarsPack, Pack};
use super::ears::RATE;
use super::error::VoiceError;
use super::host::{Host, Request};
use super::install::{self, Backend};
use super::studio::{Studio, StudioState};
use super::worker::Init;
use crate::ai::hardware::Hardware;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const MAX_TEXT: usize = 1000;
const MIN_HEARD: usize = RATE / 4; // a recording is 0.25 s to 2 minutes of 16 kHz sound
const MAX_HEARD: usize = RATE * 120;
const MAX_HEARD_TEXT: usize = 4000;

/// What an install does after the engine (and the silence finder) are in: it gets the cancel flag and a progress callback.
type InstallStep<'a> = dyn Fn(&AtomicBool, &dyn Fn(u64)) -> Result<(), VoiceError> + 'a;

pub struct SpeakArgs {
    /// "pack" or "studio"
    pub source: String,
    pub voice_id: String,
    pub text: String,
    pub speed: f64,
    pub pack_id: String,
    pub lang: String,
}

pub struct Sound {
    pub wav: Vec<u8>,
    pub cached: bool,
}

#[derive(Default)]
struct State {
    installing: Option<(String, Arc<AtomicBool>)>,
    speak: Vec<Arc<AtomicBool>>,
    hear: Vec<Arc<AtomicBool>>,
    studio: StudioState,
}

pub struct VoiceService {
    data_dir: PathBuf,
    catalog: Catalog,
    hw: Hardware,
    backend: Arc<dyn Backend>,
    speaker: Host,
    ears: Host,
    studio: Studio,
    cache: Cache,
    emit: Arc<dyn Fn(Value) + Send + Sync>,
    gap: Duration,
    last_progress: Mutex<Option<Instant>>,
    state: Mutex<State>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn clean_text(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Removes a registered cancel flag when the call ends, however it ends.
struct Registered<'a> {
    svc: &'a VoiceService,
    flag: Arc<AtomicBool>,
    hear: bool,
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        let mut st = lock(&self.svc.state);
        let list = if self.hear { &mut st.hear } else { &mut st.speak };
        list.retain(|f| !Arc::ptr_eq(f, &self.flag));
    }
}

impl VoiceService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(data_dir: PathBuf, catalog: Catalog, hw: Hardware, backend: Arc<dyn Backend>, speaker: Host, ears: Host, studio: Studio, emit: Arc<dyn Fn(Value) + Send + Sync>) -> Self {
        let cache = Cache::new(install::voice_root(&data_dir).join("cache"));
        VoiceService { data_dir, catalog, hw, backend, speaker, ears, studio, cache, emit, gap: Duration::from_millis(250), last_progress: Mutex::new(None), state: Mutex::new(State::default()) }
    }

    pub fn with_progress_gap(mut self, gap: Duration) -> Self {
        self.gap = gap;
        self
    }

    fn available(&self) -> bool {
        platform_key(&self.hw.platform, &self.hw.arch).is_some()
    }

    fn engine_installed(&self) -> bool {
        self.available() && install::engine_installed(&self.data_dir, &self.catalog, &self.hw)
    }

    fn threads(&self) -> i32 {
        ((self.hw.cores / 2).clamp(2, 4)) as i32
    }

    // ---- what the page sees ------------------------------------------------------------------------------------

    fn pack_view(&self, p: &Pack) -> Value {
        json!({
            "id": p.id, "title": p.title, "blurb": p.blurb, "languages": p.languages, "license": p.license, "sizeBytes": p.size_bytes,
            "installed": install::pack_installed(&self.data_dir, &p.id),
            "voices": p.voices.iter().map(|v| json!({ "id": v.id, "name": v.name, "note": v.note })).collect::<Vec<_>>(),
        })
    }

    fn packs_value(&self) -> Value {
        json!({ "packs": self.catalog.packs.iter().map(|p| self.pack_view(p)).collect::<Vec<_>>() })
    }

    fn listen_view(&self, p: &EarsPack) -> Value {
        json!({
            "id": p.id, "title": p.title, "blurb": p.blurb, "languages": p.languages, "license": p.license, "credit": p.credit,
            "sizeBytes": p.size_bytes, "installed": install::pack_installed(&self.data_dir, &p.id),
        })
    }

    fn listen_state(&self) -> Value {
        let list: Vec<&EarsPack> = self.catalog.ears.as_ref().map(|e| e.packs.iter().collect()).unwrap_or_default();
        let views: Vec<Value> = list.iter().map(|p| self.listen_view(p)).collect();
        let any = views.iter().any(|v| v["installed"] == json!(true));
        json!({ "ready": self.engine_installed() && install::vad_installed(&self.data_dir) && any, "packs": views })
    }

    pub fn refresh_studio(&self) -> Value {
        let s = self.studio.detect();
        let v = s.to_value();
        lock(&self.state).studio = s;
        v
    }

    pub fn status(&self) -> Value {
        self.refresh_studio();
        let key = platform_key(&self.hw.platform, &self.hw.arch);
        let engine_bytes = key.and_then(|k| self.catalog.engine.platforms.get(k)).map(|a| a.size_bytes).unwrap_or(0);
        let st = lock(&self.state);
        json!({
            "available": self.available(),
            "engine": { "installed": self.engine_installed(), "sizeBytes": engine_bytes },
            "packs": self.catalog.packs.iter().map(|p| self.pack_view(p)).collect::<Vec<_>>(),
            "listen": self.listen_state(),
            "studio": st.studio.to_value(),
            "installing": st.installing.as_ref().map(|(id, _)| id.clone()).unwrap_or_default(),
        })
    }

    // ---- installing --------------------------------------------------------------------------------------------

    fn progress(&self, pack_id: &str, done: u64, total: u64, force: bool) {
        {
            let mut last = lock(&self.last_progress);
            if !force && last.is_some_and(|t| t.elapsed() < self.gap) {
                return;
            }
            *last = Some(Instant::now());
        }
        (self.emit)(json!({ "packId": pack_id, "done": done, "total": total }));
    }

    /// One install at a time, for voices and listening models alike. `ears` also needs the small shared silence finder.
    fn install_with(&self, pack_id: &str, asset_bytes: u64, ears: bool, run: &InstallStep) -> Result<(), VoiceError> {
        if !self.available() {
            return Err(VoiceError::engine("Offline voices are not available on this device. The built-in device voice still works."));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut st = lock(&self.state);
            if st.installing.is_some() {
                return Err(VoiceError::bad("A voice is already being installed. Wait for it to finish."));
            }
            st.installing = Some((pack_id.to_string(), cancel.clone()));
        }
        let key = platform_key(&self.hw.platform, &self.hw.arch).unwrap_or("");
        let eng_bytes = if self.engine_installed() { 0 } else { self.catalog.engine.platforms.get(key).map(|a| a.size_bytes).unwrap_or(0) };
        let vad_bytes = if ears && !install::vad_installed(&self.data_dir) { self.catalog.ears.as_ref().map(|e| e.vad.size_bytes).unwrap_or(0) } else { 0 };
        let total = eng_bytes + vad_bytes + asset_bytes;
        let id = pack_id.to_string();
        let r = (|| {
            let on_engine = |d: u64| self.progress(&id, d.min(eng_bytes), total, false);
            install::ensure_engine(&self.data_dir, &self.catalog, &self.hw, self.backend.as_ref(), &cancel, &on_engine)?;
            if ears {
                let on_vad = |d: u64| self.progress(&id, eng_bytes + d.min(vad_bytes), total, false);
                install::ensure_vad(&self.data_dir, &self.catalog, self.backend.as_ref(), &cancel, &on_vad)?;
            }
            let base = eng_bytes + vad_bytes;
            run(&cancel, &|d| self.progress(&id, base + d, total, false))?;
            self.progress(&id, total, total, true);
            Ok(())
        })();
        lock(&self.state).installing = None;
        r
    }

    pub fn install(&self, pack_id: &str) -> Result<Value, VoiceError> {
        let pack = self.catalog.pack(pack_id).ok_or_else(|| VoiceError::bad("That voice is not in the list."))?;
        let bytes = if install::pack_installed(&self.data_dir, &pack.id) { 0 } else { pack.size_bytes };
        self.install_with(&pack.id, bytes, false, &|cancel, progress| install::ensure_pack(&self.data_dir, pack, self.backend.as_ref(), cancel, progress).map(|_| ()))?;
        Ok(self.packs_value())
    }

    pub fn listen_install(&self, pack_id: &str) -> Result<Value, VoiceError> {
        let pack = self.catalog.ears_pack(pack_id).ok_or_else(|| VoiceError::bad("That listening model is not in the list."))?;
        let bytes = if install::pack_installed(&self.data_dir, &pack.id) { 0 } else { pack.size_bytes };
        self.install_with(&pack.id, bytes, true, &|cancel, progress| install::ensure_ears_pack(&self.data_dir, pack, self.backend.as_ref(), cancel, progress).map(|_| ()))?;
        Ok(json!({ "listen": self.listen_state() }))
    }

    pub fn cancel_install(&self) -> Value {
        if let Some((_, c)) = &lock(&self.state).installing {
            c.store(true, Ordering::SeqCst);
        }
        json!({})
    }

    // ---- removing ----------------------------------------------------------------------------------------------

    pub fn remove(&self, pack_id: &str) -> Result<Value, VoiceError> {
        let pack = self.catalog.pack(pack_id).ok_or_else(|| VoiceError::bad("That voice is not in the list."))?;
        if self.speaker.loaded() == pack.id {
            self.speaker.stop();
        }
        let _ = std::fs::remove_dir_all(install::pack_dir(&self.data_dir, &pack.id));
        Ok(self.packs_value())
    }

    pub fn listen_remove(&self, pack_id: &str) -> Result<Value, VoiceError> {
        let pack = self.catalog.ears_pack(pack_id).ok_or_else(|| VoiceError::bad("That listening model is not in the list."))?;
        if self.ears.loaded() == pack.id {
            self.ears.stop();
        }
        let _ = std::fs::remove_dir_all(install::pack_dir(&self.data_dir, &pack.id));
        Ok(json!({ "listen": self.listen_state() }))
    }

    pub fn remove_all(&self) -> Value {
        self.speaker.stop();
        self.ears.stop();
        let _ = std::fs::remove_dir_all(install::voice_root(&self.data_dir));
        self.packs_value()
    }

    /// For the settings page: stop whatever may hold the files before they are deleted.
    pub fn stop_all(&self) {
        self.speaker.stop();
        self.ears.stop();
    }

    // ---- speaking ----------------------------------------------------------------------------------------------

    fn register(&self, hear: bool) -> Registered<'_> {
        let flag = Arc::new(AtomicBool::new(false));
        let mut st = lock(&self.state);
        if hear { &mut st.hear } else { &mut st.speak }.push(flag.clone());
        Registered { svc: self, flag, hear }
    }

    pub fn speak(&self, a: &SpeakArgs) -> Result<Sound, VoiceError> {
        let text = clean_text(&a.text);
        if text.is_empty() {
            return Err(VoiceError::bad("There is nothing to say."));
        }
        if text.chars().count() > MAX_TEXT {
            return Err(VoiceError::bad("That text is too long to say in one piece."));
        }
        let speed = ((if a.speed.is_finite() && a.speed != 0.0 { a.speed } else { 1.0 }).clamp(0.6, 1.6) * 100.0).round() / 100.0;
        let reg = self.register(false);
        if a.source == "studio" {
            return self.speak_studio(a, &text, speed, &reg.flag);
        }
        let pack = self.catalog.pack(&a.pack_id).ok_or_else(|| VoiceError::bad("That voice is not in the list."))?;
        let voice = pack.voices.iter().find(|v| v.id == a.voice_id).ok_or_else(|| VoiceError::bad("That voice is not in the list."))?;
        let lang = a.lang.to_lowercase();
        let lang = if lang.is_empty() { "en".to_string() } else { lang };
        if !pack.languages.contains(&lang) {
            return Err(VoiceError::bad("This voice does not speak that language. Choose another voice."));
        }
        if !self.engine_installed() || !install::pack_installed(&self.data_dir, &pack.id) {
            return Err(VoiceError::engine("This voice is not installed yet."));
        }
        let key = key_for(&[json!(pack.id), json!(voice.id), json!(lang), json!(speed), json!(text)]);
        if let Some(wav) = self.cache.read(&key) {
            return Ok(Sound { wav, cached: true });
        }
        let paths = install::engine_paths(&self.data_dir, &self.catalog, &self.hw).ok_or_else(|| VoiceError::engine("This voice is not installed yet."))?;
        std::fs::create_dir_all(self.cache.dir()).map_err(|_| VoiceError::new("disk", "The voice could not be saved. Check the free disk space."))?;
        let part = self.cache.part_file(&key);
        let init = Init { mode: "tts".into(), lib_dir: paths.platform_dir, kind: pack.kind.clone(), pack_dir: install::pack_dir(&self.data_dir, &pack.id), threads: self.threads(), vad_model: None, gain: None, context: None };
        let r = self.speaker.request(&pack.id, &init, &Request::Speak { text, sid: voice.sid, speed: speed as f32, lang, out: part.clone() });
        if reg.flag.load(Ordering::SeqCst) && r.is_ok() {
            // stopped just as it finished: the line is thrown away, like a stopped one
            let _ = std::fs::remove_file(&part);
            return Err(VoiceError::cancelled("The voice was stopped."));
        }
        if let Err(e) = r {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        let out = self.cache.file(&key);
        std::fs::rename(&part, &out).map_err(|_| VoiceError::new("disk", "The voice could not be saved. Check the free disk space."))?;
        self.cache.prune();
        let wav = std::fs::read(&out).map_err(|_| VoiceError::engine("The voice made no sound for this text."))?;
        Ok(Sound { wav, cached: false })
    }

    fn speak_studio(&self, a: &SpeakArgs, text: &str, speed: f64, cancel: &AtomicBool) -> Result<Sound, VoiceError> {
        let voice = a.voice_id.as_str();
        let known = {
            let st = lock(&self.state);
            st.studio.found && st.studio.voices.iter().any(|v| v.id == voice)
        };
        if !known {
            return Err(VoiceError::engine("VoiceStudio is not running or does not have that voice."));
        }
        let key = key_for(&[json!("studio"), json!(voice), json!(speed), json!(text)]);
        if let Some(wav) = self.cache.read(&key) {
            return Ok(Sound { wav, cached: true });
        }
        let wav = self.studio.speak(text, voice, speed, cancel)?;
        let _ = self.cache.write(&key, &wav); // the voice still works when the cache cannot be written
        Ok(Sound { wav, cached: false })
    }

    pub fn cancel_speak(&self) -> Value {
        for f in lock(&self.state).speak.iter() {
            f.store(true, Ordering::SeqCst);
        }
        self.speaker.stop();
        json!({})
    }

    // ---- listening ---------------------------------------------------------------------------------------------

    /// Speech to text: a recording (mono, 16 kHz) in, the words out.
    pub fn hear(&self, pack_id: &str, lang: &str, samples: Vec<f32>) -> Result<Value, VoiceError> {
        let pack = self.catalog.ears_pack(pack_id).ok_or_else(|| VoiceError::bad("That listening model is not in the list."))?;
        let lang = lang.to_lowercase();
        if !pack.languages.contains(&lang) {
            return Err(VoiceError::bad("This listening model does not understand that language. Choose another one."));
        }
        if samples.len() < MIN_HEARD {
            return Err(VoiceError::bad("That recording is too short to understand."));
        }
        if samples.len() > MAX_HEARD {
            return Err(VoiceError::bad("That recording is too long. Keep each answer under two minutes."));
        }
        if samples.iter().any(|v| !v.is_finite()) {
            return Err(VoiceError::bad("The recording is not valid."));
        }
        if !self.engine_installed() || !install::vad_installed(&self.data_dir) || !install::pack_installed(&self.data_dir, &pack.id) {
            return Err(VoiceError::engine("This listening model is not installed yet."));
        }
        let paths = install::engine_paths(&self.data_dir, &self.catalog, &self.hw).ok_or_else(|| VoiceError::engine("This listening model is not installed yet."))?;
        let _reg = self.register(true);
        let tune = pack.tune.unwrap_or_default();
        let init = Init {
            mode: "ears".into(),
            lib_dir: paths.platform_dir,
            kind: pack.kind.clone(),
            pack_dir: install::pack_dir(&self.data_dir, &pack.id),
            threads: self.threads(),
            vad_model: Some(install::vad_file(&self.data_dir)),
            gain: tune.gain,
            context: tune.context,
        };
        let r = self.ears.request(&pack.id, &init, &Request::Hear { samples })?;
        let text: String = clean_text(&r.text).chars().take(MAX_HEARD_TEXT).collect();
        Ok(json!({ "text": text.trim() }))
    }

    pub fn cancel_hear(&self) -> Value {
        for f in lock(&self.state).hear.iter() {
            f.store(true, Ordering::SeqCst);
        }
        self.ears.stop();
        json!({})
    }

    pub fn shutdown(&self) {
        self.cancel_install();
        self.stop_all();
    }

    pub fn clear_cache(&self) {
        self.cache.clear();
    }

    /// (speaking helper running, listening helper running)
    pub fn running(&self) -> (bool, bool) {
        (self.speaker.running(), self.ears.running())
    }
}

/// Settings removes voice files through this: the voice helpers end first, so nothing holds the files open.
/// It wraps whatever handlers are already in place (the AI ones).
pub struct VoiceHandlers<H> {
    pub inner: H,
    pub voice: Arc<VoiceService>,
}

impl<H: crate::settings::storage::Handlers> crate::settings::storage::Handlers for VoiceHandlers<H> {
    fn remove_ai_model(&self, id: &str) -> Result<(), String> {
        self.inner.remove_ai_model(id)
    }
    fn remove_ai_engine(&self) -> Result<(), String> {
        self.inner.remove_ai_engine()
    }
    fn remove_voice_pack(&self, id: &str) -> Result<(), String> {
        self.voice.stop_all();
        self.inner.remove_voice_pack(id)
    }
    fn remove_listen_pack(&self, id: &str) -> Result<(), String> {
        self.voice.stop_all();
        self.inner.remove_listen_pack(id)
    }
    fn clear_voice_cache(&self) -> Result<(), String> {
        self.voice.stop_all();
        self.inner.clear_voice_cache()
    }
}

