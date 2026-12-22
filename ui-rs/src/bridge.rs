//! The page's doorway to the program around it. Electron and Tauri both put a `window.studyDesk` object on the page
//! (settings, sync, voice, AI); in a plain browser there is none, and every screen then shows its "needs the app" note.
//! Results and errors cross as JSON, so the rest of the interface only sees `serde_json::Value`.

use js_sys::{Function, Reflect};
use serde_json::Value;
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// What a failed call gives back. `kind` and `suggestion` only come from the AI and voice parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BridgeError {
    pub kind: String,
    pub message: String,
    pub suggestion: Option<Value>,
}

fn get(o: &JsValue, k: &str) -> Option<JsValue> {
    let v = Reflect::get(o, &JsValue::from_str(k)).ok()?;
    (!v.is_undefined() && !v.is_null()).then_some(v)
}

/// A dotted path from the window, like `studyDesk.ai.local` or `Capacitor.Plugins.LocalNotifications`.
fn walk(path: &str) -> Option<JsValue> {
    let w: JsValue = web_sys::window()?.into();
    path.split('.').try_fold(w, |cur, part| get(&cur, part))
}

fn offers(full: &str, names: &[&str]) -> bool {
    walk(full).is_some_and(|o| names.iter().all(|n| get(&o, n).is_some_and(|f| f.is_function())))
}

/// True when the program offers `window.studyDesk.<path>` and every named function in it.
pub fn has(path: &str, names: &[&str]) -> bool {
    offers(&format!("studyDesk.{path}"), names)
}

/// True when the phone app offers this Capacitor plugin and every named function in it.
pub fn has_plugin(plugin: &str, names: &[&str]) -> bool {
    offers(&format!("Capacitor.Plugins.{plugin}"), names)
}

pub fn to_js(v: &Value) -> JsValue {
    js_sys::JSON::parse(&v.to_string()).unwrap_or(JsValue::NULL)
}

pub fn from_js(v: &JsValue) -> Value {
    js_sys::JSON::stringify(v).ok().and_then(|s| s.as_string()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

fn failure(e: &JsValue) -> BridgeError {
    let v = from_js(e);
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    // an Error object has its message on a non-enumerable property, so JSON misses it
    let message = text("message").or_else(|| get(e, "message").and_then(|m| m.as_string())).unwrap_or_default();
    BridgeError { kind: text("kind").unwrap_or_else(|| "bad".into()), message, suggestion: v.get("suggestion").filter(|s| s.is_object()).cloned() }
}

fn missing() -> BridgeError {
    BridgeError { kind: "bad".into(), message: String::new(), suggestion: None }
}

/// Calls `window.studyDesk.<path>.<name>(arg)` and waits for its promise.
pub async fn call(path: &str, name: &str, arg: Option<&Value>) -> Result<Value, BridgeError> {
    call_at(&format!("studyDesk.{path}"), name, arg).await
}

/// Calls a function of a phone-app (Capacitor) plugin.
pub async fn call_plugin(plugin: &str, name: &str, arg: Option<&Value>) -> Result<Value, BridgeError> {
    call_at(&format!("Capacitor.Plugins.{plugin}"), name, arg).await
}

async fn call_at(full: &str, name: &str, arg: Option<&Value>) -> Result<Value, BridgeError> {
    let obj = walk(full).ok_or_else(missing)?;
    let f: Function = get(&obj, name).and_then(|f| f.dyn_into().ok()).ok_or_else(missing)?;
    let started = match arg {
        Some(a) => f.call1(&obj, &to_js(a)),
        None => f.call0(&obj),
    };
    let promise = js_sys::Promise::resolve(&started.map_err(|e| failure(&e))?);
    JsFuture::from(promise).await.map(|v| from_js(&v)).map_err(|e| failure(&e))
}

/// Like `call`, but hands JavaScript values through untouched: sound files and microphone samples are binary.
pub async fn call_js(path: &str, name: &str, arg: &JsValue) -> Result<JsValue, BridgeError> {
    let obj = walk(&format!("studyDesk.{path}")).ok_or_else(missing)?;
    let f: Function = get(&obj, name).and_then(|f| f.dyn_into().ok()).ok_or_else(missing)?;
    let promise = js_sys::Promise::resolve(&f.call1(&obj, arg).map_err(|e| failure(&e))?);
    JsFuture::from(promise).await.map_err(|e| failure(&e))
}

// ---------- the download limit (kept in the page, like the classic page does) ----------

const LIMIT_KEY: &str = "study-desk-storage-v1";

fn store() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// The limit in GB; 0 means none.
pub fn limit_gb() -> f64 {
    let raw = store().and_then(|s| s.get_item(LIMIT_KEY).ok().flatten());
    let g = raw.and_then(|r| serde_json::from_str::<Value>(&r).ok()).and_then(|v| v.get("limitGb").and_then(Value::as_f64));
    g.filter(|g| g.is_finite() && *g > 0.0 && *g <= 100_000.0).unwrap_or(0.0)
}

pub fn set_limit_gb(g: f64) {
    if let Some(s) = store() {
        let _ = s.set_item(LIMIT_KEY, &serde_json::json!({ "limitGb": g }).to_string());
    }
}

// ---------- the phone app ----------

/// True inside the Android app (Capacitor with its native HTTP plugin).
pub fn native_phone() -> bool {
    let Some(c) = walk("Capacitor") else { return false };
    let on = get(&c, "isNativePlatform").and_then(|f| f.dyn_into::<Function>().ok()).and_then(|f| f.call0(&c).ok());
    on.is_some_and(|v| v.is_truthy()) && has_plugin("CapacitorHttp", &["request"])
}

// ---------- events from the program ----------

/// A listener given to the program. Dropping it (or calling `stop`) stops the events.
pub struct Subscription {
    stop: Option<Function>,
    _cb: Closure<dyn FnMut(JsValue) -> JsValue>,
}

impl Subscription {
    pub fn stop(self) {
        if let Some(f) = &self.stop {
            let _ = f.call0(&JsValue::NULL);
        }
    }
}

/// `window.studyDesk.<path>.<name>(cb)`; the program calls `cb` with each event and, for requests, waits for the
/// promise `cb` returns. `name` is one of the `on…` functions, which return a function that stops listening.
pub fn subscribe(path: &str, name: &str, cb: Closure<dyn FnMut(JsValue) -> JsValue>) -> Option<Subscription> {
    let obj = walk(&format!("studyDesk.{path}"))?;
    let f: Function = get(&obj, name)?.dyn_into().ok()?;
    let stop = f.call1(&obj, cb.as_ref()).ok().and_then(|r| r.dyn_into::<Function>().ok());
    Some(Subscription { stop, _cb: cb })
}
