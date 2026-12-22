//! The voice tutor: the AI writes a short spoken explanation, a voice reads it, the student answers by typing or
//! speaking. Voices: the device's own (speechSynthesis), downloaded packs and VoiceStudio (desktop program only).
//! Text rules are in `voice_core`. Nothing is recorded or sent anywhere outside this device.

use crate::ai_core::Params;
use crate::aitutor::{self as tutor, Out, Screen, Tutor};
use crate::bridge::{self, BridgeError};
use crate::i18n;
use crate::voice_core::{self as vc, Cfg, Endpoint, Stop, Voice};
use js_sys::{Array, Function, Promise, Reflect};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use wasm_bindgen_futures::{future_to_promise, JsFuture};

const KEY: &str = "study-desk-voice-v1";
const ANSWER_MAX: usize = 1200;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Idle,
    Thinking,
    Speaking,
    Paused,
    Listening,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mic {
    Off,
    Starting,
    Recording,
    Working,
}

#[derive(Clone, Copy)]
pub struct VoiceState {
    pub open: RwSignal<bool>,
    pub phase: RwSignal<Phase>,
    sents: RwSignal<Vec<String>>,
    idx: RwSignal<usize>,
    hist: RwSignal<Vec<(String, String)>>,
    err: RwSignal<String>,
    lang: RwSignal<&'static str>,
    pub course: RwSignal<String>,
    pub lesson: RwSignal<usize>,
    st: RwSignal<Option<Value>>,
    st_err: RwSignal<String>,
    prog: RwSignal<Option<(String, u32)>>,
    answer: RwSignal<String>,
    waiting: RwSignal<bool>,
    cfg: RwSignal<Cfg>,
    mic: RwSignal<Mic>,
    note: RwSignal<String>,
    level: RwSignal<u32>,
    os_tick: RwSignal<u32>,
}

impl VoiceState {
    pub fn new() -> Self {
        let raw = store().and_then(|s| s.get_item(KEY).ok().flatten()).and_then(|r| serde_json::from_str::<Value>(&r).ok());
        VoiceState {
            open: RwSignal::new(false),
            phase: RwSignal::new(Phase::Idle),
            sents: RwSignal::new(vec![]),
            idx: RwSignal::new(0),
            hist: RwSignal::new(vec![]),
            err: RwSignal::new(String::new()),
            lang: RwSignal::new("en"),
            course: RwSignal::new(String::new()),
            lesson: RwSignal::new(0),
            st: RwSignal::new(None),
            st_err: RwSignal::new(String::new()),
            prog: RwSignal::new(None),
            answer: RwSignal::new(String::new()),
            waiting: RwSignal::new(false),
            cfg: RwSignal::new(Cfg::cleaned(raw.as_ref())),
            mic: RwSignal::new(Mic::Off),
            note: RwSignal::new(String::new()),
            level: RwSignal::new(0),
            os_tick: RwSignal::new(0),
        }
    }
}

impl Default for VoiceState {
    fn default() -> Self {
        Self::new()
    }
}

/// The microphone while it is in use.
struct Recording {
    stream: web_sys::MediaStream,
    ctx: web_sys::AudioContext,
    rec: web_sys::MediaRecorder,
    chunks: Rc<RefCell<Vec<web_sys::Blob>>>,
    timer: Option<IntervalHandle>,
    pack: String,
    lang: &'static str,
    started: f64,
    _data: Closure<dyn FnMut(web_sys::BlobEvent)>,
}

thread_local! {
    static RUN: Cell<u32> = const { Cell::new(0) };
    static MIC_RUN: Cell<u32> = const { Cell::new(0) };
    static BUFS: RefCell<HashMap<usize, Promise>> = RefCell::new(HashMap::new());
    static CTX: RefCell<Option<web_sys::AudioContext>> = const { RefCell::new(None) };
    static HALT: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

fn store() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn set_cfg(t: Tutor, f: impl FnOnce(&mut Cfg)) {
    t.voice.cfg.update(f);
    if let Some(s) = store() {
        let _ = s.set_item(KEY, &t.voice.cfg.get_untracked().stored());
    }
}

fn has_bridge() -> bool {
    bridge::has("voice", &["speak"])
}

fn synth() -> Option<web_sys::SpeechSynthesis> {
    let w = web_sys::window()?;
    let has = |n: &str| Reflect::get(&w, &n.into()).is_ok_and(|v| !v.is_undefined() && !v.is_null());
    (has("speechSynthesis") && has("SpeechSynthesisUtterance")).then(|| w.speech_synthesis().ok()).flatten()
}

fn supported() -> bool {
    has_bridge() || synth().is_some()
}

fn sv(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn fv(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn arr(v: Option<&Value>, k: &str) -> Vec<Value> {
    v.and_then(|v| v.get(k)).and_then(Value::as_array).cloned().unwrap_or_default()
}

fn on(v: &Value, k: &str) -> bool {
    v.get(k) == Some(&json!(true))
}

fn codes(p: &Value) -> Vec<String> {
    arr(Some(p), "languages").iter().filter_map(|x| x.as_str().map(String::from)).collect()
}

fn lang_label(t: Tutor, code: &str) -> String {
    let english = vc::lang_name(code).map_or_else(|| code.to_string(), str::to_string);
    if t.lang.get() == "en" {
        return english;
    }
    i18n::languages().into_iter().find(|l| l.code == code).map_or(english, |l| l.native)
}

// ---------- which voices there are ----------

struct Choice {
    value: String,
    label: String,
    disabled: bool,
}

fn os_voices() -> Vec<web_sys::SpeechSynthesisVoice> {
    synth().map(|s| s.get_voices().iter().filter_map(|v| v.dyn_into().ok()).collect()).unwrap_or_default()
}

fn groups(t: Tutor) -> Vec<(String, Vec<Choice>)> {
    let (lang, st) = (t.voice.lang.get(), t.voice.st.get());
    t.voice.os_tick.track();
    let name = if vc::lang_name(lang).is_some() { lang_label(t, lang) } else { t.tr("vc.thisLang") };
    let mut out = vec![];
    for p in arr(st.as_ref(), "packs") {
        let voices = arr(Some(&p), "voices");
        if !on(&p, "installed") || voices.is_empty() {
            continue;
        }
        let ok = codes(&p).iter().any(|c| c == lang);
        let label = format!("{}{}", sv(&p, "title"), if ok { String::new() } else { format!(" ({})", t.trv("vc.noSpeak", &[("name", &name)])) });
        let items = voices.iter().map(|v| { let note = sv(v, "note"); Choice { value: format!("pack:{}:{}", sv(&p, "id"), sv(v, "id")), label: format!("{}{}", sv(v, "name"), if note.is_empty() { String::new() } else { format!(" – {note}") }), disabled: !ok } }).collect();
        out.push((label, items));
    }
    let studio = st.as_ref().and_then(|s| s.get("studio")).cloned().unwrap_or(Value::Null);
    let sv_list = arr(Some(&studio), "voices");
    if on(&studio, "found") && !sv_list.is_empty() {
        out.push(("VoiceStudio".into(), sv_list.iter().map(|v| Choice { value: format!("studio:{}", sv(v, "id")), label: sv(v, "name"), disabled: false }).collect()));
    }
    if synth().is_some() {
        let mut os = os_voices();
        os.sort_by_key(|v| !v.lang().to_lowercase().starts_with(lang));
        let mut items = vec![Choice { value: "os:".into(), label: t.tr("vc.defaultVoice"), disabled: false }];
        items.extend(os.into_iter().take(40).map(|v| { let l = v.lang(); Choice { value: format!("os:{}", v.voice_uri()), label: format!("{}{}", v.name(), if l.is_empty() { String::new() } else { format!(" ({l})") }), disabled: false } }));
        out.push((t.tr("vc.groupDevice"), items));
    }
    out
}

/// The saved voice if it can speak this language, else the first that can.
fn selected(t: Tutor) -> String {
    let want = t.voice.cfg.get().voice;
    let all: Vec<String> = groups(t).into_iter().flat_map(|g| g.1).filter(|c| !c.disabled).map(|c| c.value).collect();
    if all.contains(&want) { want } else { all.into_iter().next().unwrap_or_else(|| "os:".into()) }
}

fn selected_now(t: Tutor) -> Voice {
    vc::parse_voice(&untrack(|| selected(t)))
}

// ---------- sound ----------

fn js_err(kind: &str, message: &str) -> JsValue {
    bridge::to_js(&json!({ "kind": kind, "message": message }))
}

fn audio_ctx() -> Result<web_sys::AudioContext, JsValue> {
    let ctx = match CTX.with(|c| c.borrow().clone()) {
        Some(c) => c,
        None => {
            let c = web_sys::AudioContext::new().map_err(|_| js_err("engine", "This device cannot play the voice."))?;
            CTX.with(|x| *x.borrow_mut() = Some(c.clone()));
            c
        }
    };
    let _ = ctx.resume();
    Ok(ctx)
}

/// The bytes of a sound, however the program handed them over.
fn bytes_of(v: &JsValue) -> Option<js_sys::ArrayBuffer> {
    if let Some(b) = v.dyn_ref::<js_sys::ArrayBuffer>() {
        return Some(b.clone());
    }
    let view = if js_sys::ArrayBuffer::is_view(v) {
        js_sys::Uint8Array::new_with_byte_offset_and_length(&Reflect::get(v, &"buffer".into()).ok()?, Reflect::get(v, &"byteOffset".into()).ok()?.as_f64()? as u32, Reflect::get(v, &"byteLength".into()).ok()?.as_f64()? as u32)
    } else {
        // a Node Buffer that travelled as { type: "Buffer", data: [...] }
        js_sys::Uint8Array::new(&Reflect::get(v, &"data".into()).ok().filter(Array::is_array)?)
    };
    Some(view.slice(0, view.length()).buffer())
}

/// The sound of piece `i`, asked for once.
fn fetch(t: Tutor, i: usize) -> Promise {
    if let Some(p) = BUFS.with(|b| b.borrow().get(&i).cloned()) {
        return p;
    }
    let s = t.voice;
    let text = s.sents.get_untracked().get(i).cloned().unwrap_or_default();
    let (speed, lang, voice) = (s.cfg.get_untracked().speed, s.lang.get_untracked(), selected_now(t));
    let p = future_to_promise(async move {
        let req = match voice {
            Voice::Pack(pack, id) => json!({ "source": "pack", "packId": pack, "voiceId": id, "lang": lang, "text": text, "speed": speed }),
            Voice::Studio(id) => json!({ "source": "studio", "voiceId": id, "text": text, "speed": speed }),
            Voice::Os(_) => return Err(js_err("engine", "That voice is not available.")),
        };
        let r = bridge::call_js("voice", "speak", &bridge::to_js(&req)).await.map_err(|e| js_err(&e.kind, &e.message))?;
        let ab = Reflect::get(&r, &"wav".into()).ok().and_then(|w| bytes_of(&w)).filter(|a| a.byte_length() > 0).ok_or_else(|| js_err("engine", "The voice sent no sound."))?;
        let bad = || js_err("engine", "The voice sent sound the page could not play.");
        JsFuture::from(audio_ctx()?.decode_audio_data(&ab).map_err(|_| bad())?).await.map_err(|_| bad())
    });
    BUFS.with(|b| b.borrow_mut().insert(i, p.clone()));
    p
}

/// A promise that is settled by whoever gets there first: the sound ending, or `halt`.
fn gate() -> (Promise, Function, Function) {
    let mut fns = None;
    let p = Promise::new(&mut |ok, no| fns = Some((ok, no)));
    let (ok, no) = fns.expect("the executor runs at once");
    (p, ok, no)
}

fn say(ok: &Function, value: bool) {
    let _ = ok.call1(&JsValue::NULL, &value.into());
}

/// True when the piece was played to the end, false when it was stopped.
async fn play_buf(buf: web_sys::AudioBuffer) -> Result<bool, JsValue> {
    let ctx = audio_ctx()?;
    let n = ctx.create_buffer_source()?;
    n.set_buffer(Some(&buf));
    n.connect_with_audio_node(&ctx.destination())?;
    let (p, ok, _) = gate();
    let done = ok.clone();
    let ended = Closure::once_into_js(move || say(&done, true));
    let source: web_sys::AudioScheduledSourceNode = n.unchecked_into();
    source.set_onended(Some(ended.unchecked_ref()));
    let node = source.clone();
    HALT.with(|h| {
        *h.borrow_mut() = Some(Box::new(move || {
            node.set_onended(None);
            let _ = node.stop();
            say(&ok, false);
        }))
    });
    source.start()?;
    JsFuture::from(p).await.map(|v| v.is_truthy())
}

async fn os_speak(t: Tutor, text: String, uri: String, run: u32) -> Result<bool, JsValue> {
    TimeoutFuture::wait(50).await;
    if RUN.with(Cell::get) != run {
        return Ok(false);
    }
    let fail = |key: &str| js_err("engine", &i18n::t(&t.lang.get_untracked(), key, &[]));
    let synth = synth().ok_or_else(|| fail("vc.errOsRead"))?;
    let u = web_sys::SpeechSynthesisUtterance::new_with_text(&text).map_err(|_| fail("vc.errOsRead"))?;
    match os_voices().into_iter().find(|v| !uri.is_empty() && v.voice_uri() == uri) {
        Some(v) => {
            u.set_voice(Some(&v));
            u.set_lang(&v.lang());
        }
        None => u.set_lang(t.voice.lang.get_untracked()),
    }
    u.set_rate(t.voice.cfg.get_untracked().speed as f32);
    let (p, ok, no) = gate();
    // a voice that never starts must not leave the card stuck
    let (dead, s2) = (fail("vc.errOsStart"), synth.clone());
    let n2 = no.clone();
    let dog = set_timeout_with_handle(
        move || {
            s2.cancel();
            let _ = n2.call1(&JsValue::NULL, &dead);
        },
        Duration::from_secs(10),
    )
    .ok();
    let stop_dog = move || {
        if let Some(d) = dog {
            d.clear();
        }
    };
    let started = Closure::once_into_js(stop_dog);
    u.set_onstart(Some(started.unchecked_ref()));
    let done = ok.clone();
    let ended = Closure::once_into_js(move || {
        stop_dog();
        say(&done, true);
    });
    u.set_onend(Some(ended.unchecked_ref()));
    let (done, unread) = (ok.clone(), fail("vc.errOsRead"));
    let failed = Closure::once_into_js(move |e: web_sys::SpeechSynthesisErrorEvent| {
        stop_dog();
        use web_sys::SpeechSynthesisErrorCode as C;
        if matches!(e.error(), C::Canceled | C::Interrupted) {
            say(&done, false);
        } else {
            let _ = no.call1(&JsValue::NULL, &unread);
        }
    });
    u.set_onerror(Some(failed.unchecked_ref()));
    HALT.with(|h| {
        *h.borrow_mut() = Some(Box::new(move || {
            stop_dog();
            say(&ok, false);
        }))
    });
    synth.speak(&u);
    let r = JsFuture::from(p).await.map(|v| v.is_truthy());
    drop(u);
    r
}

/// A pause that does not block the page.
struct TimeoutFuture;

impl TimeoutFuture {
    async fn wait(ms: u64) {
        let (p, ok, _) = gate();
        let done = ok.clone();
        if set_timeout_with_handle(move || say(&done, true), Duration::from_millis(ms)).is_err() {
            say(&ok, true);
        }
        let _ = JsFuture::from(p).await;
    }
}

/// Stops whatever is being read.
fn halt(t: Tutor, cancel_synthesis: bool) {
    RUN.with(|r| r.set(r.get().wrapping_add(1)));
    t.voice.waiting.set(false);
    let f = HALT.with(|h| h.borrow_mut().take());
    if let Some(f) = f {
        f();
    }
    if let Some(s) = synth() {
        s.cancel();
    }
    if cancel_synthesis && has_bridge() {
        spawn_local(async {
            let _ = bridge::call("voice", "cancelSpeak", None).await;
        });
    }
}

fn drop_sounds() {
    BUFS.with(|b| b.borrow_mut().clear());
}

/// Reads the pieces from the current one on.
fn play(t: Tutor) {
    let run = RUN.with(|r| {
        r.set(r.get().wrapping_add(1));
        r.get()
    });
    let s = t.voice;
    spawn_local(async move {
        let current = || RUN.with(Cell::get) == run && s.open.get_untracked();
        loop {
            if !current() {
                return;
            }
            let (i, n) = (s.idx.get_untracked(), s.sents.get_untracked().len());
            if i >= n {
                return listen(t);
            }
            let voice = selected_now(t);
            let os = matches!(voice, Voice::Os(_));
            let played = match voice {
                Voice::Os(uri) => os_speak(t, s.sents.get_untracked()[i].clone(), uri, run).await,
                _ => {
                    s.waiting.set(true);
                    let sound = JsFuture::from(fetch(t, i)).await;
                    if !current() {
                        return;
                    }
                    if i + 1 < n {
                        let _ = fetch(t, i + 1); // the next piece gets ready while this one plays
                    }
                    s.waiting.set(false);
                    match sound.and_then(|b| b.dyn_into::<web_sys::AudioBuffer>()) {
                        Ok(b) => play_buf(b).await,
                        Err(e) => {
                            BUFS.with(|c| c.borrow_mut().remove(&i));
                            Err(e)
                        }
                    }
                }
            };
            if !current() {
                return; // stopped or replaced by the student: nothing to report
            }
            match played {
                Ok(true) => s.idx.set(i + 1),
                Ok(false) => return,
                Err(e) => {
                    let e = bridge::from_js(&e);
                    let cancelled = sv(&e, "kind") == "cancelled";
                    let mut msg = if cancelled { t.tr("vc.errStopped") } else { speak_error(t, &sv(&e, "kind"), &sv(&e, "message")) };
                    if !os && !cancelled {
                        msg = format!("{msg} {}", t.tr("vc.errPickOther"));
                    }
                    s.waiting.set(false);
                    s.err.set(msg);
                    return s.phase.set(Phase::Paused);
                }
            }
        }
    });
}

fn speak_error(t: Tutor, kind: &str, message: &str) -> String {
    if kind == "timeout" {
        t.tr("vc.errTimeout")
    } else if message.is_empty() {
        t.tr("vc.errDefault")
    } else {
        message.to_string()
    }
}

fn pack_error(t: Tutor, e: &BridgeError) -> String {
    match e.kind.as_str() {
        "disk" => t.tr("vc.errDisk"),
        "checksum" => t.tr("vc.errChecksum"),
        "network" => t.tr("vc.errNetwork"),
        "timeout" => t.tr("vc.errTimeout"),
        _ if !e.message.is_empty() => e.message.clone(),
        _ => t.tr("vc.errDefault"),
    }
}

/// The student's turn.
fn listen(t: Tutor) {
    let s = t.voice;
    s.phase.set(Phase::Listening);
    let c = s.cfg.get_untracked();
    if c.open_mic && c.mic_ok && can_record() && untrack(|| ready_pack(t)).is_some() && s.answer.get_untracked().is_empty() {
        set_timeout(
            move || {
                if s.open.get_untracked() && s.phase.get_untracked() == Phase::Listening && s.mic.get_untracked() == Mic::Off && s.answer.get_untracked().is_empty() {
                    mic_start(t);
                }
            },
            Duration::from_millis(400),
        );
    }
}

fn say_text(t: Tutor, text: &str) {
    let s = t.voice;
    let pieces = vc::split(&vc::clean(text));
    if pieces.is_empty() {
        s.err.set(t.tr("vc.errNothing"));
        return s.phase.set(idle_or_listening(t));
    }
    let c = t.current();
    halt(t, false);
    s.lang.set(vc::lang_of(c.as_ref().map_or("", |c| c.language.as_str()), &format!("{text} {}", c.as_ref().map_or("", |c| c.topic.as_str()))));
    s.sents.set(pieces);
    s.idx.set(0);
    drop_sounds();
    s.err.set(String::new());
    s.phase.set(Phase::Speaking);
    play(t);
}

fn idle_or_listening(t: Tutor) -> Phase {
    if t.voice.hist.get_untracked().is_empty() { Phase::Idle } else { Phase::Listening }
}

// ---------- asking the AI what to say ----------

fn ask(t: Tutor, mode: &'static str, answer: String) {
    let s = t.voice;
    let Some(c) = t.current() else { return close(t) };
    let Some(lesson) = c.lessons.get(s.lesson.get_untracked()).cloned().flatten() else { return close(t) };
    if t.busy.get_untracked() {
        return s.err.set(t.tr("vc.errBusy"));
    }
    let (prov, id) = (t.settings.get_untracked().provider, c.id.clone());
    s.err.set(String::new());
    s.phase.set(Phase::Thinking);
    let p = Params { topic: c.topic.clone(), level: c.level.clone(), language: c.language.clone(), lesson: tutor::lesson_text(&lesson), mode: mode.into(), history: s.hist.get_untracked(), answer: answer.clone(), ..Default::default() };
    spawn_local(async move {
        let out = tutor::run(t, "speak", p).await;
        if !s.open.get_untracked() || s.course.get_untracked() != id {
            return;
        }
        match out {
            Ok(Out::Text(text)) if !vc::split(&vc::clean(&text)).is_empty() => {
                s.hist.update(|h| {
                    if !answer.is_empty() {
                        h.push(("user".into(), answer.clone()));
                    }
                    h.push(("assistant".into(), text.clone()));
                });
                if !answer.is_empty() {
                    s.answer.set(String::new());
                }
                say_text(t, &text);
            }
            Ok(_) => {
                s.err.set(t.tr("vc.errNothing"));
                s.phase.set(idle_or_listening(t));
            }
            Err(e) => {
                s.phase.set(idle_or_listening(t));
                if e.kind != "stale" {
                    s.err.set(t.error_text(&e, &prov));
                }
            }
        }
    });
}

fn send(t: Tutor) {
    let s = t.voice;
    if s.phase.get_untracked() != Phase::Listening {
        return;
    }
    mic_abort(t, String::new());
    let a: String = s.answer.get_untracked().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(ANSWER_MAX).collect();
    if a.is_empty() {
        return s.err.set(t.tr("vc.errType"));
    }
    ask(t, "reply", a);
}

// ---------- voice packs ----------

async fn load_status(t: Tutor) {
    let s = t.voice;
    if !bridge::has("voice", &["status"]) {
        return s.st.set(None);
    }
    match bridge::call("voice", "status", None).await {
        Ok(v) => {
            let installing = sv(&v, "installing");
            if !installing.is_empty() && s.prog.get_untracked().is_none() {
                s.prog.set(Some((installing, 0)));
            }
            s.st.set(v.is_object().then_some(v));
            s.st_err.set(String::new());
        }
        Err(e) => {
            s.st.set(None);
            s.st_err.set(pack_error(t, &e));
        }
    }
}

fn all_packs(t: Tutor) -> Vec<Value> {
    let st = t.voice.st.get();
    let mut v = arr(st.as_ref(), "packs");
    v.extend(arr(st.as_ref().and_then(|s| s.get("listen")), "packs"));
    v
}

fn engine_missing_bytes(st: Option<&Value>) -> f64 {
    st.and_then(|s| s.get("engine")).filter(|e| !on(e, "installed")).map_or(0.0, |e| fv(e, "sizeBytes"))
}

fn install(t: Tutor, id: String, listening: bool) {
    let s = t.voice;
    let name = if listening { "listenInstall" } else { "install" };
    if s.prog.get_untracked().is_some() || !bridge::has("voice", &[name]) {
        return;
    }
    s.prog.set(Some((id.clone(), 0)));
    s.err.set(String::new());
    let size = untrack(|| all_packs(t)).iter().find(|p| sv(p, "id") == id).map_or(0.0, |p| fv(p, "sizeBytes") + engine_missing_bytes(s.st.get_untracked().as_ref()));
    let lang = t.lang.get_untracked();
    spawn_local(async move {
        let blocked = crate::aisetup::limit_check(&lang, size).await;
        let r = if blocked.is_empty() { bridge::call("voice", name, Some(&json!({ "packId": id }))).await.map(|_| ()) } else { Err(BridgeError { kind: "limit".into(), message: blocked, suggestion: None }) };
        s.prog.set(None);
        let failed = r.is_err();
        if let Err(e) = r {
            if e.kind != "cancelled" {
                s.err.set(pack_error(t, &e));
            }
        }
        load_status(t).await;
        if failed || listening {
            return;
        }
        // a voice that was just downloaded is used when it speaks this language
        let pack = arr(s.st.get_untracked().as_ref(), "packs").into_iter().find(|p| sv(p, "id") == id);
        if let Some(p) = pack.filter(|p| on(p, "installed") && codes(p).iter().any(|c| c == s.lang.get_untracked())) {
            if let Some(v) = arr(Some(&p), "voices").first() {
                let voice = format!("pack:{id}:{}", sv(v, "id"));
                set_cfg(t, |c| c.voice = voice);
            }
        }
    });
}

fn remove(t: Tutor, id: String, listening: bool) {
    let s = t.voice;
    let name = if listening { "listenRemove" } else { "remove" };
    if s.prog.get_untracked().is_some() || !bridge::has("voice", &[name]) {
        return;
    }
    if listening && RECORDING.with(|r| r.borrow().as_ref().is_some_and(|r| r.pack == id)) {
        mic_abort(t, String::new());
    }
    spawn_local(async move {
        if let Err(e) = bridge::call("voice", name, Some(&json!({ "packId": id }))).await {
            return s.err.set(pack_error(t, &e));
        }
        if !listening && s.cfg.get_untracked().voice.starts_with(&format!("pack:{id}:")) {
            set_cfg(t, |c| c.voice.clear());
            drop_sounds();
            if s.phase.get_untracked() == Phase::Speaking {
                halt(t, false);
                s.phase.set(Phase::Paused);
            }
        }
        load_status(t).await;
    });
}

// ---------- speaking the answer (desktop program only) ----------

fn can_record() -> bool {
    let w = web_sys::window();
    let has = w.as_ref().is_some_and(|w| Reflect::get(w, &"MediaRecorder".into()).is_ok_and(|v| v.is_function()));
    has && bridge::has("voice", &["hear"]) && w.is_some_and(|w| w.navigator().media_devices().is_ok_and(|m| Reflect::get(&m, &"getUserMedia".into()).is_ok_and(|f| f.is_function())))
}

fn listen_packs(t: Tutor) -> Vec<Value> {
    arr(t.voice.st.get().as_ref().and_then(|s| s.get("listen")), "packs")
}

fn pack_for(t: Tutor, installed: bool) -> Option<Value> {
    let lang = t.voice.lang.get();
    listen_packs(t).into_iter().find(|p| on(p, "installed") == installed && codes(p).iter().any(|c| c == lang))
}

fn ready_pack(t: Tutor) -> Option<Value> {
    pack_for(t, true)
}

fn gum_error(t: Tutor, name: &str) -> String {
    t.tr(match name {
        "NotFoundError" | "OverconstrainedError" => "vm.errNone",
        "NotReadableError" | "AbortError" => "vm.errBusy",
        "NotAllowedError" | "SecurityError" => "vm.errDenied",
        _ => "vm.errStart",
    })
}

fn error_name(e: &JsValue) -> String {
    Reflect::get(e, &"name".into()).ok().and_then(|n| n.as_string()).unwrap_or_default()
}

fn mic_release() -> Option<Vec<web_sys::Blob>> {
    let r = RECORDING.with(|r| r.borrow_mut().take())?;
    if let Some(timer) = r.timer {
        timer.clear();
    }
    r.rec.set_ondataavailable(None);
    r.rec.set_onstop(None);
    if r.rec.state() != web_sys::RecordingState::Inactive {
        let _ = r.rec.stop();
    }
    for track in r.stream.get_tracks().iter() {
        if let Ok(track) = track.dyn_into::<web_sys::MediaStreamTrack>() {
            track.stop();
        }
    }
    let _ = r.ctx.close();
    let chunks = r.chunks.borrow().clone();
    Some(chunks)
}

/// Stops everything and throws the recording away.
fn mic_abort(t: Tutor, note: String) {
    let s = t.voice;
    let was = s.mic.get_untracked();
    MIC_RUN.with(|r| r.set(r.get().wrapping_add(1)));
    mic_release();
    s.mic.set(Mic::Off);
    s.note.set(note);
    if was == Mic::Working && bridge::has("voice", &["cancelHear"]) {
        spawn_local(async {
            let _ = bridge::call("voice", "cancelHear", None).await;
        });
    }
}

fn mic_start(t: Tutor) {
    let s = t.voice;
    let Some(pack) = untrack(|| ready_pack(t)) else { return };
    if !can_record() || s.mic.get_untracked() != Mic::Off || s.phase.get_untracked() != Phase::Listening || !s.open.get_untracked() {
        return;
    }
    let run = MIC_RUN.with(|r| {
        r.set(r.get().wrapping_add(1));
        r.get()
    });
    s.mic.set(Mic::Starting);
    s.note.set(String::new());
    s.err.set(String::new());
    let pack = sv(&pack, "id");
    spawn_local(async move {
        let got = async {
            let md = web_sys::window().ok_or(JsValue::NULL)?.navigator().media_devices()?;
            let c = web_sys::MediaStreamConstraints::new();
            c.set_audio(&bridge::to_js(&json!({ "echoCancellation": true, "noiseSuppression": true, "autoGainControl": true, "channelCount": 1 })));
            JsFuture::from(md.get_user_media_with_constraints(&c)?).await?.dyn_into::<web_sys::MediaStream>()
        }
        .await;
        let stale = MIC_RUN.with(Cell::get) != run || !s.open.get_untracked() || s.phase.get_untracked() != Phase::Listening;
        match got {
            Ok(stream) if stale => {
                for track in stream.get_tracks().iter() {
                    if let Ok(track) = track.dyn_into::<web_sys::MediaStreamTrack>() {
                        track.stop();
                    }
                }
            }
            Ok(stream) => {
                if let Err(e) = record(t, stream.clone(), pack) {
                    for track in stream.get_tracks().iter() {
                        if let Ok(track) = track.dyn_into::<web_sys::MediaStreamTrack>() {
                            track.stop();
                        }
                    }
                    mic_abort(t, String::new());
                    s.err.set(gum_error(t, &error_name(&e)));
                    return;
                }
                if !s.cfg.get_untracked().mic_ok {
                    set_cfg(t, |c| c.mic_ok = true);
                }
            }
            Err(_) if stale => {}
            Err(e) => {
                let name = error_name(&e);
                mic_abort(t, String::new());
                s.err.set(gum_error(t, &name));
                if matches!(name.as_str(), "NotAllowedError" | "SecurityError") && s.cfg.get_untracked().mic_ok {
                    set_cfg(t, |c| c.mic_ok = false);
                }
            }
        }
    });
}

fn record(t: Tutor, stream: web_sys::MediaStream, pack: String) -> Result<(), JsValue> {
    let s = t.voice;
    let ctx = web_sys::AudioContext::new()?;
    let _ = ctx.resume();
    let an = ctx.create_analyser()?;
    an.set_fft_size(1024);
    ctx.create_media_stream_source(&stream)?.connect_with_audio_node(&an)?;
    let mime = ["audio/webm;codecs=opus", "audio/ogg;codecs=opus", "audio/mp4"].into_iter().find(|m| web_sys::MediaRecorder::is_type_supported(m));
    let rec = match mime {
        Some(m) => {
            let o = web_sys::MediaRecorderOptions::new();
            o.set_mime_type(m);
            web_sys::MediaRecorder::new_with_media_stream_and_media_recorder_options(&stream, &o)?
        }
        None => web_sys::MediaRecorder::new_with_media_stream(&stream)?,
    };
    let chunks = Rc::new(RefCell::new(Vec::new()));
    let sink = chunks.clone();
    let data = Closure::<dyn FnMut(web_sys::BlobEvent)>::new(move |e: web_sys::BlobEvent| {
        if let Some(b) = e.data().filter(|b| b.size() > 0.0) {
            sink.borrow_mut().push(b);
        }
    });
    rec.set_ondataavailable(Some(data.as_ref().unchecked_ref()));
    rec.start()?;
    let (open_mic, started) = (s.cfg.get_untracked().open_mic, js_sys::Date::now());
    let end = Rc::new(RefCell::new((Endpoint::default(), started)));
    let buf = Rc::new(RefCell::new(vec![0f32; an.fft_size() as usize]));
    let timer = set_interval_with_handle(
        move || {
            if s.mic.get_untracked() != Mic::Recording {
                return;
            }
            let now = js_sys::Date::now();
            let mut b = buf.borrow_mut();
            an.get_float_time_domain_data(&mut b);
            let rms = (b.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / b.len() as f64).sqrt();
            s.level.set((rms * 500.0).round().min(100.0) as u32);
            let why = {
                let mut e = end.borrow_mut();
                let dt = (now - e.1).clamp(0.0, 250.0);
                e.1 = now;
                // by the clock too: a slowed-down timer must not stretch the limit
                if now - started >= vc::MAX_MS { Some(Stop::Limit) } else { e.0.feed(rms, dt) }
            };
            match why {
                Some(Stop::Limit) => mic_stop(t),
                Some(Stop::Quiet) if open_mic => mic_stop(t),
                Some(Stop::Waited) if open_mic => {
                    let note = t.tr("vm.noSpeech");
                    // not from inside the timer it is about to remove
                    set_timeout(move || mic_abort(t, note.clone()), Duration::ZERO);
                }
                _ => {}
            }
        },
        Duration::from_millis(60),
    )
    .ok();
    RECORDING.with(|r| *r.borrow_mut() = Some(Recording { stream, ctx, rec, chunks, timer, pack, lang: s.lang.get_untracked(), started, _data: data }));
    s.level.set(0);
    s.mic.set(Mic::Recording);
    Ok(())
}

/// Stops recording and turns what was said into words.
fn mic_stop(t: Tutor) {
    let s = t.voice;
    if s.mic.get_untracked() != Mic::Recording {
        return;
    }
    s.mic.set(Mic::Working);
    let run = MIC_RUN.with(Cell::get);
    let Some((rec, pack, lang, started)) = RECORDING.with(|r| r.borrow().as_ref().map(|r| (r.rec.clone(), r.pack.clone(), r.lang, r.started))) else { return };
    let (p, ok, _) = gate();
    let done = ok.clone();
    let stopped = Closure::once_into_js(move || say(&done, true));
    rec.set_onstop(Some(stopped.unchecked_ref()));
    if rec.stop().is_err() {
        say(&ok, true);
    }
    spawn_local(async move {
        let _ = JsFuture::from(p).await;
        if MIC_RUN.with(Cell::get) != run {
            return;
        }
        let ms = js_sys::Date::now() - started;
        let chunks = mic_release().unwrap_or_default();
        hear(t, run, chunks, pack, lang, ms).await;
    });
}

/// 16 kHz mono from a recording.
async fn samples(chunks: Vec<web_sys::Blob>) -> Result<Vec<f32>, JsValue> {
    let parts: Array = chunks.iter().map(JsValue::from).collect();
    let blob = web_sys::Blob::new_with_blob_sequence(&parts)?;
    if blob.size() == 0.0 {
        return Ok(vec![]);
    }
    let ab: js_sys::ArrayBuffer = JsFuture::from(blob.array_buffer()).await?.dyn_into()?;
    let o = web_sys::AudioContextOptions::new();
    o.set_sample_rate(vc::RATE);
    let ctx = web_sys::AudioContext::new_with_context_options(&o)?;
    let out = async {
        let buf: web_sys::AudioBuffer = JsFuture::from(ctx.decode_audio_data(&ab)?).await?.dyn_into()?;
        let (n, ch) = (buf.length() as usize, buf.number_of_channels());
        let mut mono = vec![0f32; n];
        for c in 0..ch {
            for (m, x) in mono.iter_mut().zip(buf.get_channel_data(c)?) {
                *m += x / ch as f32;
            }
        }
        Ok::<_, JsValue>(mono)
    }
    .await;
    let _ = ctx.close();
    out
}

async fn hear(t: Tutor, run: u32, chunks: Vec<web_sys::Blob>, pack: String, lang: &'static str, ms: f64) {
    let s = t.voice;
    let current = || MIC_RUN.with(Cell::get) == run;
    let short = |t: Tutor| done(t, t.tr("vm.short"), String::new());
    let sound = samples(chunks).await;
    if !current() {
        return;
    }
    let sound = match sound {
        Ok(x) if (x.len() as f32) < vc::RATE * 0.3 => return short(t),
        Ok(x) => x,
        // a recording that short cannot be decoded
        Err(_) if ms < 1000.0 => return short(t),
        Err(_) => {
            s.mic.set(Mic::Off);
            return s.err.set(t.tr("vm.errUnderstood"));
        }
    };
    let arg = js_sys::Object::new();
    let _ = Reflect::set(&arg, &"packId".into(), &pack.into());
    let _ = Reflect::set(&arg, &"lang".into(), &lang.into());
    let _ = Reflect::set(&arg, &"samples".into(), &js_sys::Float32Array::from(sound.as_slice()));
    let r = bridge::call_js("voice", "hear", &arg).await;
    if !current() {
        return;
    }
    match r {
        Ok(r) => {
            let text = sv(&bridge::from_js(&r), "text").split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                done(t, t.tr("vm.nothing"), String::new());
            } else {
                done(t, t.tr("vm.check"), text);
            }
        }
        Err(e) => {
            s.mic.set(Mic::Off);
            s.note.set(String::new());
            if e.kind != "cancelled" {
                s.err.set(match e.kind.as_str() {
                    "timeout" => t.tr("vm.errLong"),
                    _ if !e.message.is_empty() => e.message.clone(),
                    _ => t.tr("vm.errUnderstood"),
                });
            }
        }
    }
}

/// Puts the words in the answer box, where they can be fixed before sending.
fn done(t: Tutor, note: String, text: String) {
    let s = t.voice;
    s.mic.set(Mic::Off);
    let mut note = note;
    if !text.is_empty() {
        let cur = s.answer.get_untracked();
        let mut next = if cur.is_empty() { text } else { format!("{} {text}", cur.trim_end()) };
        if next.chars().count() > ANSWER_MAX {
            next = next.chars().take(ANSWER_MAX).collect();
            next.truncate(next.rfind(char::is_whitespace).unwrap_or(next.len()));
            note = t.tr("vm.cut");
        }
        s.answer.set(next);
        s.err.set(String::new());
    }
    s.note.set(note);
}

// ---------- the card ----------

fn open(t: Tutor) {
    let s = t.voice;
    if s.open.get_untracked() || !supported() {
        return;
    }
    let Some(c) = t.current() else { return };
    let i = t.lesson_idx.get_untracked();
    if !c.lessons.get(i).is_some_and(Option::is_some) {
        return;
    }
    mic_abort(t, String::new());
    s.sents.set(vec![]);
    s.idx.set(0);
    s.hist.set(vec![]);
    s.err.set(String::new());
    s.answer.set(String::new());
    s.prog.set(None);
    drop_sounds();
    s.course.set(c.id.clone());
    s.lesson.set(i);
    s.lang.set(vc::lang_of(&c.language, &c.topic));
    s.phase.set(Phase::Idle);
    s.open.set(true);
    subscribe_progress(t);
    spawn_local(load_status(t));
    if let Some(synth) = synth() {
        let f = Closure::once_into_js(move || s.os_tick.update(|n| *n += 1));
        synth.set_onvoiceschanged(Some(f.unchecked_ref()));
    }
}

thread_local! {
    static SUBSCRIBED: Cell<bool> = const { Cell::new(false) };
}

fn subscribe_progress(t: Tutor) {
    if SUBSCRIBED.with(Cell::get) || !bridge::has("voice", &["onProgress"]) {
        return;
    }
    let s = t.voice;
    let cb = Closure::<dyn FnMut(JsValue) -> JsValue>::new(move |v: JsValue| {
        let p = bridge::from_js(&v);
        if sv(&p, "phase") == "voice" {
            let (done, total) = (fv(&p, "done"), fv(&p, "total"));
            let pct = if total > 0.0 { (done / total * 100.0).round().clamp(0.0, 100.0) as u32 } else { 0 };
            s.prog.update(|x| {
                if let Some(x) = x {
                    x.1 = pct;
                }
            });
        }
        JsValue::UNDEFINED
    });
    if let Some(sub) = bridge::subscribe("voice", "onProgress", cb) {
        SUBSCRIBED.with(|x| x.set(true));
        std::mem::forget(sub); // one listener for as long as the page lives
    }
}

pub fn close(t: Tutor) {
    let s = t.voice;
    if !s.open.get_untracked() {
        return;
    }
    let thinking = s.phase.get_untracked() == Phase::Thinking;
    s.open.set(false);
    mic_abort(t, String::new());
    halt(t, true);
    drop_sounds();
    if thinking {
        t.cancel();
    }
    if let Some(c) = CTX.with(|c| c.borrow_mut().take()) {
        let _ = c.close();
    }
}

/// Closes the card when the lesson it belongs to is no longer on screen.
pub fn keep_in_step(t: Tutor, on_tutor_page: impl Fn() -> bool + 'static) {
    Effect::new(move |_| {
        let s = t.voice;
        let here = on_tutor_page() && t.screen.get() == Screen::Lesson && t.course_id.get() == Some(s.course.get()) && t.lesson_idx.get() == s.lesson.get();
        if s.open.get_untracked() && !here {
            close(t);
        }
    });
}

pub fn tutor_button(t: Tutor) -> impl IntoView {
    supported().then(|| view! { <button class="btn small vc-open" type="button" aria-haspopup="dialog" on:click=move |_| open(t)>{move || t.tr("ait.voiceTutor")}</button> })
}

/// A voice or speed change takes effect on the piece being read now.
fn restart_piece(t: Tutor) {
    drop_sounds();
    halt(t, true);
    if t.voice.phase.get_untracked() == Phase::Speaking {
        play(t);
    }
}

pub fn card(t: Tutor) -> impl IntoView {
    let s = t.voice;
    view! {
        <Show when=move || s.open.get()>
            {move || card_body(t)}
        </Show>
    }
}

fn card_body(t: Tutor) -> impl IntoView {
    let s = t.voice;
    let answer_box: NodeRef<html::Textarea> = NodeRef::new();
    let card: NodeRef<html::Div> = NodeRef::new();
    Effect::new(move |_| {
        // the cursor follows the turn, but is never taken from somewhere else on the page
        if s.phase.get() == Phase::Listening {
            if let Some(a) = answer_box.get() {
                let free = web_sys::window().and_then(|w| w.document()).and_then(|d| d.active_element()).is_none_or(|e| e.tag_name() == "BODY" || card.get().is_some_and(|c| c.contains(Some(&e))));
                if free {
                    let _ = a.focus();
                }
            }
        }
    });
    let caption = move || match s.phase.get() {
        Phase::Idle => t.tr("vc.capIdle"),
        Phase::Thinking => t.tr("vc.capThinking"),
        Phase::Listening => s.sents.get().last().cloned().unwrap_or_else(|| t.tr("vc.capTurn")),
        _ => s.sents.get().get(s.idx.get()).cloned().unwrap_or_default(),
    };
    let skip = move |_| {
        halt(t, false);
        s.err.set(String::new());
        listen(t);
    };
    let again = move || {
        let _ = audio_ctx(); // sound may only start from a click
        s.err.set(String::new());
        s.phase.set(Phase::Speaking);
        play(t);
    };
    let controls = move || match s.phase.get() {
        Phase::Idle => view! { <button class="btn primary" type="button" on:click=move |_| { let _ = audio_ctx(); ask(t, "start", String::new()); }>{t.tr("ail.startBtn")}</button> }.into_any(),
        Phase::Thinking => view! { <button class="btn" type="button" on:click=move |_| t.cancel()>{t.tr("ait.stop")}</button> }.into_any(),
        Phase::Speaking => view! {
            <button class="btn primary" type="button" on:click=move |_| { s.phase.set(Phase::Paused); halt(t, false); }>{t.tr("vc.pause")}</button>
            <button class="btn" type="button" on:click=skip>{t.tr("ait.stop")}</button>
        }
        .into_any(),
        Phase::Paused => view! {
            <button class="btn primary" type="button" on:click=move |_| again()>{move || if s.err.get().is_empty() { t.tr("vc.resume") } else { t.tr("ail.retry") }}</button>
            <button class="btn" type="button" on:click=skip>{t.tr("ait.stop")}</button>
        }
        .into_any(),
        Phase::Listening => view! {
            <button class="btn" type="button" on:click=move |_| { if !s.sents.get_untracked().is_empty() { s.idx.set(0); again(); } }>{t.tr("vc.replay")}</button>
        }
        .into_any(),
    };
    let form = move || {
        (s.phase.get() == Phase::Listening).then(|| {
            view! {
                <form class="vc-ans" novalidate on:submit=move |e| { e.prevent_default(); send(t); }>
                    {move || mic_part(t)}
                    <label class="field">
                        <span>{t.tr("vc.yourTurn")}</span>
                        <textarea
                            node_ref=answer_box
                            rows="3"
                            maxlength="1200"
                            placeholder=t.tr("vc.ansPh")
                            prop:value=move || s.answer.get()
                            on:input=move |e| s.answer.set(event_target_value(&e))
                            on:keydown=move |e: web_sys::KeyboardEvent| {
                                if e.key() == "Enter" && !e.shift_key() && !e.is_composing() {
                                    e.prevent_default();
                                    send(t);
                                }
                            }
                        ></textarea>
                    </label>
                    <div class="actions"><button class="btn primary" type="submit">{t.tr("vc.send")}</button></div>
                </form>
            }
        })
    };
    let voices = move || {
        let groups = groups(t);
        if groups.is_empty() {
            return view! { <p class="vc-note">{t.tr("vc.noVoice")}</p> }.into_any();
        }
        let cur = selected(t);
        view! {
            <label class="field">
                <span>{t.tr("vc.voice")}</span>
                <select on:change=move |e| { let v = event_target_value(&e); set_cfg(t, |c| c.voice = v); restart_piece(t); }>
                    {groups
                        .into_iter()
                        .map(|(label, items)| {
                            view! {
                                <optgroup label=label>
                                    {items.into_iter().map(|c| { let sel = c.value == cur; view! { <option value=c.value disabled=c.disabled selected=sel>{c.label}</option> } }).collect_view()}
                                </optgroup>
                            }
                        })
                        .collect_view()}
                </select>
            </label>
        }
        .into_any()
    };
    let speed = view! {
        <label class="field">
            <span>{move || t.tr("vc.speed")}</span>
            <select on:change=move |e| {
                if let Ok(v) = event_target_value(&e).parse::<f64>() {
                    set_cfg(t, |c| c.speed = v);
                    restart_piece(t);
                }
            }>
                {vc::SPEEDS.iter().map(|(v, key)| { let n: f64 = v.parse().unwrap_or(1.0); view! { <option value=*v selected=move || s.cfg.get().speed == n>{move || t.tr(key)}</option> } }).collect_view()}
            </select>
        </label>
    };
    view! {
        <div
            class="vc-card"
            role="dialog"
            node_ref=card
            aria-label=move || t.tr("ait.voiceTutor")
            on:keydown=move |e: web_sys::KeyboardEvent| {
                if e.key() != "Escape" {
                    return;
                }
                e.prevent_default();
                // the first Escape only stops the microphone; a typed answer is not thrown away
                if s.mic.get_untracked() != Mic::Off {
                    mic_abort(t, String::new());
                } else if s.answer.get_untracked().is_empty() {
                    close(t);
                }
            }
        >
            <div class="vc-head">
                <strong>{move || t.tr("ait.voiceTutor")}</strong>
                <button class="btn quiet small" type="button" aria-label=move || t.tr("vc.closeAria") on:click=move |_| close(t)>{move || t.tr("vc.close")}</button>
            </div>
            <p class="vc-cap" class:dim=move || matches!(s.phase.get(), Phase::Idle | Phase::Thinking) aria-live="polite">{caption}</p>
            <div class="vc-ctl">{controls}<span class="sub" hidden=move || !s.waiting.get()>{move || t.tr("vc.getting")}</span></div>
            {form}
            <div class="err" role="alert">{move || s.err.get()}</div>
            <div class="vc-set">{voices}{speed}</div>
            {move || mic_mode(t)}
            {has_bridge().then(|| view! { <details class="vc-more"><summary>{move || t.tr("vc.more")}</summary>{move || more(t)}</details> })}
        </div>
    }
}

fn mic_part(t: Tutor) -> AnyView {
    let s = t.voice;
    if !can_record() || s.st.get().is_none_or(|st| st.get("listen").is_none_or(Value::is_null)) {
        return ().into_any();
    }
    if ready_pack(t).is_some() {
        let mic = s.mic.get();
        let open_mic = s.cfg.get().open_mic;
        let label = move || t.tr(match mic { Mic::Recording => "ait.stop", Mic::Starting => "vm.opening", Mic::Working => "vm.understanding", Mic::Off => "vm.speak" });
        let hint = move || match mic {
            Mic::Recording => t.tr(if open_mic { "vm.hintOpen" } else { "vm.hintPush" }),
            Mic::Starting => t.tr("vm.opening"),
            Mic::Working => t.tr("vm.hintWorking"),
            Mic::Off => { let n = s.note.get(); if n.is_empty() { t.tr("vm.hintIdle") } else { n } }
        };
        view! {
            <div class="vm">
                <div class="vm-row">
                    <button class=if mic == Mic::Recording { "btn" } else { "btn primary" } type="button" disabled=matches!(mic, Mic::Starting | Mic::Working) on:click=move |_| match s.mic.get_untracked() { Mic::Off => mic_start(t), Mic::Recording => mic_stop(t), _ => {} }>{label}</button>
                    {(mic == Mic::Recording).then(|| view! { <div class="vm-meter" aria-hidden="true"><i style=move || format!("width:{}%", s.level.get())></i></div> })}
                </div>
                <p class="vc-note" aria-live="polite">{hint}</p>
            </div>
        }
        .into_any()
    } else if let Some(offer) = pack_for(t, false) {
        let id = sv(&offer, "id");
        let size = vc::megabytes(fv(&offer, "sizeBytes") + engine_missing_bytes(s.st.get().as_ref()));
        let credit = sv(&offer, "credit");
        let lic = offer.get("license").map(|l| sv(l, "name")).unwrap_or_default();
        let model = (!credit.is_empty()).then(|| format!(" {}", t.trv("vm.model", &[("x", &if lic.is_empty() { credit.clone() } else { format!("{credit}, {lic}") })])));
        let title = sv(&offer, "title");
        let busy = s.prog.get().is_some_and(|p| p.0 == id);
        view! {
            <div class="vm">
                <p class="vc-note">{t.trv("vm.offer", &[("size", &size)])}{model}</p>
                <div class="vm-row">
                    {if busy {
                        view! { <button class="btn small" type="button" on:click=move |_| cancel_install()>{t.tr("ait.cancel")}</button> }.into_any()
                    } else {
                        view! { <button class="btn small primary" type="button" disabled=s.prog.get().is_some() aria-label=t.trv("vm.dlAria", &[("title", &title)]) on:click=move |_| install(t, id.clone(), true)>{t.tr("vc.download")}</button> }.into_any()
                    }}
                </div>
                {busy.then(|| progress_bar(t))}
            </div>
        }
        .into_any()
    } else {
        let lang = lang_label(t, s.lang.get());
        view! { <div class="vm"><p class="vc-note">{t.trv("vm.notReady", &[("lang", &lang)])}</p></div> }.into_any()
    }
}

fn mic_mode(t: Tutor) -> AnyView {
    let s = t.voice;
    if !can_record() || s.st.get().is_none_or(|st| st.get("listen").is_none_or(Value::is_null)) {
        return ().into_any();
    }
    let choice = move |open_mic: bool, name: &'static str, desc: &'static str| {
        let text = i18n::t(&t.lang.get(), desc, &[("name", "\u{1}")]);
        let (before, after) = text.split_once('\u{1}').map_or((String::new(), text.clone()), |(a, b)| (a.into(), b.into()));
        view! {
            <label>
                <input type="radio" name="vm-mode" prop:checked=move || s.cfg.get().open_mic == open_mic on:change=move |_| set_cfg(t, |c| c.open_mic = open_mic) />
                <span>{before}<strong>{t.tr(name)}</strong>{after}</span>
            </label>
        }
    };
    view! { <fieldset class="vm-mode"><legend>{t.tr("vm.mic")}</legend>{choice(false, "vm.pushName", "vm.pushDesc")}{choice(true, "vm.openName", "vm.openDesc")}</fieldset> }.into_any()
}

fn cancel_install() {
    spawn_local(async {
        let _ = bridge::call("voice", "cancel", None).await;
    });
}

fn progress_bar(t: Tutor) -> impl IntoView {
    let pct = move || t.voice.prog.get().map_or(0, |p| p.1);
    view! {
        <div class="ai-bar vc-bar" role="progressbar" aria-label=move || t.tr("ail.dlAria")><i style=move || format!("width:{}%", pct())></i></div>
        <div class="sub">{move || format!("{}% {}", pct(), t.tr("vc.downloaded"))}</div>
    }
}

/// One downloadable voice or listening model.
fn pack_row(t: Tutor, p: &Value, listening: bool) -> impl IntoView {
    let s = t.voice;
    let id = sv(p, "id");
    let title = sv(p, "title");
    let installed = on(p, "installed");
    let list = codes(p);
    let langs = if !listening && list.len() > 3 { t.trv("vc.nLangs", &[("n", &list.len().to_string())]) } else { list.iter().map(|c| lang_label(t, c)).collect::<Vec<_>>().join(", ") };
    let size = vc::megabytes(fv(p, "sizeBytes") + engine_missing_bytes(s.st.get().as_ref()));
    let lic = p.get("license").map(|l| sv(l, "name")).unwrap_or_default();
    let credit = if listening { sv(p, "credit") } else { String::new() };
    let mut about = sv(p, "blurb");
    if !credit.is_empty() {
        about = format!("{about} {}", t.trv("vc.credit", &[("x", &credit)]));
    }
    if !lic.is_empty() {
        about = format!("{about} {}", t.trv("vc.licence", &[("x", &lic)]));
    }
    let prog_id = id.clone();
    let busy = move || s.prog.get().is_some_and(|x| x.0 == prog_id);
    let busy2 = busy.clone();
    let line = format!("{langs} · {}", if installed { t.tr("vc.installed") } else { size });
    let action = move || {
        let (id, title) = (id.clone(), title.clone());
        if busy() {
            view! { <button class="btn small" type="button" aria-label=t.trv("vc.cancelAria", &[("title", &title)]) on:click=move |_| cancel_install()>{t.tr("ait.cancel")}</button> }.into_any()
        } else if installed {
            view! { <button class="btn small" type="button" disabled=s.prog.get().is_some() aria-label=t.trv("vc.removeAria", &[("title", &title)]) on:click=move |_| remove(t, id.clone(), listening)>{t.tr("vc.remove")}</button> }.into_any()
        } else {
            view! { <button class="btn small primary" type="button" disabled=s.prog.get().is_some() aria-label=t.trv("vc.downloadAria", &[("title", &title)]) on:click=move |_| install(t, id.clone(), listening)>{t.tr("vc.download")}</button> }.into_any()
        }
    };
    view! {
        <div class="vc-pack">
            <div><strong>{sv(p, "title")}</strong>" "<span class="sub">{line}</span></div>
            {action}
            <div class="sub">{about}</div>
            {move || busy2().then(|| progress_bar(t))}
        </div>
    }
}

fn more(t: Tutor) -> AnyView {
    let s = t.voice;
    let Some(st) = s.st.get() else {
        let e = s.st_err.get();
        return view! { <p class="vc-note">{if e.is_empty() { t.tr("vc.looking") } else { e }}</p> }.into_any();
    };
    let packs = if on(&st, "available") {
        arr(Some(&st), "packs").iter().map(|p| pack_row(t, p, false)).collect_view().into_any()
    } else {
        view! { <p class="vc-note">{t.tr("vc.noOffline")}</p> }.into_any()
    };
    let listen = arr(st.get("listen"), "packs");
    let listening = (!listen.is_empty() && bridge::has("voice", &["listenInstall"])).then(|| {
        let text = i18n::t(&t.lang.get(), "vc.listenNote", &[("name", "\u{1}")]);
        let (before, after) = text.split_once('\u{1}').map_or((String::new(), text.clone()), |(a, b)| (a.into(), b.into()));
        view! {
            <p class="vc-note">{before}<strong>{t.tr("vc.listening")}</strong>{after}</p>
            {listen.iter().map(|p| pack_row(t, p, true)).collect_view()}
        }
    });
    let found = st.get("studio").is_some_and(|x| on(x, "found"));
    let note = i18n::t(&t.lang.get(), "vc.studioNote", &[("link", "\u{1}")]);
    let (before, after) = note.split_once('\u{1}').map_or((note.clone(), String::new()), |(a, b)| (a.into(), b.into()));
    view! {
        {packs}
        {listening}
        <div class="vc-pack">
            <div><strong>"VoiceStudio"</strong>" "<span class="sub">{t.tr(if found { "vc.running" } else { "vc.notRunning" })}</span></div>
            <button class="btn small" type="button" on:click=move |_| spawn_local(async move { if bridge::call("voice", "refreshStudio", None).await.is_ok() { load_status(t).await; } })>{t.tr("aic.again")}</button>
            <div class="sub">{before}<a href="https://github.com/debpalash/VoiceStudio" target="_blank" rel="noopener noreferrer">"VoiceStudio"</a>{after}</div>
        </div>
    }
    .into_any()
}
