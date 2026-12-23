//! Sync between the PC program and the phone app, at run time (port of the classic page's sync engine, see SYNC.md).
//! PC: the program runs the Wi-Fi door and the relay client (`window.studyDesk.sync`); the page only merges.
//! Phone: the page reaches the PC over Wi-Fi, or the relay, through Capacitor's native HTTP plugin.
//! The merge rules and bytes are in `syncdoc.rs`; the sealed messages are `sync_crypto.rs` (shared with the program).

use crate::ai_core::Course;
use crate::aitutor::Tutor;
use crate::bridge;
use crate::model::{State, STORE_KEY};
use crate::sync_crypto::{self, b64url, derive_keys, from_b64url, open, seal, Envelope, Keys};
use crate::syncdoc::{self, items_of, merge, Conn, Doc, Meta};
use futures::stream::{iter, StreamExt};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::time::Duration;
use wasm_bindgen::{closure::Closure, JsValue};

const CONN_KEY: &str = "sd-sync-conn";
pub const RELAY_KEY: &str = "sd-sync-relay";

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// "off", "waiting", "connected" or "error"
    pub state: &'static str,
    pub text: String,
    pub last: u64,
}

/// What the screens share: the saved connection, how it is going, and the planner it keeps in step.
#[derive(Clone, Copy)]
pub struct Link {
    pub conn: RwSignal<Option<Conn>>,
    pub status: RwSignal<Status>,
    pub state: RwSignal<State>,
    pub ai: Tutor,
    pub open: RwSignal<bool>,
}

impl Link {
    pub fn new(state: RwSignal<State>, ai: Tutor) -> Self {
        Link { conn: RwSignal::new(None), status: RwSignal::new(Status { state: "off", text: "Sync is off".into(), last: 0 }), state, ai, open: RwSignal::new(false) }
    }
}

#[derive(Default)]
struct Rt {
    keys: Option<Keys>,
    busy: bool,
    again: bool,
    force_find: f64,
    subs: Vec<bridge::Subscription>,
    timer: Option<IntervalHandle>,
    publish: Option<TimeoutHandle>,
}

thread_local! { static RT: RefCell<Rt> = RefCell::new(Rt::default()); }

fn rt<R>(f: impl FnOnce(&mut Rt) -> R) -> R {
    RT.with(|r| f(&mut r.borrow_mut()))
}

/// "pc" inside the Windows/Mac program, "phone" inside the Android app, `None` in a plain browser.
pub fn role() -> Option<&'static str> {
    if bridge::has("sync", &["start", "stop", "forget", "publish", "status", "onRequest", "onStatus"]) {
        Some("pc")
    } else if bridge::native_phone() {
        Some("phone")
    } else {
        None
    }
}

// ---------- small helpers ----------

fn now() -> u64 {
    js_sys::Date::now() as u64
}

fn store() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn ls_get(k: &str) -> Option<String> {
    store()?.get_item(k).ok().flatten()
}

pub fn ls_set(k: &str, v: &str) {
    if let Some(s) = store() {
        let _ = s.set_item(k, v);
    }
}

fn ls_del(k: &str) {
    if let Some(s) = store() {
        let _ = s.remove_item(k);
    }
}

fn clock(ms: u64) -> String {
    let d = js_sys::Date::new(&JsValue::from_f64(ms as f64));
    format!("{:02}:{:02}", d.get_hours(), d.get_minutes())
}

fn set_status(s: Link, state: &'static str, text: impl Into<String>, last: Option<u64>) {
    let text = text.into();
    s.status.update(|st| {
        st.last = last.unwrap_or(st.last);
        st.state = state;
        st.text = text;
    });
}

fn done(s: Link) {
    let n = now();
    set_status(s, "connected", format!("Synced {}", clock(n)), Some(n));
}

fn meta_key() -> String {
    format!("{STORE_KEY}:sync")
}

fn save_conn(c: Option<&Conn>) {
    match c {
        Some(c) => ls_set(CONN_KEY, &serde_json::to_string(c).unwrap_or_default()),
        None => ls_del(CONN_KEY),
    }
}

pub fn saved_conn() -> Option<Conn> {
    ls_get(CONN_KEY).and_then(|t| serde_json::from_str::<Conn>(&t).ok()).filter(|c| !c.s.is_empty() && !c.role.is_empty())
}

// ---------- this device's document, and receiving the other one ----------

/// Notices what changed since the last look and returns this device's document.
fn my_doc(s: Link) -> Doc {
    let mut meta = Meta::parse(ls_get(&meta_key()).as_deref());
    let cur = items_of(&s.state.get_untracked(), &s.ai.courses.get_untracked());
    if meta.scan(&cur, None, now()) {
        ls_set(&meta_key(), &serde_json::to_string(&meta).unwrap_or_default());
    }
    meta.doc(&cur)
}

pub struct After {
    pub doc: Doc,
    pub rev: String,
}

/// The merge a device performs when the other device's document arrives. Gives what this device holds afterwards.
fn receive(s: Link, raw: &Value) -> Result<After, ()> {
    let remote = syncdoc::clean(raw).ok_or(())?;
    let local = my_doc(s);
    let n = now();
    let merged = merge(&local, &remote, n);
    let doc = if merged.rev() == local.rev() {
        local
    } else {
        let mut meta = Meta::parse(ls_get(&meta_key()).as_deref());
        let (next, courses) = apply_merged(s, &merged, &mut meta, n);
        let before = s.ai.courses.get_untracked();
        if courses != before && !s.ai.save_courses(courses.clone()) {
            // storage refused: keep what is stored, or the next look would read the missing courses as deletions
            s.ai.courses.set(before);
            return Err(());
        }
        let doc = meta.doc(&items_of(&next, &courses));
        ls_set(&meta_key(), &serde_json::to_string(&meta).unwrap_or_default());
        s.state.set(next);
        doc
    };
    Ok(After { rev: doc.rev(), doc })
}

fn apply_merged(s: Link, merged: &Doc, meta: &mut Meta, n: u64) -> (State, Vec<Course>) {
    let (next, courses) = syncdoc::apply(merged, &s.state.get_untracked(), &s.ai.courses.get_untracked());
    meta.scan(&items_of(&next, &courses), Some(merged), n);
    (next, courses)
}

// ---------- the PC side ----------

fn on_request(s: Link) -> Closure<dyn FnMut(JsValue) -> JsValue> {
    Closure::new(move |msg: JsValue| -> JsValue {
        let msg = bridge::from_js(&msg);
        wasm_bindgen_futures::future_to_promise(async move {
            if msg.get("op") != Some(&json!("sync")) {
                return Err(JsValue::from_str("unknown"));
            }
            let after = receive(s, msg.get("doc").unwrap_or(&Value::Null)).map_err(|_| JsValue::from_str("bad document"))?;
            Ok(bridge::to_js(&json!({ "rev": after.rev, "doc": after.doc.to_value() })))
        })
        .into()
    })
}

fn on_status(s: Link) -> Closure<dyn FnMut(JsValue) -> JsValue> {
    Closure::new(move |p: JsValue| -> JsValue {
        let p = bridge::from_js(&p);
        if let Some(text) = p.get("text").and_then(Value::as_str) {
            let state = match p.get("state").and_then(Value::as_str) {
                Some("connected") => "connected",
                Some("error") => "error",
                _ => "waiting",
            };
            set_status(s, state, text, p.get("lastSync").and_then(Value::as_u64).filter(|t| *t > 0));
        }
        JsValue::UNDEFINED
    })
}

fn publish(s: Link) {
    let doc = my_doc(s);
    spawn_local(async move {
        let _ = bridge::call("sync", "publish", Some(&json!({ "rev": doc.rev(), "doc": doc.to_value() }))).await;
    });
}

// ---------- the phone side: one message to the PC ----------

async fn http(opts: Value) -> Result<(u64, Value), String> {
    let r = bridge::call_plugin("CapacitorHttp", "request", Some(&opts)).await.map_err(|e| e.message)?;
    let mut data = r.get("data").cloned().unwrap_or(Value::Null);
    if let Some(t) = data.as_str() {
        data = serde_json::from_str(t).unwrap_or(Value::Null);
    }
    Ok((r.get("status").and_then(Value::as_u64).unwrap_or(0), data))
}

async fn lan_call(keys: &Keys, dev: &str, addr: &str, mut msg: Value, ms: u32) -> Result<Value, String> {
    msg["t"] = json!(now());
    msg["from"] = json!(dev);
    let body = serde_json::to_value(seal(keys, &msg)).map_err(|e| e.to_string())?;
    let opts = json!({ "url": format!("http://{addr}/v1/x"), "method": "POST", "headers": { "Content-Type": "application/json" }, "data": body, "connectTimeout": ms, "readTimeout": ms });
    let (status, data) = http(opts).await?;
    if status != 200 {
        return Err(format!("http {status}"));
    }
    let env: Envelope = serde_json::from_value(data).map_err(|e| e.to_string())?;
    open(keys, &env).map_err(|e| e.to_string())
}

async fn hello(keys: &Keys, dev: &str, addr: &str, ms: u32) -> Result<(), String> {
    let nonce = sync_crypto::random_id();
    let r = lan_call(keys, dev, addr, json!({ "op": "hello", "nonce": nonce }), ms).await?;
    if r.get("ok") == Some(&json!(true)) && r.get("nonce") == Some(&json!(nonce)) { Ok(()) } else { Err("not the paired PC".into()) }
}

/// Tries a list of addresses at once; the first that answers as the paired PC wins.
async fn first(keys: &Keys, dev: &str, list: Vec<String>, conc: usize, ms: u32) -> Option<String> {
    let mut hits = Box::pin(iter(list).map(|a| async move { hello(keys, dev, &a, ms).await.ok().map(|_| a) }).buffer_unordered(conc).filter_map(|x| async move { x }));
    hits.next().await
}

/// The address that worked last time and the ones in the code (the PC may have moved to the next port), then every address on the same network.
async fn find(c: &Conn, keys: &Keys) -> Option<String> {
    let port = c.p.unwrap_or(47821);
    let mut list: Vec<String> = vec![];
    let mut add = |a: String| {
        if !list.contains(&a) {
            list.push(a);
        }
    };
    if let Some(l) = &c.last {
        add(l.clone());
    }
    for ip in &c.a {
        for k in 0..10 {
            add(format!("{ip}:{}", port + k));
        }
    }
    if let Some(a) = first(keys, &c.dev, list.clone(), 16, 1500).await {
        return Some(a);
    }
    let t = js_sys::Date::now();
    if t < rt(|r| r.force_find) {
        return None;
    }
    rt(|r| r.force_find = t + 60_000.0);
    let seed = c.last.clone().or_else(|| c.a.first().map(|a| format!("{a}:")))?;
    let base: Vec<&str> = seed.split('.').take(3).collect();
    if base.len() != 3 || !base.iter().all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let base = base.join(".");
    let sweep: Vec<String> = (1..=254).map(|i| format!("{base}.{i}:{port}")).filter(|a| !list.contains(a)).collect();
    first(keys, &c.dev, sweep, 32, 700).await
}

async fn lan_use(s: Link, c: &Conn, keys: &Keys, addr: &str) -> Result<(), String> {
    let peek = lan_call(keys, &c.dev, addr, json!({ "op": "peek" }), 4000).await?;
    let mine = my_doc(s);
    let my_rev = mine.rev();
    if !(peek.get("ok") == Some(&json!(true)) && peek.get("rev") == Some(&json!(my_rev))) {
        let r = lan_call(keys, &c.dev, addr, json!({ "op": "sync", "rev": my_rev, "doc": mine.to_value() }), 8000).await?;
        if r.get("ok") != Some(&json!(true)) {
            return Err("refused".into());
        }
        receive(s, r.get("doc").unwrap_or(&Value::Null)).map_err(|_| "bad document".to_string())?;
    }
    if c.last.as_deref() != Some(addr) {
        s.conn.update(|cc| {
            if let Some(cc) = cc {
                cc.last = Some(addr.to_string());
            }
        });
        save_conn(s.conn.get_untracked().as_ref());
    }
    Ok(())
}

async fn lan_tick(s: Link, c: &Conn, keys: &Keys) -> Result<(), String> {
    if let Some(last) = c.last.clone() {
        if lan_use(s, c, keys, &last).await.is_ok() {
            return Ok(());
        }
    }
    set_status(s, "waiting", "Looking for your PC on this Wi-Fi…", None);
    let addr = find(c, keys).await.ok_or("none")?;
    lan_use(s, c, keys, &addr).await
}

// ---------- the relay (phone; the program does the same for the PC) ----------

async fn relay_req(c: &Conn, keys: &Keys, method: &str, body: Option<Value>) -> Result<(u64, Value), String> {
    let mut o = json!({ "url": format!("{}/v1/room/{}", c.r.clone().unwrap_or_default(), keys.room), "method": method, "headers": { "Authorization": format!("Bearer {}", keys.token) }, "connectTimeout": 8000, "readTimeout": 12000 });
    if let Some(b) = body {
        o["headers"]["Content-Type"] = json!("application/json");
        o["data"] = b;
    }
    http(o).await
}

async fn relay_put(c: &Conn, keys: &Keys, rev: &str, doc: Value, prev: &str) -> Result<u64, String> {
    let env = serde_json::to_string(&seal(keys, &json!({ "rev": rev, "doc": doc }))).map_err(|e| e.to_string())?;
    Ok(relay_req(c, keys, "PUT", Some(json!({ "body": env, "prev": prev }))).await?.0)
}

async fn relay_cycle(s: Link, c: &Conn, keys: &Keys) -> Result<(), String> {
    for attempt in 0..3 {
        let (status, data) = relay_req(c, keys, "GET", None).await?;
        if status == 401 {
            return Err("relay refused".into());
        }
        if status != 404 && status != 200 {
            return Err(format!("relay {status}"));
        }
        let mine = my_doc(s);
        let my_rev = mine.rev();
        let put = if status == 404 {
            relay_put(c, keys, &my_rev, mine.to_value(), "0").await?
        } else {
            let env: Envelope = serde_json::from_str(data.get("body").and_then(Value::as_str).unwrap_or("")).map_err(|e| e.to_string())?;
            let plain = open(keys, &env).map_err(|e| e.to_string())?;
            let their_rev = plain.get("rev").and_then(Value::as_str).unwrap_or("").to_string();
            if their_rev == my_rev {
                return Ok(());
            }
            let after = receive(s, plain.get("doc").unwrap_or(&Value::Null)).map_err(|_| "bad document".to_string())?;
            if after.rev == their_rev {
                return Ok(());
            }
            let prev = match data.get("rev") {
                Some(Value::String(t)) => t.clone(),
                Some(v) => v.to_string(),
                None => String::new(),
            };
            relay_put(c, keys, &after.rev, after.doc.to_value(), &prev).await?
        };
        if put == 409 && attempt < 2 {
            continue;
        }
        return if put == 200 { Ok(()) } else { Err(format!("relay {put}")) };
    }
    Err("relay busy".into())
}

/// The timer's tick: a hidden page does not keep a connection busy.
fn timer_tick(s: Link) {
    if !web_sys::window().and_then(|w| w.document()).is_some_and(|d| d.hidden()) {
        phone_tick(s);
    }
}

pub fn phone_tick(s: Link) {
    if rt(|r| std::mem::replace(&mut r.busy, true)) {
        rt(|r| r.again = true);
        return;
    }
    let (conn, keys) = (s.conn.get_untracked(), rt(|r| r.keys.clone()));
    let (Some(c), Some(keys)) = (conn, keys) else {
        rt(|r| r.busy = false);
        return;
    };
    spawn_local(async move {
        let r = match c.m.as_str() {
            "net" => relay_cycle(s, &c, &keys).await,
            "wifi" => lan_tick(s, &c, &keys).await,
            _ => match lan_tick(s, &c, &keys).await {
                Ok(()) => Ok(()),
                Err(_) => relay_cycle(s, &c, &keys).await,
            },
        };
        match r {
            Ok(()) => done(s),
            Err(m) if c.m == "net" => set_status(s, "error", if m.contains("refused") { "The relay does not recognise this connection. Pair again." } else { "Cannot reach the relay. Check the internet connection." }, None),
            Err(_) => set_status(s, "error", "Cannot find your PC. Open Study Desk on the PC and check that both are on the same Wi-Fi.", None),
        }
        let again = rt(|r| {
            r.busy = false;
            std::mem::replace(&mut r.again, false)
        });
        if again {
            set_timeout(move || phone_tick(s), Duration::from_millis(300));
        }
    });
}

// ---------- starting, stopping, noticing changes ----------

fn stop_timers() {
    rt(|r| {
        if let Some(t) = r.timer.take() {
            t.clear();
        }
        if let Some(t) = r.publish.take() {
            t.clear();
        }
        for sub in r.subs.drain(..) {
            sub.stop();
        }
    });
}

/// Starts (or restarts) sync with this connection. The text of a failure is meant to be shown.
pub async fn start(s: Link, mut conn: Conn) -> Result<(), String> {
    stop_timers();
    let secret = from_b64url(&conn.s).map_err(|_| "Could not start sync. Try again.".to_string())?;
    let keys = derive_keys(&secret).map_err(|_| "Could not start sync. Try again.".to_string())?;
    rt(|r| {
        r.keys = Some(keys);
        r.force_find = 0.0;
    });
    s.conn.set(Some(conn.clone()));
    match role() {
        Some("pc") => {
            let subs: Vec<bridge::Subscription> = [bridge::subscribe("sync", "onRequest", on_request(s)), bridge::subscribe("sync", "onStatus", on_status(s))].into_iter().flatten().collect();
            rt(|r| r.subs = subs);
            let arg = json!({ "secretB64": conn.s, "mode": conn.m, "deviceId": conn.dev, "name": if conn.n.is_empty() { "This PC" } else { conn.n.as_str() }, "relayUrl": conn.r.clone().unwrap_or_default() });
            let r = bridge::call("sync", "start", Some(&arg)).await.map_err(|e| if e.message.is_empty() { "Could not start sync.".to_string() } else { e.message });
            let r = match r {
                Ok(r) => r,
                Err(m) => {
                    stop_timers();
                    s.conn.set(None);
                    return Err(m);
                }
            };
            conn.p = r.get("port").and_then(Value::as_u64).map(|p| p as u16).or(conn.p);
            if let Some(a) = r.get("addresses").and_then(Value::as_array) {
                conn.a = a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
            }
            if conn.m != "net" && conn.a.is_empty() {
                let _ = bridge::call("sync", "forget", None).await;
                stop_timers();
                s.conn.set(None);
                return Err("This PC does not seem to be connected to a Wi-Fi or network. Connect it, or choose “Over the internet”.".into());
            }
            save_conn(Some(&conn));
            s.conn.set(Some(conn.clone()));
            publish(s);
            if s.status.get_untracked().state == "off" {
                set_status(s, "waiting", if conn.m == "net" { "Connecting through the relay" } else { "Waiting for your phone" }, None);
            }
        }
        Some("phone") => {
            set_status(s, "waiting", "Connecting…", None);
            save_conn(Some(&conn));
            let every = if conn.m == "net" { 20_000 } else { 5_000 };
            let h = set_interval_with_handle(move || timer_tick(s), Duration::from_millis(every)).ok();
            rt(|r| r.timer = h);
            phone_tick(s);
        }
        _ => {}
    }
    Ok(())
}

/// Stops syncing, removes the saved connection and the stamps; the other device stops syncing until paired again.
pub fn forget(s: Link) {
    let (conn, keys) = (s.conn.get_untracked(), rt(|r| r.keys.clone()));
    stop_timers();
    match role() {
        Some("pc") => spawn_local(async move {
            let _ = bridge::call("sync", "forget", None).await;
        }),
        Some("phone") => {
            if let (Some(c), Some(k)) = (conn, keys) {
                if c.m != "wifi" && c.r.is_some() {
                    spawn_local(async move {
                        let _ = relay_req(&c, &k, "DELETE", None).await;
                    });
                }
            }
        }
        _ => {}
    }
    rt(|r| r.keys = None);
    s.conn.set(None);
    save_conn(None);
    ls_del(&meta_key());
    set_status(s, "off", "Sync is off", None);
}

/// A new pairing as the PC: a fresh secret, shown as a QR code.
pub fn new_pc_connection(mode: &str, relay: &str) -> Conn {
    Conn {
        role: "pc".into(),
        s: b64url(&sync_crypto::random_secret()),
        m: mode.into(),
        n: "Study Desk PC".into(),
        dev: sync_crypto::random_id(),
        p: None,
        a: vec![],
        r: (!relay.is_empty()).then(|| relay.to_string()),
        last: None,
    }
}

/// Starts what was saved last time, and keeps the other device in step with every change from now on.
pub fn boot(s: Link) {
    let Some(role) = role() else { return };
    if let Some(c) = saved_conn().filter(|c| c.role == role) {
        spawn_local(async move {
            if start(s, c).await.is_err() {
                set_status(s, "error", "Sync could not start. Pair again.", None);
            }
        });
    }
    if role == "phone" {
        // the listener lives as long as the app
        let _ = window_event_listener_untyped("visibilitychange", move |_| {
            let hidden = web_sys::window().and_then(|w| w.document()).is_some_and(|d| d.hidden());
            if !hidden && s.conn.get_untracked().is_some() {
                phone_tick(s);
            }
        });
    }
    Effect::new(move |first: Option<()>| {
        s.state.track();
        s.ai.courses.track();
        if first.is_none() || s.conn.get_untracked().is_none() {
            return;
        }
        let wait = if role == "pc" { 300 } else { 800 };
        let h = set_timeout_with_handle(move || if role == "pc" { publish(s) } else { phone_tick(s) }, Duration::from_millis(wait)).ok();
        rt(|r| {
            if let Some(old) = std::mem::replace(&mut r.publish, h) {
                old.clear();
            }
        });
    });
}
