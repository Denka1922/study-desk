//! The sherpa-onnx engine, called through its C library (the same files the Electron version loaded through Node).
//! `structs.rs` is generated from the library's own header by scripts/gen-sherpa-sys.py, and a test checks every size
//! against the numbers the C compiler gives for that header, so a wrong layout cannot slip in unnoticed.

#[allow(clippy::all)]
mod structs;

use super::ears::{Tune, RATE};
use libloading::Library;
use std::ffi::{c_void, CStr, CString};
use std::os::raw::c_char;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use structs::*;

/// The version the layout was generated from. The engine download is pinned to it by the catalog.
pub const SHERPA_VERSION: &str = "2.0.2";

#[repr(C)]
struct GeneratedAudio {
    samples: *const f32,
    n: i32,
    sample_rate: i32,
}

type Progress = Option<unsafe extern "C" fn(*const f32, i32, f32, *mut c_void) -> i32>;

struct Fns {
    create_tts: unsafe extern "C" fn(*const OfflineTtsConfig) -> *const c_void,
    destroy_tts: unsafe extern "C" fn(*const c_void),
    generate: unsafe extern "C" fn(*const c_void, *const c_char, *const GenerationConfig, Progress, *mut c_void) -> *const GeneratedAudio,
    destroy_audio: unsafe extern "C" fn(*const GeneratedAudio),
    create_rec: unsafe extern "C" fn(*const OfflineRecognizerConfig) -> *const c_void,
    destroy_rec: unsafe extern "C" fn(*const c_void),
    create_stream: unsafe extern "C" fn(*const c_void) -> *const c_void,
    destroy_stream: unsafe extern "C" fn(*const c_void),
    accept_wave: unsafe extern "C" fn(*const c_void, i32, *const f32, i32),
    decode: unsafe extern "C" fn(*const c_void, *const c_void),
    get_result: unsafe extern "C" fn(*const c_void) -> *const OfflineRecognizerResult,
    destroy_result: unsafe extern "C" fn(*const OfflineRecognizerResult),
    create_vad: unsafe extern "C" fn(*const VadModelConfig, f32) -> *const c_void,
    destroy_vad: unsafe extern "C" fn(*const c_void),
    vad_accept: unsafe extern "C" fn(*const c_void, *const f32, i32),
    vad_empty: unsafe extern "C" fn(*const c_void) -> i32,
    vad_front: unsafe extern "C" fn(*const c_void) -> *const SpeechSegment,
    vad_pop: unsafe extern "C" fn(*const c_void),
    vad_flush: unsafe extern "C" fn(*const c_void),
    destroy_segment: unsafe extern "C" fn(*const SpeechSegment),
    version: unsafe extern "C" fn() -> *const c_char,
}

/// The loaded engine. Shared by everything that uses it; the library stays loaded as long as one of them lives.
pub struct Lib {
    f: Fns,
    _libs: Vec<Library>,
}

pub fn lib_file_name() -> &'static str {
    if cfg!(windows) {
        "sherpa-onnx-c-api.dll"
    } else if cfg!(target_os = "macos") {
        "libsherpa-onnx-c-api.dylib"
    } else {
        "libsherpa-onnx-c-api.so"
    }
}

fn open(path: &Path) -> Result<Library, String> {
    #[cfg(windows)]
    let r = unsafe { libloading::os::windows::Library::load_with_flags(path, 0x0000_0008 /* LOAD_WITH_ALTERED_SEARCH_PATH: its neighbours are found next to it */) }.map(Library::from);
    #[cfg(not(windows))]
    let r = unsafe { Library::new(path) };
    r.map_err(|e| format!("could not load {}: {e}", path.display()))
}

/// The onnxruntime library that sits next to the engine, found by name (its file name carries a version on some systems).
fn runtime_file(dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
            let main = n.starts_with("onnxruntime") || n.starts_with("libonnxruntime");
            main && !n.contains("providers") && (n.ends_with(".dll") || n.contains(".so") || n.ends_with(".dylib"))
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

impl Lib {
    /// Loads the engine from the folder that holds `sherpa-onnx-c-api` and onnxruntime.
    pub fn load(dir: &Path) -> Result<Lib, String> {
        let mut libs = Vec::new();
        // onnxruntime first, by its full path, so the engine finds it whatever the system's search rules are
        if let Some(rt) = runtime_file(dir) {
            libs.push(open(&rt)?);
        }
        let main = open(&dir.join(lib_file_name()))?;
        macro_rules! sym {
            ($name:literal) => {
                unsafe { *main.get($name.as_bytes()).map_err(|e| format!("the engine has no {}: {e}", $name))? }
            };
        }
        let f = Fns {
            create_tts: sym!("SherpaOnnxCreateOfflineTts"),
            destroy_tts: sym!("SherpaOnnxDestroyOfflineTts"),
            generate: sym!("SherpaOnnxOfflineTtsGenerateWithConfig"),
            destroy_audio: sym!("SherpaOnnxDestroyOfflineTtsGeneratedAudio"),
            create_rec: sym!("SherpaOnnxCreateOfflineRecognizer"),
            destroy_rec: sym!("SherpaOnnxDestroyOfflineRecognizer"),
            create_stream: sym!("SherpaOnnxCreateOfflineStream"),
            destroy_stream: sym!("SherpaOnnxDestroyOfflineStream"),
            accept_wave: sym!("SherpaOnnxAcceptWaveformOffline"),
            decode: sym!("SherpaOnnxDecodeOfflineStream"),
            get_result: sym!("SherpaOnnxGetOfflineStreamResult"),
            destroy_result: sym!("SherpaOnnxDestroyOfflineRecognizerResult"),
            create_vad: sym!("SherpaOnnxCreateVoiceActivityDetector"),
            destroy_vad: sym!("SherpaOnnxDestroyVoiceActivityDetector"),
            vad_accept: sym!("SherpaOnnxVoiceActivityDetectorAcceptWaveform"),
            vad_empty: sym!("SherpaOnnxVoiceActivityDetectorEmpty"),
            vad_front: sym!("SherpaOnnxVoiceActivityDetectorFront"),
            vad_pop: sym!("SherpaOnnxVoiceActivityDetectorPop"),
            vad_flush: sym!("SherpaOnnxVoiceActivityDetectorFlush"),
            destroy_segment: sym!("SherpaOnnxDestroySpeechSegment"),
            version: sym!("SherpaOnnxGetVersionStr"),
        };
        libs.push(main);
        Ok(Lib { f, _libs: libs })
    }

    pub fn version(&self) -> String {
        unsafe { CStr::from_ptr((self.f.version)()) }.to_string_lossy().into_owned()
    }
}

/// C strings that must outlive the config that points at them.
#[derive(Default)]
struct Strings(Vec<CString>);

impl Strings {
    fn p(&mut self, s: &str) -> *const c_char {
        let c = CString::new(s.replace('\0', "")).unwrap_or_default();
        let ptr = c.as_ptr();
        self.0.push(c); // the heap buffer does not move when the Vec grows
        ptr
    }
    fn path(&mut self, dir: &Path, name: &str) -> *const c_char {
        self.p(&dir.join(name).to_string_lossy())
    }
}

fn zeroed<T>() -> T {
    // every config struct is plain data (pointers, integers, floats), for which all-zero is the empty setting
    unsafe { std::mem::zeroed() }
}

// ---- speaking -----------------------------------------------------------------------------------------------------

pub struct Tts {
    lib: Arc<Lib>,
    ptr: *const c_void,
    kind: String,
}

// The engine object is used from one thread at a time by its owner.
unsafe impl Send for Tts {}

pub struct Spoken {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl Tts {
    pub fn new(lib: Arc<Lib>, kind: &str, dir: &Path, threads: i32) -> Result<Tts, String> {
        let mut s = Strings::default();
        let mut c: OfflineTtsConfig = zeroed();
        match kind {
            "kokoro" => {
                let k = &mut c.model.kokoro;
                k.model = s.path(dir, "model.int8.onnx");
                k.voices = s.path(dir, "voices.bin");
                k.tokens = s.path(dir, "tokens.txt");
                let lex = [dir.join("lexicon-us-en.txt"), dir.join("lexicon-zh.txt")].map(|p| p.to_string_lossy().into_owned()).join(",");
                k.lexicon = s.p(&lex);
                k.length_scale = 1.0;
            }
            "supertonic" => {
                let t = &mut c.model.supertonic;
                t.duration_predictor = s.path(dir, "duration_predictor.int8.onnx");
                t.text_encoder = s.path(dir, "text_encoder.int8.onnx");
                t.vector_estimator = s.path(dir, "vector_estimator.int8.onnx");
                t.vocoder = s.path(dir, "vocoder.int8.onnx");
                t.tts_json = s.path(dir, "tts.json");
                t.unicode_indexer = s.path(dir, "unicode_indexer.bin");
                t.voice_style = s.path(dir, "voice.bin");
            }
            _ => return Err("unknown voice kind".into()),
        }
        c.model.num_threads = threads.max(1);
        c.model.debug = 0;
        c.model.provider = s.p("cpu");
        c.max_num_sentences = 1;
        c.silence_scale = 0.2;
        let ptr = unsafe { (lib.f.create_tts)(&c) };
        if ptr.is_null() {
            return Err("The voice could not be loaded.".into());
        }
        Ok(Tts { lib, ptr, kind: kind.to_string() })
    }

    pub fn generate(&self, text: &str, sid: i32, speed: f32, lang: &str) -> Result<Spoken, String> {
        let mut s = Strings::default();
        let text_c = s.p(text);
        let mut g: GenerationConfig = zeroed();
        g.silence_scale = 0.2;
        g.speed = speed;
        g.sid = sid;
        if self.kind == "supertonic" {
            g.num_steps = 8;
            let extra = serde_json::json!({ "lang": if lang.is_empty() { "en" } else { lang } }).to_string();
            g.extra = s.p(&extra);
        }
        let a = unsafe { (self.lib.f.generate)(self.ptr, text_c, &g, None, std::ptr::null_mut()) };
        if a.is_null() {
            return Err("The voice made no sound for this text.".into());
        }
        let out = unsafe {
            let r = &*a;
            let v = if r.samples.is_null() || r.n <= 0 { Vec::new() } else { std::slice::from_raw_parts(r.samples, r.n as usize).to_vec() };
            let rate = r.sample_rate;
            (self.lib.f.destroy_audio)(a);
            (v, rate)
        };
        if out.0.is_empty() || out.1 <= 0 {
            return Err("The voice made no sound for this text.".into());
        }
        Ok(Spoken { samples: out.0, sample_rate: out.1 as u32 })
    }
}

impl Drop for Tts {
    fn drop(&mut self) {
        unsafe { (self.lib.f.destroy_tts)(self.ptr) }
    }
}

// ---- listening ----------------------------------------------------------------------------------------------------

pub struct Recognizer {
    lib: Arc<Lib>,
    ptr: *const c_void,
}

unsafe impl Send for Recognizer {}

impl Recognizer {
    pub fn new(lib: Arc<Lib>, kind: &str, dir: &Path, threads: i32) -> Result<Recognizer, String> {
        let mut s = Strings::default();
        let mut c: OfflineRecognizerConfig = zeroed();
        c.feat_config.sample_rate = RATE as i32;
        c.feat_config.feature_dim = 80;
        let m = &mut c.model_config;
        match kind {
            "nemo-ctc" => m.nemo_ctc.model = s.path(dir, "model.int8.onnx"),
            // the newer layout only: one encoder and one merged decoder
            "moonshine" => {
                m.moonshine.encoder = s.path(dir, "encoder_model.ort");
                m.moonshine.merged_decoder = s.path(dir, "decoder_model_merged.ort");
            }
            "transducer" => {
                m.transducer.encoder = s.path(dir, "encoder.int8.onnx");
                m.transducer.decoder = s.path(dir, "decoder.int8.onnx");
                m.transducer.joiner = s.path(dir, "joiner.int8.onnx");
                m.model_type = s.p("nemo_transducer");
            }
            _ => return Err("unknown listening model kind".into()),
        }
        m.tokens = s.path(dir, "tokens.txt");
        m.num_threads = threads.max(1);
        m.debug = 0;
        m.provider = s.p("cpu");
        c.decoding_method = s.p("greedy_search");
        c.max_active_paths = 4;
        let ptr = unsafe { (lib.f.create_rec)(&c) };
        if ptr.is_null() {
            return Err("The listening model could not be loaded.".into());
        }
        Ok(Recognizer { lib, ptr })
    }

    /// The words in one stretch of 16 kHz speech.
    pub fn transcribe(&self, samples: &[f32]) -> String {
        let f = &self.lib.f;
        unsafe {
            let stream = (f.create_stream)(self.ptr);
            if stream.is_null() {
                return String::new();
            }
            (f.accept_wave)(stream, RATE as i32, samples.as_ptr(), samples.len() as i32);
            (f.decode)(self.ptr, stream);
            let r = (f.get_result)(stream);
            let text = if r.is_null() || (*r).text.is_null() { String::new() } else { CStr::from_ptr((*r).text).to_string_lossy().into_owned() };
            if !r.is_null() {
                (f.destroy_result)(r);
            }
            (f.destroy_stream)(stream);
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        }
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        unsafe { (self.lib.f.destroy_rec)(self.ptr) }
    }
}

struct Vad<'a> {
    lib: &'a Lib,
    ptr: *const c_void,
}

impl<'a> Vad<'a> {
    /// Finds speech and silence. A pause of half a second ends a sentence; one stretch is never longer than 20 seconds.
    fn new(lib: &'a Lib, model: &Path) -> Result<Vad<'a>, String> {
        let mut s = Strings::default();
        let mut c: VadModelConfig = zeroed();
        c.silero_vad.model = s.p(&model.to_string_lossy());
        c.silero_vad.threshold = 0.5;
        c.silero_vad.min_silence_duration = 0.5;
        c.silero_vad.min_speech_duration = 0.25;
        c.silero_vad.window_size = 512;
        c.silero_vad.max_speech_duration = 20.0;
        c.sample_rate = RATE as i32;
        c.num_threads = 1;
        c.provider = s.p("cpu");
        c.debug = 0;
        let ptr = unsafe { (lib.f.create_vad)(&c, 30.0) };
        if ptr.is_null() {
            return Err("The speech finder could not be loaded.".into());
        }
        Ok(Vad { lib, ptr })
    }

    fn drain(&self, out: &mut Vec<(i64, Vec<f32>)>) {
        let f = &self.lib.f;
        unsafe {
            while (f.vad_empty)(self.ptr) == 0 {
                let seg = (f.vad_front)(self.ptr);
                if !seg.is_null() {
                    let r = &*seg;
                    let v = if r.samples.is_null() || r.n <= 0 { Vec::new() } else { std::slice::from_raw_parts(r.samples, r.n as usize).to_vec() };
                    out.push((r.start, v));
                    (f.destroy_segment)(seg);
                }
                (f.vad_pop)(self.ptr);
            }
        }
    }
}

impl Drop for Vad<'_> {
    fn drop(&mut self) {
        unsafe { (self.lib.f.destroy_vad)(self.ptr) }
    }
}

const CHUNK: usize = 512;

/// Turns a whole recording (mono, 16 kHz) into text: finds each stretch of speech, listens to each, joins the words.
pub fn hear_all(lib: &Lib, rec: &Recognizer, vad_model: &Path, samples: &[f32], tune: Tune) -> Result<String, String> {
    let vad = Vad::new(lib, vad_model)?;
    // a second of quiet at the end, so the last words are always closed off as a finished piece of speech
    let mut x = Vec::with_capacity(samples.len() + RATE);
    x.extend_from_slice(samples);
    x.resize(samples.len() + RATE, 0.0);
    let mut segs = Vec::new();
    for chunk in x.chunks(CHUNK) {
        unsafe { (lib.f.vad_accept)(vad.ptr, chunk.as_ptr(), chunk.len() as i32) };
        vad.drain(&mut segs);
    }
    unsafe { (lib.f.vad_flush)(vad.ptr) };
    vad.drain(&mut segs);
    let mut parts = Vec::new();
    for (start, seg) in segs {
        let t = rec.transcribe(&super::ears::prepare_segment(samples, start, &seg, tune));
        if !t.is_empty() {
            parts.push(t);
        }
    }
    Ok(parts.join(" "))
}

#[cfg(test)]
mod tests;
