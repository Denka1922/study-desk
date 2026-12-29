//! The AI Tutor screens: set-up, new course, course, lesson with quiz and chat, final exam and result.
//! Logic that needs no browser is in `ai_core`; the Local and CLI panels are in `aisetup`.
//! One request at a time, stoppable; an answer that arrives after Stop or after leaving the screen is dropped.

use crate::ai_core::{self as core, AiErr, Ask, Block, Checked, Course, Exam, Inl, LessonData, Meter, Msg, Params, Settings};
use crate::bridge;
use crate::i18n;
use crate::model::{Event, State, STORE_KEY};
use crate::screens::{new_id, today};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

const KEY_NAME: &str = "sd-ai-key";
const BRIDGE_KINDS: [&str; 12] = ["auth", "quota", "rate", "network", "timeout", "cancelled", "bad", "disk", "checksum", "ram", "engine", "nocli"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Screen {
    Auto,
    Setup,
    New,
    Course,
    Lesson,
    Exam,
    Result,
}

#[derive(Clone, Default, PartialEq)]
pub struct ExamRun {
    pub idx: usize,
    pub ans: Vec<Option<usize>>,
    pub done: bool,
    pub score: usize,
    pub max: usize,
    pub wrong: Vec<usize>,
    pub saved: bool,
    pub revision: Option<LessonData>,
}

thread_local! {
    static TOKEN: Cell<u32> = const { Cell::new(0) };
    static CTL: RefCell<Option<web_sys::AbortController>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
pub struct Tutor {
    pub lang: RwSignal<String>,
    pub state: RwSignal<State>,
    pub screen: RwSignal<Screen>,
    pub busy: RwSignal<bool>,
    pub status: RwSignal<String>,
    pub err: RwSignal<String>,
    pub course_id: RwSignal<Option<String>>,
    pub lesson_idx: RwSignal<usize>,
    pub courses: RwSignal<Vec<Course>>,
    pub settings: RwSignal<Settings>,
    pub has_key: RwSignal<bool>,
    pub topic: RwSignal<String>,
    pub level: RwSignal<String>,
    pub count: RwSignal<usize>,
    pub tlang: RwSignal<String>,
    pub quiz_sel: RwSignal<Vec<Option<usize>>>,
    pub quiz_done: RwSignal<bool>,
    pub quiz_score: RwSignal<usize>,
    pub quiz_err: RwSignal<String>,
    pub chat: RwSignal<Vec<(String, String)>>,
    pub ask: RwSignal<String>,
    pub chat_err: RwSignal<String>,
    pub exam: RwSignal<Option<ExamRun>>,
    pub exam_err: RwSignal<String>,
    pub confirm_del: RwSignal<bool>,
    pub meter: RwSignal<Meter>,
    pub tab: RwSignal<Option<&'static str>>,
    pub setup: crate::aisetup::SetupState,
    pub voice: crate::voice::VoiceState,
}

// ---------- storage ----------

fn store() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn session() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok().flatten()
}

fn store_name() -> String {
    format!("{STORE_KEY}:ai")
}

fn store_read() -> serde_json::Map<String, Value> {
    store().and_then(|s| s.get_item(&store_name()).ok().flatten()).and_then(|r| serde_json::from_str::<Value>(&r).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

fn store_write(m: serde_json::Map<String, Value>) -> bool {
    store().is_some_and(|s| s.set_item(&store_name(), &Value::Object(m).to_string()).is_ok())
}

pub fn key_get() -> String {
    session().and_then(|s| s.get_item(KEY_NAME).ok().flatten()).filter(|k| !k.is_empty()).or_else(|| store().and_then(|s| s.get_item(KEY_NAME).ok().flatten())).unwrap_or_default()
}

pub fn key_remembered() -> bool {
    store().and_then(|s| s.get_item(KEY_NAME).ok().flatten()).is_some_and(|k| !k.is_empty())
}

pub fn key_forget() {
    if let Some(s) = session() {
        let _ = s.remove_item(KEY_NAME);
    }
    if let Some(s) = store() {
        let _ = s.remove_item(KEY_NAME);
    }
}

pub fn key_set(key: &str, remember: bool) {
    key_forget();
    let key = key.trim();
    if key.is_empty() {
        return;
    }
    let s = if remember { store() } else { session() };
    if let Some(s) = s {
        let _ = s.set_item(KEY_NAME, key);
    }
}

pub fn bridge_ai() -> bool {
    bridge::has("ai", &["chat", "cancelChat"])
}

fn load_courses() -> Vec<Course> {
    core::courses_from(store_read().get("courses"), &mut new_id)
}

fn load_settings() -> Settings {
    let fallback = if bridge_ai() && key_get().is_empty() && load_courses().is_empty() { "local" } else { "api" };
    core::clean_settings(store_read().get("settings"), fallback)
}

pub fn tutor_language() -> String {
    let saved: Option<Value> = store().and_then(|s| s.get_item("study-desk-lang-v1").ok().flatten()).and_then(|r| serde_json::from_str(&r).ok());
    let tutor = saved.as_ref().and_then(|v| v.get("tutor")) == Some(&json!(true));
    let code = saved.as_ref().and_then(|v| v.get("code")).and_then(Value::as_str).unwrap_or("en").to_string();
    if tutor { i18n::languages().into_iter().find(|l| l.code == code).map_or("auto".into(), |l| l.name) } else { "auto".into() }
}

// ---------- the shared handle ----------

impl Tutor {
    pub fn new(lang: RwSignal<String>, state: RwSignal<State>) -> Self {
        let settings = load_settings();
        Tutor {
            lang,
            state,
            screen: RwSignal::new(Screen::Auto),
            busy: RwSignal::new(false),
            status: RwSignal::new(String::new()),
            err: RwSignal::new(String::new()),
            course_id: RwSignal::new(None),
            lesson_idx: RwSignal::new(0),
            courses: RwSignal::new(load_courses()),
            settings: RwSignal::new(settings),
            has_key: RwSignal::new(!key_get().is_empty()),
            topic: RwSignal::new(String::new()),
            level: RwSignal::new("beginner".into()),
            count: RwSignal::new(5),
            tlang: RwSignal::new(tutor_language()),
            quiz_sel: RwSignal::new(vec![None; 4]),
            quiz_done: RwSignal::new(false),
            quiz_score: RwSignal::new(0),
            quiz_err: RwSignal::new(String::new()),
            chat: RwSignal::new(vec![]),
            ask: RwSignal::new(String::new()),
            chat_err: RwSignal::new(String::new()),
            exam: RwSignal::new(None),
            exam_err: RwSignal::new(String::new()),
            confirm_del: RwSignal::new(false),
            meter: RwSignal::new(Meter::default()),
            tab: RwSignal::new(None),
            setup: crate::aisetup::SetupState::new(),
            voice: crate::voice::VoiceState::new(),
        }
    }

    pub fn tr(&self, key: &str) -> String {
        i18n::t(&self.lang.get(), key, &[])
    }

    pub fn trv(&self, key: &str, vars: &[(&str, &str)]) -> String {
        i18n::t(&self.lang.get(), key, vars)
    }

    pub fn source(&self) -> String {
        if bridge_ai() { self.settings.get().source } else { "api".into() }
    }

    pub fn ready(&self) -> bool {
        let st = self.settings.get();
        match self.source().as_str() {
            "local" => !st.local_model.is_empty(),
            "cli" => !st.cli_id.is_empty(),
            _ => self.has_key.get(),
        }
    }

    pub fn current_screen(&self) -> Screen {
        match self.screen.get() {
            Screen::Auto => if self.ready() { Screen::New } else { Screen::Setup },
            s => s,
        }
    }

    pub fn save_settings(&self, st: Settings) {
        let st = core::clean_settings(serde_json::to_value(&st).ok().as_ref(), "api");
        let mut m = store_read();
        m.insert("settings".into(), serde_json::to_value(&st).unwrap_or(Value::Null));
        store_write(m);
        self.settings.set(st);
    }

    /// Saves the whole list; false when storage refused.
    pub fn save_courses(&self, list: Vec<Course>) -> bool {
        let list: Vec<Course> = list.into_iter().take(core::MAX_COURSES).collect();
        let mut m = store_read();
        m.insert("courses".into(), serde_json::to_value(&list).unwrap_or(Value::Null));
        let ok = store_write(m);
        self.courses.set(list);
        ok
    }

    pub fn current(&self) -> Option<Course> {
        let id = self.course_id.get()?;
        self.courses.get().into_iter().find(|c| c.id == id)
    }

    fn update_course(&self, id: &str, f: impl FnOnce(&mut Course)) -> bool {
        let mut list = self.courses.get_untracked();
        let Some(c) = list.iter_mut().find(|c| c.id == id) else { return false };
        f(c);
        self.save_courses(list)
    }

    pub fn error_text(&self, e: &AiErr, prov: &str) -> String {
        let name = core::provider(prov).map_or_else(|| self.tr("aie.service"), |p| p.1.to_string());
        if e.bridge && !e.message.is_empty() && e.kind != "cancelled" {
            return e.message.clone();
        }
        let n = [("name", name.as_str())];
        match e.kind.as_str() {
            "auth" => self.trv("aie.auth", &n),
            "quota" => self.trv("aie.quota", &n),
            "rate" => self.trv("aie.rate", &n),
            "network" => self.trv("aie.network", &n),
            "timeout" => self.tr("aie.timeout"),
            "cancelled" => self.tr("aie.cancelled"),
            "disk" => self.tr("aie.disk"),
            "checksum" => self.tr("aie.checksum"),
            "ram" => self.tr("aie.ram"),
            "engine" => self.tr("aie.engine"),
            "nocli" => self.tr("aie.nocli"),
            _ => format!("{}{} {}", self.tr("aie.bad"), if e.status >= 400 && !e.message.is_empty() { format!(" ({})", e.message) } else { String::new() }, self.tr("aie.tryAgain")),
        }
    }

    /// Stops what is running; whatever it still returns is dropped.
    pub fn cancel(&self) {
        TOKEN.with(|t| t.set(t.get().wrapping_add(1)));
        CTL.with(|c| {
            if let Some(c) = c.borrow_mut().take() {
                c.abort();
            }
        });
        if self.busy.get_untracked() && self.source() != "api" {
            spawn_local(async {
                let _ = bridge::call("ai", "cancelChat", None).await;
            });
        }
        self.busy.set(false);
        self.status.set(String::new());
    }
}

// ---------- sending ----------

fn bridge_err(e: bridge::BridgeError) -> AiErr {
    let kind = if BRIDGE_KINDS.contains(&e.kind.as_str()) { e.kind.clone() } else { "bad".into() };
    let mut a = core::err(&kind, 0, &core::clean_msg(&e.message, ""));
    a.bridge = true;
    a
}

pub fn bridge_error(e: bridge::BridgeError) -> AiErr {
    bridge_err(e)
}

/// One plain request to a web service (used by "Test key").
pub async fn send_once(o: &Ask<'_>, timeout_ms: u32) -> Result<String, AiErr> {
    let ctl = web_sys::AbortController::new().map_err(|_| core::err("bad", 0, "Could not start."))?;
    send_api(o, timeout_ms, &ctl).await
}

async fn send_api(o: &Ask<'_>, timeout_ms: u32, ctl: &web_sys::AbortController) -> Result<String, AiErr> {
    core::check_ask(o)?;
    let req = core::build_request(o, false);
    let timed_out = Rc::new(Cell::new(false));
    let (flag, c2) = (timed_out.clone(), ctl.clone());
    let timer = set_timeout_with_handle(
        move || {
            flag.set(true);
            c2.abort();
        },
        Duration::from_millis(timeout_ms as u64),
    )
    .ok();
    let result = fetch_json(&req, ctl).await;
    if let Some(t) = timer {
        t.clear();
    }
    let (status, data) = match result {
        Ok(r) => r,
        Err(()) => {
            return Err(if timed_out.get() {
                core::err("timeout", 0, "The AI took too long to answer.")
            } else if ctl.signal().aborted() {
                core::err("cancelled", 0, "Stopped.")
            } else {
                core::err("network", 0, "Could not reach the AI service.")
            })
        }
    };
    if !(200..300).contains(&status) {
        return Err(core::map_http_error(o.provider, status, data.as_ref().unwrap_or(&Value::Null), o.key));
    }
    let Some(data) = data.filter(Value::is_object) else { return Err(core::err("bad", status, "The AI service sent something unexpected.")) };
    core::parse_reply(o.provider, &data, o.json)
}

async fn fetch_json(req: &core::Req, ctl: &web_sys::AbortController) -> Result<(u16, Option<Value>), ()> {
    let win = web_sys::window().ok_or(())?;
    let headers = web_sys::Headers::new().map_err(|_| ())?;
    for (k, v) in &req.headers {
        headers.append(k, v).map_err(|_| ())?;
    }
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    init.set_headers(&headers);
    init.set_body(&JsValue::from_str(&req.body.to_string()));
    init.set_signal(Some(&ctl.signal()));
    init.set_credentials(web_sys::RequestCredentials::Omit);
    init.set_referrer_policy(web_sys::ReferrerPolicy::NoReferrer);
    init.set_cache(web_sys::RequestCache::NoStore);
    let resp = JsFuture::from(win.fetch_with_str_and_init(&req.url, &init)).await.map_err(|_| ())?;
    let resp: web_sys::Response = resp.dyn_into().map_err(|_| ())?;
    let status = resp.status();
    let text = JsFuture::from(resp.text().map_err(|_| ())?).await.map_err(|_| ())?.as_string().unwrap_or_default();
    Ok((status, serde_json::from_str::<Value>(&text).ok()))
}

async fn send_bridge(t: Tutor, mode: &str, st: &Settings, system: &str, messages: &[Msg], max_tokens: u32) -> Result<String, AiErr> {
    if mode == "local" && !st.local_model.is_empty() && bridge::has("ai.local", &["start"]) {
        // starting is quick when the right model already runs, and applies a changed power level
        bridge::call("ai.local", "start", Some(&json!({ "modelId": st.local_model, "level": st.level }))).await.map_err(bridge_err)?;
    }
    let mut max = max_tokens.clamp(1, 32768);
    if mode == "local" {
        max = (max * 2).min(32768); // models may think before they answer, and thinking counts against the limit
    }
    let mut req = json!({ "mode": mode, "system": system, "messages": messages.iter().map(|m| json!({ "role": m.role, "text": m.text })).collect::<Vec<_>>(), "maxTokens": max, "json": false });
    if mode == "cli" {
        req["cliId"] = json!(st.cli_id);
    }
    let r = bridge::call("ai", "chat", Some(&req)).await.map_err(bridge_err)?;
    if let Some(u) = r.get("usage") {
        t.meter.update(|m| m.add(u));
    }
    let text = r.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    if text.trim().is_empty() {
        return Err(core::err("bad", 0, "The AI sent an empty answer."));
    }
    Ok(text)
}

pub enum Out {
    Lines(Checked),
    Text(String),
}

fn stale() -> AiErr {
    core::err("stale", 0, "")
}

/// One request through the chosen source. Errors of kind "stale" mean "ignore this".
pub async fn run(t: Tutor, kind: &str, p: Params) -> Result<Out, AiErr> {
    if t.busy.get_untracked() {
        return Err(core::err("busy", 0, "One request at a time."));
    }
    let st = t.settings.get_untracked();
    let (key, src) = (key_get(), t.source());
    if src == "api" && key.is_empty() {
        return Err(core::err("auth", 0, "No key saved."));
    }
    if src == "local" && st.local_model.is_empty() {
        return Err(core::err("bad", 0, "Choose a local model first, in the AI settings."));
    }
    if src == "cli" && st.cli_id.is_empty() {
        return Err(core::err("nocli", 0, "Choose a command-line tool first, in the AI settings."));
    }
    let built = core::build_prompt(kind, &p).ok_or_else(|| core::err("bad", 0, "Could not build the request."))?;
    t.busy.set(true);
    let ctl = web_sys::AbortController::new().map_err(|_| core::err("bad", 0, "Could not start."))?;
    CTL.with(|c| *c.borrow_mut() = Some(ctl.clone()));
    let tok = TOKEN.with(Cell::get);
    let mut last = core::err("bad", 200, "The AI reply did not match the expected format.");
    for attempt in 0..2 {
        let sent = if src == "api" {
            let ask = Ask { provider: &st.provider, key: &key, model: &st.model, system: &built.system, messages: &built.messages, max_tokens: built.max_tokens, json: built.json };
            send_api(&ask, 90_000, &ctl).await
        } else {
            send_bridge(t, &src, &st, &built.system, &built.messages, built.max_tokens).await
        };
        let step = sent.and_then(|text| {
            if !built.lines {
                return Ok(Out::Text(cut_text(&text)));
            }
            core::read_reply(kind, &text, if kind == "outline" { p.lesson_count } else { p.outline.as_ref().map_or(0, |o| o.lessons.len()) }).map(Out::Lines).ok_or_else(|| core::err("bad", 200, "The AI reply did not match the expected format."))
        });
        if TOKEN.with(Cell::get) != tok {
            return Err(stale());
        }
        match step {
            Ok(v) => {
                settle(t);
                return Ok(v);
            }
            // a refusal from the desktop program is not repeated
            Err(e) if e.kind == "bad" && !e.bridge && attempt < 1 => last = e,
            Err(e) => {
                settle(t);
                return Err(e);
            }
        }
    }
    settle(t);
    Err(last)
}

fn settle(t: Tutor) {
    CTL.with(|c| *c.borrow_mut() = None);
    t.busy.set(false);
    t.status.set(String::new());
}

fn cut_text(s: &str) -> String {
    s.trim().chars().take(4000).collect()
}

// ---------- small views ----------

fn inls(v: &[Inl]) -> impl IntoView {
    v.iter()
        .map(|i| match i {
            Inl::Text(s) => view! { <>{s.clone()}</> }.into_any(),
            Inl::Strong(s) => view! { <strong>{s.clone()}</strong> }.into_any(),
            Inl::Em(s) => view! { <em>{s.clone()}</em> }.into_any(),
            Inl::Code(s) => view! { <code>{s.clone()}</code> }.into_any(),
        })
        .collect_view()
}

pub fn blocks(text: &str) -> impl IntoView {
    core::render_text(text)
        .into_iter()
        .map(|b| match b {
            Block::P(lines) => {
                let n = lines.len();
                view! { <p>{lines.iter().enumerate().map(|(i, l)| view! { {inls(l)} {(i + 1 < n).then(|| view! { <br /> })} }).collect_view()}</p> }.into_any()
            }
            Block::H(lv, l) => match lv {
                3 => view! { <h3>{inls(&l)}</h3> }.into_any(),
                4 => view! { <h4>{inls(&l)}</h4> }.into_any(),
                _ => view! { <h5>{inls(&l)}</h5> }.into_any(),
            },
            Block::Ul(items) => view! { <ul>{items.iter().map(|l| view! { <li>{inls(l)}</li> }).collect_view()}</ul> }.into_any(),
            Block::Ol(items) => view! { <ol>{items.iter().map(|l| view! { <li>{inls(l)}</li> }).collect_view()}</ol> }.into_any(),
            Block::Steps(items) => view! { <ol class="ai-steps">{items.iter().map(|l| view! { <li>{inls(l)}</li> }).collect_view()}</ol> }.into_any(),
            Block::Formula(f) => view! { <div class="ai-formula">{f}</div> }.into_any(),
            Block::Box(kind, l) => {
                let (cls, ico) = match kind {
                    "tip" => ("ai-box ai-b-tip", "\u{2726}"),
                    "note" => ("ai-box ai-b-note", "i"),
                    _ => ("ai-box ai-b-warn", "!"),
                };
                view! { <div class=cls role="note"><span class="ai-ico" aria-hidden="true">{ico}</span><div>{inls(&l)}</div></div> }.into_any()
            }
        })
        .collect_view()
}

fn bar(pct: usize) -> impl IntoView {
    view! { <div class="ai-bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow=pct.to_string()><i style=format!("width:{pct}%")></i></div> }
}

fn progress(c: &Course) -> (usize, usize, usize) {
    let n = c.lessons.len();
    let d = c.lessons.iter().filter(|l| l.as_ref().is_some_and(|l| l.quiz_best.is_some())).count();
    (d, n, if n > 0 { (d as f64 / n as f64 * 100.0).round() as usize } else { 0 })
}

fn lesson_open(c: &Course, i: usize) -> bool {
    i == 0 || c.lessons.get(i - 1).and_then(Option::as_ref).is_some_and(|l| l.quiz_best.is_some())
}

pub fn lesson_text(l: &LessonData) -> String {
    format!("{}\nKey points: {}\nExample: {}", l.sections.iter().map(|s| format!("{}\n{}", s.heading, s.body)).collect::<Vec<_>>().join("\n\n"), l.key_points.join("; "), l.example)
}

fn status_line(t: Tutor, with_stop: bool) -> impl IntoView {
    view! {
        <Show when=move || t.busy.get()>
            <div class="ai-status" role="status">
                {move || if t.status.get().is_empty() { t.tr("ait.working") } else { t.status.get() }}
                {with_stop.then(|| view! { <button class="btn small" type="button" on:click=move |_| t.cancel()>{move || t.tr("ait.stop")}</button> })}
            </div>
        </Show>
    }
}

fn usage_bar(t: Tutor) -> impl IntoView {
    move || {
        if !bridge_ai() || t.source() == "api" {
            return ().into_any();
        }
        let l = t.lang.get();
        let fmt = |n: u64| n.to_string();
        let tok = |n: u64, est: bool| i18n::tp(&l, if est { "ait.tokensAbout" } else { "ait.tokens" }, n, &[("num", &fmt(n))]);
        let m = t.meter.get();
        let text = match m.last {
            None => i18n::t(&l, "ait.usageNone", &[]),
            Some(x) => i18n::t(&l, "ait.usage", &[("last", &tok(x.input + x.output, x.estimated)), ("i", &fmt(x.input)), ("o", &fmt(x.output)), ("total", &tok(m.total.input + m.total.output, m.total.estimated))]),
        };
        view! { <p class="ai-usage" role="status">{text}</p> }.into_any()
    }
}

// ---------- the screens ----------

pub fn screen(t: Tutor) -> impl IntoView {
    move || {
        let s = t.current_screen();
        if s == Screen::Setup {
            return crate::aisetup::screen(t).into_any();
        }
        let c = if s == Screen::New { None } else { t.current() };
        let idx = t.lesson_idx.get_untracked();
        match (s, c) {
            (Screen::Exam, Some(c)) if c.exam.is_some() && t.exam.get_untracked().is_some() => exam_view(t, c).into_any(),
            (Screen::Result, Some(c)) if c.exam.is_some() && t.exam.get_untracked().is_some_and(|e| e.done) => result_view(t, c).into_any(),
            (Screen::Lesson, Some(c)) if c.lessons.get(idx).is_some_and(Option::is_some) => lesson_view(t, c, idx).into_any(),
            (Screen::Course | Screen::Lesson | Screen::Exam | Screen::Result, Some(c)) => course_view(t, c).into_any(),
            _ => new_view(t).into_any(),
        }
    }
}

fn new_view(t: Tutor) -> impl IntoView {
    let langs: Vec<(String, String)> = i18n::languages().into_iter().map(|l| (l.name, l.native)).collect();
    let create = move || create_course(t);
    view! {
        <div class="read">
            <header class="read-head">
                <h1>{move || t.tr("nav.tutor")}</h1>
                <p class="lead">{move || t.tr("ait.newSub")}</p>
            </header>
            <form
                class="ai-form"
                novalidate
                on:submit=move |e| {
                    e.prevent_default();
                    create();
                }
            >
                <fieldset class="ai-fs" prop:disabled=move || t.busy.get()>
                    <label class="field ai-topic">
                        <span>{move || t.tr("ait.learn")}</span>
                        <textarea rows="3" maxlength="300" placeholder=move || t.tr("ait.topicPh") prop:value=move || t.topic.get() on:input=move |e| t.topic.set(event_target_value(&e))></textarea>
                    </label>
                    <div class="ai-row">
                        <label class="field">
                            <span>{move || t.tr("ait.level")}</span>
                            <select on:change=move |e| t.level.set(event_target_value(&e))>
                                {["beginner", "intermediate", "advanced"]
                                    .into_iter()
                                    .map(|k| view! { <option value=k selected=move || t.level.get() == k>{move || t.tr(&format!("ait.lv.{k}"))}</option> })
                                    .collect_view()}
                            </select>
                        </label>
                        <label class="field">
                            <span>{move || t.tr("ait.length")}</span>
                            <select on:change=move |e| t.count.set(event_target_value(&e).parse().unwrap_or(5))>
                                {[3usize, 5, 8]
                                    .into_iter()
                                    .map(|k| view! { <option value=k.to_string() selected=move || t.count.get() == k>{move || t.trv("ait.lessonsN", &[("n", &k.to_string())])}</option> })
                                    .collect_view()}
                            </select>
                        </label>
                        <label class="field">
                            <span>{move || t.tr("ait.language")}</span>
                            <select on:change=move |e| t.tlang.set(event_target_value(&e))>
                                <option value="auto" selected=move || t.tlang.get() == "auto">{move || t.tr("ait.langAuto")}</option>
                                {langs
                                    .iter()
                                    .map(|(name, native)| {
                                        let (n1, n2, n3, n4) = (name.clone(), name.clone(), name.clone(), native.clone());
                                        view! { <option value=n1 selected=move || t.tlang.get() == n2>{move || if t.lang.get() == "en" { n3.clone() } else { n4.clone() }}</option> }
                                    })
                                    .collect_view()}
                            </select>
                        </label>
                    </div>
                    <div class="err" role="alert">{move || t.err.get()}</div>
                </fieldset>
                {status_line(t, false)}
                <div class="actions">
                    <button class="btn primary big" type="submit" disabled=move || t.busy.get()>{move || if t.busy.get() { t.tr("ait.building") } else { t.tr("ait.build") }}</button>
                    <Show when=move || t.busy.get()>
                        <button class="btn" type="button" on:click=move |_| t.cancel()>{move || t.tr("ait.stop")}</button>
                    </Show>
                    <button
                        class="btn quiet"
                        type="button"
                        on:click=move |_| {
                            t.cancel();
                            t.tab.set(None);
                            t.screen.set(Screen::Setup);
                        }
                    >
                        {move || t.tr("ait.settings")}
                    </button>
                </div>
            </form>
        {move || {
            let list = t.courses.get();
            (!list.is_empty())
                .then(|| {
                    view! {
                        <section class="read-part">
                            <h2>{move || t.tr("ait.yourCourses")}</h2>
                            <ul class="ai-courses">
                                {list
                                    .into_iter()
                                    .map(|c| {
                                        let (d, n, pct) = progress(&c);
                                        let taken = c.exam.as_ref().is_some_and(|e| !e.attempts.is_empty());
                                        let id = c.id.clone();
                                        view! {
                                            <li>
                                                <button
                                                    type="button"
                                                    class="ai-course-card"
                                                    on:click=move |_| {
                                                        t.cancel();
                                                        t.confirm_del.set(false);
                                                        t.exam.set(None);
                                                        t.course_id.set(Some(id.clone()));
                                                        t.screen.set(Screen::Course);
                                                    }
                                                >
                                                    <strong>{c.outline.title.clone()}</strong>
                                                    <span class="sub">{c.topic.clone()}</span>
                                                    {bar(pct)}
                                                    <span class="sub">
                                                        {move || {
                                                            let p = t.trv("ait.progress", &[("done", &d.to_string()), ("n", &n.to_string())]);
                                                            if taken { format!("{p} · {}", t.tr("ait.examTaken")) } else { p }
                                                        }}
                                                    </span>
                                                </button>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                        </section>
                    }
                })
        }}
        </div>
    }
}

fn create_course(t: Tutor) {
    if t.busy.get_untracked() {
        return;
    }
    let topic = t.topic.get_untracked().trim().to_string();
    if topic.is_empty() {
        return t.err.set(t.tr("ait.errTopic"));
    }
    if topic.chars().count() > 300 {
        return t.err.set(t.trv("ait.errLong", &[("n", "300")]));
    }
    if t.courses.get_untracked().len() >= core::MAX_COURSES {
        return t.err.set(t.trv("ait.errMax", &[("n", &core::MAX_COURSES.to_string())]));
    }
    let prov = t.settings.get_untracked().provider;
    let lang = { let l = t.tlang.get_untracked(); if core::lang_ok(&l) { l } else { "auto".into() } };
    let level = { let l = t.level.get_untracked(); if core::level_ok(&l) { l } else { "beginner".into() } };
    let count = [3, 5, 8].into_iter().find(|c| *c == t.count.get_untracked()).unwrap_or(5);
    t.err.set(String::new());
    t.status.set(t.tr("ait.stOutline"));
    spawn_local(async move {
        let p = Params { topic: topic.clone(), level: level.clone(), lesson_count: count, language: lang.clone(), ..Default::default() };
        match run(t, "outline", p).await {
            Ok(Out::Lines(Checked::Outline(o))) => {
                let c = Course { id: new_id(), topic, level, language: lang, created_at: today(), lessons: vec![None; o.lessons.len()], outline: o, exam: None };
                let id = c.id.clone();
                let mut list = t.courses.get_untracked();
                list.insert(0, c);
                if !t.save_courses(list) {
                    return t.err.set(t.tr("ait.errSaveCourse"));
                }
                t.course_id.set(Some(id));
                t.screen.set(Screen::Course);
                t.err.set(String::new());
                t.topic.set(String::new());
            }
            Ok(_) => t.err.set(t.error_text(&core::err("bad", 200, ""), &prov)),
            Err(e) if e.kind == "stale" => {}
            Err(e) => t.err.set(t.error_text(&e, &prov)),
        }
    });
}

fn course_view(t: Tutor, c: Course) -> impl IntoView {
    let (done, n, pct) = progress(&c);
    let attempt = c.exam.as_ref().and_then(|e| e.attempts.last().cloned());
    let rows = c
        .outline
        .lessons
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let ls = c.lessons.get(i).and_then(Option::as_ref);
            let open = lesson_open(&c, i);
            let exists = ls.is_some();
            let best = ls.and_then(|l| l.quiz_best.map(|b| (b, if l.quiz.is_empty() { 4 } else { l.quiz.len() })));
            let (title, goal) = (l.title.clone(), l.goal.clone());
            view! {
                <li class="ai-lesson-row">
                    <span class="ai-num">{i + 1}</span>
                    <div><strong>{title}</strong><span class="sub">{goal}</span></div>
                    <span class="ai-state">
                        {move || match best {
                            Some((a, b)) => t.trv("ait.quizState", &[("a", &a.to_string()), ("b", &b.to_string())]),
                            None if open && exists => t.tr("ait.inProgress"),
                            None if open => t.tr("ait.ready"),
                            None => t.tr("ait.locked"),
                        }}
                    </span>
                    <button class=if open { "btn small primary" } else { "btn small" } type="button" disabled=move || !open || t.busy.get() on:click=move |_| open_lesson(t, i)>
                        {move || if exists { t.tr("ait.open") } else { t.tr("ait.start") }}
                    </button>
                </li>
            }
        })
        .collect_view();
    let all_done = done == n;
    let has_attempt = attempt.is_some();
    let last_score = attempt.map(|a| (a.score, a.max));
    view! {
        <div class="read">
                <div class="read-bar">
                    <button
                        class="ai-linkbtn"
                        type="button"
                        on:click=move |_| {
                            t.cancel();
                            t.confirm_del.set(false);
                            t.course_id.set(None);
                            t.screen.set(Screen::New);
                        }
                    >
                        {move || t.tr("ait.allCourses")}
                    </button>
                </div>
                <header class="read-head">
                    <h1>{c.outline.title.clone()}</h1>
                    <p class="lead">{c.outline.summary.clone()}</p>
                </header>
                {bar(pct)}
                <p class="sub">{move || t.trv("ait.progress", &[("done", &done.to_string()), ("n", &n.to_string())])}</p>
                <Show when=move || !t.err.get().is_empty()><div class="err" role="alert">{move || t.err.get()}</div></Show>
                {status_line(t, true)}
                <ol class="ai-lessons">{rows}</ol>
                <div class="actions">
                    <button class="btn primary big" type="button" disabled=move || !all_done || t.busy.get() on:click=move |_| open_exam(t)>
                        {move || if has_attempt { t.tr("ait.retakeExam") } else { t.tr("ait.finalExam") }}
                    </button>
                    {move || match last_score {
                        Some((a, b)) => view! { <span class="sub">{t.trv("ait.lastScore", &[("a", &a.to_string()), ("b", &b.to_string())])}</span> }.into_any(),
                        None if !all_done => view! { <span class="sub">{t.tr("ait.unlockExam")}</span> }.into_any(),
                        None => ().into_any(),
                    }}
                </div>
                <div class="ai-del">
                    <Show
                        when=move || t.confirm_del.get()
                        fallback=move || view! { <button class="btn quiet danger small" type="button" on:click=move |_| t.confirm_del.set(true)>{move || t.tr("ait.delCourse")}</button> }
                    >
                        <span class="sub">{move || t.tr("ait.delQ")}</span>
                        <button class="btn danger small" type="button" on:click=move |_| delete_course(t)>{move || t.tr("ait.delYes")}</button>
                        <button class="btn small" type="button" on:click=move |_| t.confirm_del.set(false)>{move || t.tr("ait.cancel")}</button>
                    </Show>
                </div>
        </div>
    }
}

fn delete_course(t: Tutor) {
    let id = t.course_id.get_untracked();
    let list: Vec<Course> = t.courses.get_untracked().into_iter().filter(|c| Some(&c.id) != id.as_ref()).collect();
    if !t.save_courses(list) {
        t.err.set(t.tr("ait.errDelete"));
        t.confirm_del.set(false);
        return;
    }
    t.course_id.set(None);
    t.exam.set(None);
    t.confirm_del.set(false);
    t.screen.set(Screen::New);
}

pub fn open_lesson(t: Tutor, i: usize) {
    let Some(c) = t.current() else { return };
    if t.busy.get_untracked() || !lesson_open(&c, i) {
        return;
    }
    t.lesson_idx.set(i);
    t.quiz_sel.set(vec![None; 4]);
    t.quiz_done.set(false);
    t.quiz_score.set(0);
    t.quiz_err.set(String::new());
    t.chat.set(vec![]);
    t.ask.set(String::new());
    t.chat_err.set(String::new());
    t.err.set(String::new());
    if c.lessons.get(i).is_some_and(Option::is_some) {
        t.screen.set(Screen::Lesson);
        scroll_top();
        return;
    }
    t.status.set(t.trv("ait.stLesson", &[("n", &(i + 1).to_string())]));
    let prov = t.settings.get_untracked().provider;
    spawn_local(async move {
        let p = Params { topic: c.topic.clone(), level: c.level.clone(), language: c.language.clone(), outline: Some(c.outline.clone()), index: i, ..Default::default() };
        match run(t, "lesson", p).await {
            Ok(Out::Lines(Checked::Lesson(l))) => {
                if !t.update_course(&c.id, |c2| {
                    if i < c2.lessons.len() {
                        c2.lessons[i] = Some(l);
                    }
                }) {
                    return t.err.set(t.tr("ait.errSaveLesson"));
                }
                t.screen.set(Screen::Lesson);
                scroll_top();
            }
            Ok(_) => t.err.set(t.error_text(&core::err("bad", 200, ""), &prov)),
            Err(e) if e.kind == "stale" => {}
            Err(e) => t.err.set(t.error_text(&e, &prov)),
        }
    });
}

fn scroll_top() {
    if let Some(w) = web_sys::window() {
        w.scroll_to_with_x_and_y(0.0, 0.0);
    }
}

fn lesson_view(t: Tutor, c: Course, i: usize) -> impl IntoView {
    let ls = c.lessons[i].clone().expect("checked by the caller");
    let n = c.lessons.len();
    let lo = c.outline.lessons[i].title.clone();
    let letters = ["A", "B", "C", "D"];
    let sections = ls
        .sections
        .iter()
        .map(|s| view! { <section class="ai-sec"><h4>{s.heading.clone()}</h4>{blocks(&s.body)}</section> })
        .collect_view();
    let kp = (!ls.key_points.is_empty()).then(|| view! { <section class="ai-sec"><h4>{move || t.tr("ait.keyPoints")}</h4><ul>{ls.key_points.iter().map(|k| view! { <li>{k.clone()}</li> }).collect_view()}</ul></section> });
    let ex = (!ls.example.is_empty()).then(|| view! { <section class="ai-sec ai-example"><h4>{move || t.tr("ait.example")}</h4>{blocks(&ls.example)}</section> });
    let quiz = ls.quiz.clone();
    let qn = quiz.len();
    let course_id = c.id.clone();
    let quiz_view = {
        let quiz = quiz.clone();
        move || {
            let done = t.quiz_done.get();
            let items = quiz
                .iter()
                .enumerate()
                .map(|(j, q)| {
                    let opts = q
                        .options
                        .iter()
                        .enumerate()
                        .map(|(k, o)| {
                            let text = format!("{}. {}", letters[k], o);
                            if done {
                                let sel = t.quiz_sel.get_untracked().get(j).copied().flatten();
                                let right = k == q.answer;
                                let cls = format!("ai-opt{}{}", if right { " right" } else { "" }, if sel == Some(k) && !right { " wrong" } else { "" });
                                let mark = if right {
                                    Some(view! { <b class="ai-ok">{format!(" ✓ {}", t.tr("ait.correct"))}</b> }.into_any())
                                } else if sel == Some(k) {
                                    Some(view! { <b class="ai-bad">{format!(" ✗ {}", t.tr("ait.yourMark"))}</b> }.into_any())
                                } else {
                                    None
                                };
                                view! { <li class=cls>{text}{mark}</li> }.into_any()
                            } else {
                                view! {
                                    <label class="ai-opt">
                                        <input
                                            type="radio"
                                            name=format!("q{j}")
                                            prop:checked=move || t.quiz_sel.get().get(j).copied().flatten() == Some(k)
                                            on:change=move |_| t.quiz_sel.update(|s| s[j] = Some(k))
                                        />
                                        <span>{text}</span>
                                    </label>
                                }
                                .into_any()
                            }
                        })
                        .collect_view();
                    let body = if done {
                        view! { <ul class="ai-opts">{opts}</ul><p class="ai-expl">{q.explanation.clone()}</p> }.into_any()
                    } else {
                        view! { <div class="ai-opts">{opts}</div> }.into_any()
                    };
                    view! { <li class="ai-q"><p><strong>{format!("{}. {}", j + 1, q.q)}</strong></p>{body}</li> }
                })
                .collect_view();
            if done {
                view! {
                    <div>
                        <h4>{t.trv("ait.checkScore", &[("a", &t.quiz_score.get().to_string()), ("b", &qn.to_string())])}</h4>
                        <ol class="ai-qs">{items}</ol>
                        <div class="actions">
                            <button
                                class="btn"
                                type="button"
                                on:click=move |_| {
                                    t.quiz_sel.set(vec![None; 4]);
                                    t.quiz_done.set(false);
                                }
                            >
                                {t.tr("ait.quizAgain")}
                            </button>
                        </div>
                    </div>
                }
                .into_any()
            } else {
                let (qz, cid) = (quiz.clone(), course_id.clone());
                view! {
                    <form
                        novalidate
                        on:submit=move |e| {
                            e.prevent_default();
                            submit_quiz(t, &cid, i, &qz);
                        }
                    >
                        <h4>{t.tr("ait.checkYourself")}</h4>
                        <ol class="ai-qs">{items}</ol>
                        <div class="err" role="alert">{move || t.quiz_err.get()}</div>
                        <div class="actions"><button class="btn primary" type="submit">{t.tr("ait.checkAnswers")}</button></div>
                    </form>
                }
                .into_any()
            }
        }
    };
    let next = move || {
        t.quiz_done.get().then(|| {
            if i + 1 < n {
                view! { <div class="actions read-next"><button class="btn primary big" type="button" on:click=move |_| open_lesson(t, i + 1)>{t.tr("ait.nextLesson")}<span class="arr" aria-hidden="true">" →"</span></button></div> }.into_any()
            } else {
                view! { <div class="actions read-next"><button class="btn primary big" type="button" on:click=move |_| open_exam(t)>{t.tr("ait.goExam")}<span class="arr" aria-hidden="true">" →"</span></button></div> }.into_any()
            }
        })
    };
    let lesson_plain = lesson_text(&ls);
    let (topic, level, language) = (c.topic.clone(), c.level.clone(), c.language.clone());
    let heading = c.outline.title.clone();
    let goal = c.outline.lessons[i].goal.clone();
    view! {
        <article class="read">
                <div class="read-bar">
                    <button
                        class="ai-linkbtn"
                        type="button"
                        on:click=move |_| {
                            t.cancel();
                            t.confirm_del.set(false);
                            t.err.set(String::new());
                            t.screen.set(Screen::Course);
                        }
                    >
                        {format!("← {heading}")}
                    </button>
                    <span class="read-pos">{move || t.trv("ait.pos", &[("i", &(i + 1).to_string()), ("n", &n.to_string())])}</span>
                    {crate::voice::tutor_button(t)}
                </div>
                {bar((i + 1) * 100 / n)}
                <header class="read-head">
                    <h1>{lo}</h1>
                    <p class="lead">{goal}</p>
                </header>
                {sections} {kp} {ex}
                <div class="read-part">{quiz_view}</div>
                {next}
                <div class="ai-chat">
                    <h4>{move || t.tr("ait.askTutor")}</h4>
                    <div class="ai-msgs" aria-live="polite">
                        {move || {
                            t.chat
                                .get()
                                .into_iter()
                                .map(|(role, text)| {
                                    if role == "user" {
                                        view! { <div class="ai-msg you">{text}</div> }.into_any()
                                    } else {
                                        view! { <div class="ai-msg tutor">{blocks(&text)}</div> }.into_any()
                                    }
                                })
                                .collect_view()
                        }}
                    </div>
                    <Show when=move || !t.chat_err.get().is_empty()><div class="err" role="alert">{move || t.chat_err.get()}</div></Show>
                    {status_line(t, true)}
                    {usage_bar(t)}
                    <form
                        class="ai-ask"
                        novalidate
                        on:submit=move |e| {
                            e.prevent_default();
                            ask(t, topic.clone(), level.clone(), language.clone(), lesson_plain.clone());
                        }
                    >
                        <input maxlength="500" autocomplete="off" aria-label=move || t.tr("ait.askPh") placeholder=move || t.tr("ait.askPh") prop:value=move || t.ask.get() prop:disabled=move || t.busy.get() on:input=move |e| t.ask.set(event_target_value(&e)) />
                        <button class="btn primary" type="submit" disabled=move || t.busy.get()>{move || t.tr("ait.ask")}</button>
                    </form>
                </div>
        </article>
    }
}

fn ask(t: Tutor, topic: String, level: String, language: String, lesson: String) {
    let q: String = t.ask.get_untracked().trim().chars().take(500).collect();
    if q.is_empty() || t.busy.get_untracked() {
        return;
    }
    let hist = t.chat.get_untracked();
    let prov = t.settings.get_untracked().provider;
    t.chat_err.set(String::new());
    t.ask.set(String::new());
    t.status.set(t.tr("ait.stThinking"));
    t.chat.update(|c| c.push(("user".into(), q.clone())));
    spawn_local(async move {
        let p = Params { topic, level, language, lesson, history: hist, question: q, ..Default::default() };
        match run(t, "chat", p).await {
            Ok(Out::Text(s)) => t.chat.update(|c| c.push(("assistant".into(), s))),
            Ok(_) => {}
            Err(e) if e.kind == "stale" => {}
            Err(e) => t.chat_err.set(t.error_text(&e, &prov)),
        }
    });
}

fn submit_quiz(t: Tutor, id: &str, i: usize, quiz: &[core::Question]) {
    let sel = t.quiz_sel.get_untracked();
    if quiz.iter().enumerate().any(|(j, _)| sel.get(j).copied().flatten().is_none()) {
        return t.quiz_err.set(t.tr("ait.errAnswerAll"));
    }
    let answers: Vec<i32> = sel.iter().map(|s| s.map_or(-1, |v| v as i32)).collect();
    let g = core::grade(quiz, &answers);
    t.quiz_err.set(String::new());
    t.quiz_score.set(g.score);
    t.quiz_done.set(true);
    if !t.update_course(id, |c| {
        if let Some(Some(l)) = c.lessons.get_mut(i) {
            l.quiz_best = Some(l.quiz_best.unwrap_or(0).max(g.score as u8));
        }
    }) {
        t.err.set(t.tr("ait.errSaveScore"));
    }
}

// ---------- exam ----------

pub fn open_exam(t: Tutor) {
    let Some(c) = t.current() else { return };
    let (d, n, _) = progress(&c);
    if t.busy.get_untracked() || d != n {
        return;
    }
    t.err.set(String::new());
    t.confirm_del.set(false);
    let enter = move |len: usize| {
        t.exam.set(Some(ExamRun { ans: vec![None; len], ..Default::default() }));
        t.exam_err.set(String::new());
        t.screen.set(Screen::Exam);
        scroll_top();
    };
    if let Some(e) = &c.exam {
        return enter(e.questions.len());
    }
    t.screen.set(Screen::Course);
    t.status.set(t.tr("ait.stExam"));
    let prov = t.settings.get_untracked().provider;
    spawn_local(async move {
        let p = Params { topic: c.topic.clone(), level: c.level.clone(), language: c.language.clone(), outline: Some(c.outline.clone()), lessons: c.lessons.clone(), ..Default::default() };
        match run(t, "exam", p).await {
            Ok(Out::Lines(Checked::Exam(q))) => {
                let len = q.len();
                if !t.update_course(&c.id, |c2| c2.exam = Some(Exam { questions: q, attempts: vec![] })) {
                    return t.err.set(t.tr("ait.errSaveExam"));
                }
                enter(len);
            }
            Ok(_) => t.err.set(t.error_text(&core::err("bad", 200, ""), &prov)),
            Err(e) if e.kind == "stale" => {}
            Err(e) => t.err.set(t.error_text(&e, &prov)),
        }
    });
}

fn exam_view(t: Tutor, c: Course) -> impl IntoView {
    let qs = c.exam.expect("checked by the caller").questions;
    let n = qs.len();
    let letters = ["A", "B", "C", "D"];
    let cid = c.id.clone();
    let qs2 = qs.clone();
    view! {
        <div class="read">
            <div class="read-bar">
                <button class="ai-linkbtn" type="button" on:click=move |_| { t.cancel(); t.err.set(String::new()); t.screen.set(Screen::Course); }>{move || t.tr("ait.backCourse")}</button>
                <span class="read-pos">{move || t.trv("ait.qPos", &[("i", &(t.exam.get().map_or(0, |e| e.idx) + 1).to_string()), ("n", &n.to_string())])}</span>
            </div>
            <header class="read-head">
                <h1>{ let title = c.outline.title.clone(); move || t.trv("ait.examHead", &[("title", &title)]) }</h1>
            </header>
            <form
                class="ai-form"
                novalidate
                on:submit=move |e| e.prevent_default()
            >
                <div class="ai-dots">
                    {(0..n)
                        .map(|k| {
                            view! {
                                <button
                                    type="button"
                                    class="ai-dot"
                                    class:cur=move || t.exam.get().is_some_and(|e| e.idx == k)
                                    class:answered=move || t.exam.get().is_some_and(|e| e.ans.get(k).copied().flatten().is_some())
                                    aria-label=move || {
                                        let a = t.exam.get().is_some_and(|e| e.ans.get(k).copied().flatten().is_some());
                                        t.trv(if a { "ait.qAriaDone" } else { "ait.qAria" }, &[("n", &(k + 1).to_string())])
                                    }
                                    on:click=move |_| t.exam.update(|e| if let Some(e) = e { e.idx = k })
                                >
                                    {k + 1}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                {move || {
                    let i = t.exam.get().map_or(0, |e| e.idx).min(n - 1);
                    let q = qs[i].clone();
                    view! {
                        <ol class="ai-qs" start=(i + 1).to_string()>
                            <li class="ai-q">
                                <p><strong>{q.q.clone()}</strong></p>
                                <div class="ai-opts">
                                    {q
                                        .options
                                        .iter()
                                        .enumerate()
                                        .map(|(k, o)| {
                                            view! {
                                                <label class="ai-opt">
                                                    <input
                                                        type="radio"
                                                        name="eq"
                                                        prop:checked=move || t.exam.get().is_some_and(|e| e.ans.get(i).copied().flatten() == Some(k))
                                                        on:change=move |_| t.exam.update(|e| if let Some(e) = e { e.ans[i] = Some(k) })
                                                    />
                                                    <span>{format!("{}. {}", letters[k], o)}</span>
                                                </label>
                                            }
                                        })
                                        .collect_view()}
                                </div>
                            </li>
                        </ol>
                    }
                }}
                <div class="err" role="alert">{move || t.exam_err.get()}</div>
                {usage_bar(t)}
                <div class="actions">
                    <button class="btn" type="button" disabled=move || t.exam.get().is_none_or(|e| e.idx == 0) on:click=move |_| t.exam.update(|e| if let Some(e) = e { e.idx = e.idx.saturating_sub(1) })>{move || t.tr("ait.back")}</button>
                    <Show
                        when=move || t.exam.get().is_some_and(|e| e.idx + 1 < n)
                        fallback=move || {
                            let (cid, qs) = (cid.clone(), qs2.clone());
                            view! { <button class="btn primary" type="button" on:click=move |_| finish_exam(t, &cid, &qs)>{move || t.tr("ait.finishExam")}</button> }
                        }
                    >
                        <button class="btn primary" type="button" on:click=move |_| t.exam.update(|e| if let Some(e) = e { e.idx = (e.idx + 1).min(n - 1) })>{move || t.tr("ait.next")}</button>
                    </Show>
                </div>
            </form>
        </div>
    }
}

fn finish_exam(t: Tutor, id: &str, qs: &[core::Question]) {
    let Some(run) = t.exam.get_untracked() else { return };
    let missing: Vec<String> = run.ans.iter().enumerate().filter(|(_, a)| a.is_none()).map(|(k, _)| (k + 1).to_string()).collect();
    if !missing.is_empty() {
        let list = format!("{}{}", missing.iter().take(10).cloned().collect::<Vec<_>>().join(", "), if missing.len() > 10 { "…" } else { "" });
        return t.exam_err.set(t.trv("ait.errUnanswered", &[("list", &list)]));
    }
    let answers: Vec<i32> = run.ans.iter().map(|a| a.map_or(-1, |v| v as i32)).collect();
    let g = core::grade(qs, &answers);
    let ok = t.update_course(id, |c| {
        if let Some(e) = &mut c.exam {
            e.attempts.push(core::Attempt { date: today(), score: g.score, max: g.max, answers: answers.clone() });
            if e.attempts.len() > core::MAX_ATTEMPTS {
                e.attempts.remove(0);
            }
        }
    });
    if !ok {
        t.err.set(t.tr("ait.errSaveResult"));
    }
    t.exam.set(Some(ExamRun { done: true, score: g.score, max: g.max, wrong: g.wrong, ..run }));
    t.screen.set(Screen::Result);
    scroll_top();
}

fn result_view(t: Tutor, c: Course) -> impl IntoView {
    let qs = c.exam.clone().expect("checked by the caller").questions;
    let run = t.exam.get_untracked().unwrap_or_default();
    let pct = if run.max > 0 { (run.score as f64 / run.max as f64 * 100.0).round() as usize } else { 0 };
    let letters = ["A", "B", "C", "D"];
    let items = qs
        .iter()
        .enumerate()
        .map(|(j, q)| {
            let a = run.ans.get(j).copied().flatten();
            let good = a == Some(q.answer);
            let yours = match a.and_then(|a| q.options.get(a).map(|o| (a, o))) {
                Some((a, o)) => t.trv("ait.yourAnswerIs", &[("a", &format!("{}. {}", letters[a], o))]),
                None => t.tr("ait.noAnswer"),
            };
            let correct = (!good).then(|| t.trv("ait.correctAnswerIs", &[("a", &format!("{}. {}", letters[q.answer], q.options[q.answer]))]));
            let mark = if good { format!("✓ {}", t.tr("ait.correct")) } else { format!("✗ {}", t.tr("ait.wrong")) };
            view! {
                <li class=if good { "ai-rq right" } else { "ai-rq wrong" }>
                    <p><strong>{format!("{}. {}", j + 1, q.q)}</strong>" "<b class=if good { "ai-ok" } else { "ai-bad" }>{mark}</b></p>
                    <p class="sub">{yours}</p>
                    {correct.map(|c| view! { <p class="sub">{c}</p> })}
                    <p class="ai-expl">{q.explanation.clone()}</p>
                </li>
            }
        })
        .collect_view();
    let any_wrong = !run.wrong.is_empty();
    let (title, topic) = (c.outline.title.clone(), c.topic.clone());
    let revision = move || {
        t.exam.get().and_then(|e| e.revision).map(|v| {
            view! {
                <section class="ai-rev">
                    <h4>{t.tr("ait.revision")}</h4>
                    {v.sections.iter().map(|s| view! { <section class="ai-sec"><h4>{s.heading.clone()}</h4>{blocks(&s.body)}</section> }).collect_view()}
                    {(!v.key_points.is_empty()).then(|| view! { <ul>{v.key_points.iter().map(|k| view! { <li>{k.clone()}</li> }).collect_view()}</ul> })}
                    {(!v.example.is_empty()).then(|| view! { <section class="ai-sec ai-example"><h4>{t.tr("ait.example")}</h4>{blocks(&v.example)}</section> })}
                </section>
            }
        })
    };
    let (course_for_review, missed) = (c.clone(), run.wrong.iter().filter_map(|i| qs.get(*i).cloned()).collect::<Vec<_>>());
    view! {
        <div class="read">
                <div class="read-bar">
                    <button class="ai-linkbtn" type="button" on:click=move |_| { t.cancel(); t.err.set(String::new()); t.screen.set(Screen::Course); }>{move || t.tr("ait.backCourse")}</button>
                </div>
                <header class="read-head">
                    <h1>{move || t.trv("ait.score", &[("a", &run.score.to_string()), ("b", &run.max.to_string()), ("p", &pct.to_string())])}</h1>
                    <p class="lead">{ let title = title.clone(); move || t.trv("ait.resultHead", &[("title", &title)]) }</p>
                </header>
                <Show when=move || !t.err.get().is_empty()><div class="err" role="alert">{move || t.err.get()}</div></Show>
                {status_line(t, true)}
                <div class="actions">
                    <button class="btn primary" type="button" disabled=move || t.exam.get().is_some_and(|e| e.saved) on:click={ let (title, topic, run) = (title.clone(), topic.clone(), run.clone()); move |_| save_grade(t, &title, &topic, &run) }>
                        {move || if t.exam.get().is_some_and(|e| e.saved) { t.tr("ait.savedGrades") } else { t.tr("ait.saveGrades") }}
                    </button>
                    {any_wrong.then(|| view! { <button class="btn" type="button" disabled=move || t.busy.get() on:click={ let (c, m) = (course_for_review.clone(), missed.clone()); move |_| review(t, &c, m.clone()) }>{move || t.tr("ait.review")}</button> })}
                    <button class="btn" type="button" disabled=move || t.busy.get() on:click=move |_| open_exam(t)>{move || t.tr("ait.retake")}</button>
                </div>
                {revision}
                <ol class="ai-qs">{items}</ol>
        </div>
    }
}

fn save_grade(t: Tutor, title: &str, topic: &str, run: &ExamRun) {
    if !run.done || run.saved {
        return;
    }
    let name: String = t.trv("ait.gradeTitle", &[("title", title)]).chars().take(120).collect();
    t.state.update(|s| {
        s.events.push(Event { id: new_id(), kind: "exam".into(), title: name, course: topic.chars().take(60).collect(), date: today(), end_date: String::new(), time: String::new(), score: Some(run.score as f64), max: run.max as f64, note: t.tr("ait.gradeNote"), group: None, sample: false, weight: None, subs: vec![] });
    });
    t.exam.update(|e| if let Some(e) = e { e.saved = true });
}

fn review(t: Tutor, c: &Course, missed: Vec<core::Question>) {
    if t.busy.get_untracked() || missed.is_empty() {
        return;
    }
    t.err.set(String::new());
    t.status.set(t.tr("ait.stRevision"));
    let (prov, c) = (t.settings.get_untracked().provider, c.clone());
    spawn_local(async move {
        let p = Params { topic: c.topic.clone(), level: c.level.clone(), language: c.language.clone(), missed, ..Default::default() };
        match run(t, "revision", p).await {
            Ok(Out::Lines(Checked::Lesson(v))) => t.exam.update(|e| if let Some(e) = e { e.revision = Some(v) }),
            Ok(_) => t.err.set(t.error_text(&core::err("bad", 200, ""), &prov)),
            Err(e) if e.kind == "stale" => {}
            Err(e) => t.err.set(t.error_text(&e, &prov)),
        }
    });
}
