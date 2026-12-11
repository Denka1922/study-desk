//! Runs one sync pairing on the PC: the "Same Wi-Fi" door, the optional relay, and the hand-over to the app window
//! (which owns the data). Port of desktop/sync/service.js. The message texts are the same English texts as before.

use super::lan::{GetKeys, LanServer, OnMessage};
use super::page::Page;
use super::relay::{clean_relay_url, Kind, Relay, RelayError};
use crate::sync_crypto::{derive_keys, from_b64url, open, seal, Envelope, Keys};
use serde_json::{json, Value};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const MODES: [&str; 3] = ["wifi", "net", "both"];
const ASK_TIMEOUT: Duration = Duration::from_secs(15);

pub type Emit = Arc<dyn Fn(Value) + Send + Sync>;
pub type MakeLan = Arc<dyn Fn(GetKeys, OnMessage) -> Result<LanServer, String> + Send + Sync>;
pub type MakeRelay = Arc<dyn Fn(&str, &Keys) -> Result<Arc<dyn Relay>, RelayError> + Send + Sync>;

#[derive(Clone, Copy)]
pub struct Timing {
    /// a relay check every so often
    pub cycle: Duration,
    /// a relay check soon after a change
    pub quick: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { cycle: Duration::from_secs(20), quick: Duration::from_millis(600) }
    }
}

#[derive(Clone)]
pub struct Deps {
    pub page: Arc<dyn Page>,
    pub emit: Emit,
    pub make_lan: MakeLan,
    pub make_relay: MakeRelay,
    /// the PC's private network addresses, best first (shown to the phone in the pairing code)
    pub addresses: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    pub now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// local clock text "HH:MM" for a time in ms
    pub hhmm: Arc<dyn Fn(u64) -> String + Send + Sync>,
    pub timing: Timing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StartArgs {
    pub secret_b64: String,
    pub mode: String,
    pub name: String,
    pub relay_url: String,
}

#[derive(Clone)]
struct Cfg {
    keys: Keys,
    mode: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Latest {
    rev: String,
    doc: Value,
}

struct State {
    cfg: Option<Cfg>,
    lan: Option<LanServer>,
    relay: Option<Arc<dyn Relay>>,
    latest: Option<Latest>,
    last_sync: u64,
    last_status: Value,
    running: bool,
    again: bool,
    quick_at: Option<Instant>,
    cycle_at: Option<Instant>,
    /// bumped by stop(), so an old timer thread knows to end
    gen: u64,
}

fn off_status() -> Value {
    json!({ "state": "off", "text": "Sync is off", "lastSync": 0, "mode": "off" })
}

struct Inner {
    deps: Deps,
    state: Mutex<State>,
    wake: Condvar,
}

enum CycleError {
    Relay(RelayError),
    Unreadable,
    Other,
}

impl From<RelayError> for CycleError {
    fn from(e: RelayError) -> Self {
        CycleError::Relay(e)
    }
}

pub struct SyncService {
    inner: Arc<Inner>,
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn status(&self, state: &str, text: &str) {
        let v = {
            let mut st = self.lock();
            let mode = st.cfg.as_ref().map_or("off", |c| c.mode.as_str()).to_string();
            let v = json!({ "state": state, "text": text, "lastSync": st.last_sync, "mode": mode });
            st.last_status = v.clone();
            v
        };
        (self.deps.emit)(v);
    }

    fn synced(&self) {
        let now = (self.deps.now_ms)();
        self.lock().last_sync = now;
        self.status("connected", &format!("Synced {}", (self.deps.hhmm)(now)));
    }

    fn schedule_quick(&self) {
        let mut st = self.lock();
        if st.relay.is_some() {
            st.quick_at = Some(Instant::now() + self.deps.timing.quick);
            self.wake.notify_all();
        }
    }

    /// The page merges the other side's data into its own and gives back what both should now hold.
    fn page_merge(&self, rev: &str, doc: &Value) -> Result<Latest, String> {
        let r = self.deps.page.ask(json!({ "op": "sync", "rev": rev, "doc": doc }), ASK_TIMEOUT)?;
        match (r["rev"].as_str(), r["doc"].is_object()) {
            (Some(rev), true) => {
                let l = Latest { rev: rev.to_string(), doc: r["doc"].clone() };
                self.lock().latest = Some(l.clone());
                Ok(l)
            }
            _ => Err("The app window gave an unexpected answer.".into()),
        }
    }

    /// What the phone asks over the Wi-Fi door.
    fn on_message(&self, msg: Value) -> Result<Value, String> {
        let Some(o) = msg.as_object() else { return Err("bad message".into()) };
        let (name, rev) = {
            let st = self.lock();
            (st.cfg.as_ref().map(|c| c.name.clone()), st.latest.as_ref().map(|l| l.rev.clone()).unwrap_or_default())
        };
        match o.get("op").and_then(Value::as_str) {
            Some("hello") => {
                let nonce: String = as_text(o.get("nonce").unwrap_or(&Value::Null)).chars().take(100).collect();
                Ok(json!({ "ok": true, "nonce": nonce, "name": name.ok_or("not paired")?, "rev": rev }))
            }
            Some("peek") => Ok(json!({ "ok": true, "rev": rev })),
            Some("sync") => {
                let (Some(phone_rev), Some(doc)) = (o.get("rev").and_then(Value::as_str), o.get("doc").filter(|d| d.is_object())) else { return Err("bad sync".into()) };
                let r = self.page_merge(phone_rev, doc)?;
                self.synced();
                self.schedule_quick();
                Ok(json!({ "ok": true, "rev": r.rev, "doc": r.doc }))
            }
            _ => Err("unknown op".into()),
        }
    }

    fn relay_status(&self, e: &CycleError) {
        let text = match e {
            CycleError::Unreadable => "The relay holds data this connection cannot read. Pair again.",
            CycleError::Relay(r) => match r.kind {
                Kind::Network => "Cannot reach the relay. Check the internet connection.",
                Kind::Auth => "The relay does not recognise this connection. Pair again.",
                Kind::TooBig => "Your data is too big for the relay (2 MB).",
                _ => "The relay had a problem. Will try again.",
            },
            CycleError::Other => "The relay had a problem. Will try again.",
        };
        self.status("error", text);
    }

    fn one_cycle(&self, relay: &Arc<dyn Relay>) -> Result<(), CycleError> {
        let (keys, latest) = {
            let st = self.lock();
            (st.cfg.as_ref().map(|c| c.keys.clone()), st.latest.clone())
        };
        let Some(keys) = keys else { return Ok(()) };
        let sealed = |l: &Latest| serde_json::to_string(&seal(&keys, &json!({ "rev": l.rev, "doc": l.doc }))).map_err(|_| CycleError::Other);
        let Some(remote) = relay.get()? else {
            // nothing on the relay yet: put what we have
            if let Some(l) = latest {
                relay.put(&sealed(&l)?, Some("0"))?;
                self.synced();
            }
            return Ok(());
        };
        let plain = serde_json::from_str::<Envelope>(&remote.body).ok().and_then(|e| open(&keys, &e).ok()).ok_or(CycleError::Unreadable)?;
        let (Some(rev), true) = (plain["rev"].as_str(), plain["doc"].is_object()) else { return Err(CycleError::Unreadable) };
        if latest.as_ref().is_some_and(|l| l.rev == rev) {
            self.synced();
            return Ok(());
        }
        let merged = self.page_merge(rev, &plain["doc"]).map_err(|_| CycleError::Other)?;
        if merged.rev != rev {
            relay.put(&sealed(&merged)?, Some(&remote.rev))?;
        }
        self.synced();
        Ok(())
    }

    fn run_cycle(&self) {
        let relay = {
            let mut st = self.lock();
            let Some(r) = st.relay.clone() else { return };
            if st.running {
                st.again = true;
                return;
            }
            st.running = true;
            r
        };
        for n in 0..3 {
            match self.one_cycle(&relay) {
                Ok(()) => break,
                // someone wrote between our read and our write: read again (the merge keeps every change)
                Err(CycleError::Relay(e)) if e.kind == Kind::Conflict && n < 2 => continue,
                Err(e) => {
                    self.relay_status(&e);
                    break;
                }
            }
        }
        let again = {
            let mut st = self.lock();
            st.running = false;
            std::mem::take(&mut st.again) && st.relay.is_some()
        };
        if again {
            self.schedule_quick();
        }
    }

    /// The timer thread of one pairing: a check every `cycle`, and a quick one soon after a change.
    fn runner(self: Arc<Self>, gen: u64) {
        let mut st = self.lock();
        loop {
            if st.gen != gen || st.relay.is_none() {
                return;
            }
            let now = Instant::now();
            let due = st.quick_at.is_some_and(|t| t <= now) || st.cycle_at.is_some_and(|t| t <= now);
            if due {
                st.quick_at = None;
                st.cycle_at = None;
                drop(st);
                self.run_cycle();
                st = self.lock();
                if st.gen == gen && st.relay.is_some() {
                    st.cycle_at = Some(Instant::now() + self.deps.timing.cycle);
                }
                continue;
            }
            // asleep until the next check: no polling
            st = match [st.quick_at, st.cycle_at].into_iter().flatten().min() {
                Some(t) => self.wake.wait_timeout(st, t.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0,
                None => self.wake.wait(st).unwrap_or_else(|e| e.into_inner()),
            };
        }
    }
}

impl SyncService {
    pub fn new(deps: Deps) -> Self {
        let state = State { cfg: None, lan: None, relay: None, latest: None, last_sync: 0, last_status: off_status(), running: false, again: false, quick_at: None, cycle_at: None, gen: 0 };
        SyncService { inner: Arc::new(Inner { deps, state: Mutex::new(state), wake: Condvar::new() }) }
    }

    pub fn status(&self) -> Value {
        self.inner.lock().last_status.clone()
    }

    pub fn is_running(&self) -> bool {
        self.inner.lock().cfg.is_some()
    }

    pub fn stop(&self) {
        let lan = {
            let mut st = self.inner.lock();
            st.gen += 1;
            st.quick_at = None;
            st.cycle_at = None;
            st.relay = None;
            st.cfg = None;
            st.last_sync = 0;
            st.again = false;
            st.last_status = off_status();
            st.lan.take()
        };
        self.inner.wake.notify_all();
        if let Some(l) = lan {
            l.stop(); // not under the lock: a request that is being answered may need it
        }
        (self.inner.deps.emit)(off_status());
    }

    pub fn start(&self, a: &StartArgs) -> Result<Value, String> {
        self.stop();
        if !MODES.contains(&a.mode.as_str()) {
            return Err("Choose how the devices connect.".into());
        }
        let secret = from_b64url(&a.secret_b64).ok().filter(|s| s.len() == 32).ok_or("The pairing secret is not valid.")?;
        let keys = derive_keys(&secret).map_err(|e| e.to_string())?;
        let relay_url = if a.mode == "wifi" { String::new() } else { clean_relay_url(&a.relay_url).ok_or("The relay address must start with https://")? };
        let name: String = a.name.chars().take(40).collect();
        self.inner.lock().cfg = Some(Cfg { keys: keys.clone(), mode: a.mode.clone(), name: if name.is_empty() { "This PC".into() } else { name } });

        let mut port = None;
        if a.mode != "net" {
            let (i1, i2) = (self.inner.clone(), self.inner.clone());
            let get_keys: GetKeys = Arc::new(move || i1.lock().cfg.as_ref().map(|c| c.keys.clone()));
            let on_message: OnMessage = Arc::new(move |m| i2.on_message(m));
            match (self.inner.deps.make_lan)(get_keys, on_message) {
                Ok(l) => {
                    port = Some(l.port());
                    self.inner.lock().lan = Some(l);
                }
                Err(e) => {
                    self.inner.lock().cfg = None;
                    return Err(e);
                }
            }
        }
        if a.mode != "wifi" {
            let relay = match (self.inner.deps.make_relay)(&relay_url, &keys) {
                Ok(r) => r,
                Err(e) => {
                    self.stop();
                    return Err(e.message);
                }
            };
            let gen = {
                let mut st = self.inner.lock();
                st.relay = Some(relay);
                st.cycle_at = Some(Instant::now() + self.inner.deps.timing.cycle);
                st.quick_at = Some(Instant::now() + self.inner.deps.timing.quick);
                st.gen
            };
            let inner = self.inner.clone();
            std::thread::Builder::new().name("sync-relay".into()).spawn(move || inner.runner(gen)).map_err(|e| e.to_string())?;
        }
        self.inner.status("waiting", if a.mode == "net" { "Connecting through the relay" } else { "Waiting for your phone" });
        let addresses = if a.mode == "net" { vec![] } else { (self.inner.deps.addresses)() };
        let mut out = json!({ "ok": true, "addresses": addresses });
        if let Some(p) = port {
            out["port"] = json!(p);
        }
        Ok(out)
    }

    /// The page tells us its data now (after every change), so a phone's `peek` is answered without waking the page.
    pub fn publish(&self, rev: &str, doc: &Value) {
        self.inner.lock().latest = Some(Latest { rev: rev.to_string(), doc: doc.clone() });
        self.inner.schedule_quick();
    }

    /// "Forget this connection": remove the relay room if we can, then stop.
    pub fn forget(&self) {
        let relay = self.inner.lock().relay.clone();
        if let Some(r) = relay {
            let _ = r.del(); // the room expires by itself; the local pairing is removed anyway
        }
        self.stop();
    }

    /// One relay check now (also used by the tests).
    pub fn run_cycle(&self) {
        self.inner.run_cycle();
    }
}

impl Drop for SyncService {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::super::lan::LanConfig;
    use super::super::relay::Remote;
    use super::*;
    use crate::sync_crypto::{b64url, seal as seal_msg};
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpStream};

    const SECRET: [u8; 32] = [5u8; 32];

    fn keys() -> Keys {
        derive_keys(&SECRET).unwrap()
    }

    /// The page: merges by taking the larger `n` and keeps a record of what it was asked.
    struct FakePage {
        asked: Mutex<Vec<Value>>,
        fail: Mutex<bool>,
    }
    impl Page for FakePage {
        fn ask(&self, msg: Value, _t: Duration) -> Result<Value, String> {
            self.asked.lock().unwrap().push(msg.clone());
            if *self.fail.lock().unwrap() {
                return Err("The app window did not answer.".into());
            }
            Ok(json!({ "rev": format!("merged-{}", msg["rev"].as_str().unwrap()), "doc": { "merged": true, "from": msg["doc"].clone() } }))
        }
    }

    /// A relay in memory with the same rules as relay/worker.js (rev counter, stale `prev` is a conflict).
    #[derive(Default)]
    struct MemRelay {
        room: Mutex<Option<(u64, String)>>,
        puts: Mutex<Vec<(String, Option<String>)>>,
        dels: Mutex<u32>,
        /// One entry per call, in order: Some(error) fails that call, None lets it work. When empty, calls work.
        script: Mutex<Vec<Option<RelayError>>>,
    }
    impl MemRelay {
        fn scripted(&self) -> Result<(), RelayError> {
            let mut v = self.script.lock().unwrap();
            match (!v.is_empty()).then(|| v.remove(0)).flatten() {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }
    }
    impl Relay for MemRelay {
        fn get(&self) -> Result<Option<Remote>, RelayError> {
            self.scripted()?;
            Ok(self.room.lock().unwrap().as_ref().map(|(r, b)| Remote { rev: r.to_string(), body: b.clone() }))
        }
        fn put(&self, body: &str, prev: Option<&str>) -> Result<String, RelayError> {
            self.scripted()?;
            let mut room = self.room.lock().unwrap();
            let cur = room.as_ref().map_or(0, |(r, _)| *r);
            if prev.is_some_and(|p| p != cur.to_string()) {
                return Err(RelayError { kind: Kind::Conflict, message: "Another device wrote first.".into(), rev: Some(cur.to_string()) });
            }
            self.puts.lock().unwrap().push((body.to_string(), prev.map(String::from)));
            *room = Some((cur + 1, body.to_string()));
            Ok((cur + 1).to_string())
        }
        fn del(&self) -> Result<(), RelayError> {
            *self.dels.lock().unwrap() += 1;
            *self.room.lock().unwrap() = None;
            Ok(())
        }
    }
    fn conflict() -> RelayError {
        RelayError { kind: Kind::Conflict, message: "Another device wrote first.".into(), rev: Some(String::new()) }
    }

    struct Rig {
        svc: SyncService,
        page: Arc<FakePage>,
        relay: Arc<MemRelay>,
        events: Arc<Mutex<Vec<Value>>>,
    }

    fn rig(timing: Timing) -> Rig {
        let page = Arc::new(FakePage { asked: Mutex::new(vec![]), fail: Mutex::new(false) });
        let relay = Arc::new(MemRelay::default());
        let events = Arc::new(Mutex::new(vec![]));
        let (ev, r2) = (events.clone(), relay.clone());
        let deps = Deps {
            page: page.clone(),
            emit: Arc::new(move |v| ev.lock().unwrap().push(v)),
            make_lan: Arc::new(|k, m| LanServer::start(LanConfig { host: Ipv4Addr::LOCALHOST.into(), port_start: 0, port_end: 0, answer_timeout: Duration::from_secs(5) }, k, m)),
            make_relay: Arc::new(move |_url, _keys| Ok(r2.clone() as Arc<dyn Relay>)),
            addresses: Arc::new(|| vec!["192.168.1.20".into()]),
            now_ms: Arc::new(|| 1_700_000_000_000),
            hhmm: Arc::new(|_| "12:34".into()),
            timing,
        };
        Rig { svc: SyncService::new(deps), page, relay, events }
    }

    fn slow() -> Timing {
        Timing { cycle: Duration::from_secs(3600), quick: Duration::from_secs(3600) }
    }

    fn args(mode: &str) -> StartArgs {
        StartArgs { secret_b64: b64url(&SECRET), mode: mode.into(), name: "My PC".into(), relay_url: "https://relay.example".into() }
    }

    fn last_status(r: &Rig) -> (String, String) {
        let v = r.events.lock().unwrap().last().cloned().unwrap();
        (v["state"].as_str().unwrap().to_string(), v["text"].as_str().unwrap().to_string())
    }

    fn sealed_remote(doc_rev: &str) -> String {
        serde_json::to_string(&seal_msg(&keys(), &json!({ "rev": doc_rev, "doc": { "items": {} } }))).unwrap()
    }

    fn phone(port: u16, msg: &Value) -> Value {
        let body = serde_json::to_vec(&seal_msg(&keys(), msg)).unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.write_all(format!("POST /v1/x HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).unwrap();
        s.write_all(&body).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert!(out.starts_with("HTTP/1.1 200"), "{out}");
        let env: Envelope = serde_json::from_str(out.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        open(&keys(), &env).unwrap()
    }

    #[test]
    fn start_checks_its_input_with_plain_messages() {
        let r = rig(slow());
        let mut bad = args("carrier-pigeon");
        assert_eq!(r.svc.start(&bad).unwrap_err(), "Choose how the devices connect.");
        bad = args("wifi");
        bad.secret_b64 = "short".into();
        assert_eq!(r.svc.start(&bad).unwrap_err(), "The pairing secret is not valid.");
        let mut no_relay = args("net");
        no_relay.relay_url = "http://evil.example".into();
        assert_eq!(r.svc.start(&no_relay).unwrap_err(), "The relay address must start with https://");
        assert!(!r.svc.is_running());
        assert_eq!(r.svc.status()["state"], "off");
    }

    #[test]
    fn wifi_phone_can_hello_peek_and_sync_over_a_real_socket() {
        let r = rig(slow());
        let out = r.svc.start(&args("wifi")).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["addresses"], json!(["192.168.1.20"]));
        let port = out["port"].as_u64().unwrap() as u16;
        assert_eq!(last_status(&r), ("waiting".into(), "Waiting for your phone".into()));

        // before the page has published anything the rev is empty
        let hello = phone(port, &json!({"op": "hello", "t": 1, "from": "ph", "nonce": "abc123"}));
        assert_eq!(hello, json!({"ok": true, "nonce": "abc123", "name": "My PC", "rev": ""}));
        r.svc.publish("r1", &json!({"items": {}}));
        assert_eq!(phone(port, &json!({"op": "peek", "t": 1, "from": "ph"})), json!({"ok": true, "rev": "r1"}));
        assert!(r.page.asked.lock().unwrap().is_empty(), "peek and hello never wake the page");

        let synced = phone(port, &json!({"op": "sync", "t": 1, "from": "ph", "rev": "p9", "doc": {"items": {"a": 1}}}));
        assert_eq!(synced["rev"], "merged-p9");
        assert_eq!(synced["doc"]["from"], json!({"items": {"a": 1}}));
        assert_eq!(last_status(&r), ("connected".into(), "Synced 12:34".into()));
        assert_eq!(phone(port, &json!({"op": "peek", "t": 1, "from": "ph"}))["rev"], "merged-p9");
        r.svc.stop();
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "the door is closed after stop");
    }

    #[test]
    fn a_long_nonce_is_cut_and_a_bad_op_is_refused() {
        let r = rig(slow());
        let port = r.svc.start(&args("wifi")).unwrap()["port"].as_u64().unwrap() as u16;
        let hello = phone_try(port, &json!({"op": "hello", "nonce": "x".repeat(300)}));
        assert_eq!(hello.unwrap()["nonce"].as_str().unwrap().len(), 100);
        assert!(phone_try(port, &json!({"op": "sync", "rev": "r"})).is_none()); // no doc
        assert!(phone_try(port, &json!({"op": "delete-everything"})).is_none());
    }

    fn phone_try(port: u16, msg: &Value) -> Option<Value> {
        let body = serde_json::to_vec(&seal_msg(&keys(), msg)).unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.write_all(format!("POST /v1/x HTTP/1.1\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).unwrap();
        s.write_all(&body).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out.starts_with("HTTP/1.1 200").then(|| open(&keys(), &serde_json::from_str(out.split("\r\n\r\n").nth(1).unwrap()).unwrap()).unwrap())
    }

    #[test]
    fn relay_first_cycle_puts_what_we_have_with_prev_zero() {
        let r = rig(slow());
        r.svc.start(&args("net")).unwrap();
        r.svc.run_cycle();
        assert!(r.relay.puts.lock().unwrap().is_empty(), "nothing to put before the page published");
        r.svc.publish("r1", &json!({"items": {}}));
        r.svc.run_cycle();
        let puts = r.relay.puts.lock().unwrap();
        assert_eq!(puts.len(), 1);
        assert_eq!(puts[0].1.as_deref(), Some("0"));
        let env: Envelope = serde_json::from_str(&puts[0].0).unwrap();
        assert_eq!(open(&keys(), &env).unwrap(), json!({"rev": "r1", "doc": {"items": {}}}));
        drop(puts);
        assert_eq!(last_status(&r), ("connected".into(), "Synced 12:34".into()));
    }

    #[test]
    fn relay_cycle_merges_other_devices_data_and_writes_with_the_revision_it_read() {
        let r = rig(slow());
        r.svc.start(&args("net")).unwrap();
        *r.relay.room.lock().unwrap() = Some((4, sealed_remote("other")));
        r.svc.publish("mine", &json!({"items": {}}));
        r.svc.run_cycle();
        assert_eq!(r.page.asked.lock().unwrap().len(), 1);
        let puts = r.relay.puts.lock().unwrap();
        assert_eq!(puts[0].1.as_deref(), Some("4"));
        assert_eq!(open(&keys(), &serde_json::from_str(&puts[0].0).unwrap()).unwrap()["rev"], "merged-other");
    }

    #[test]
    fn same_revision_means_nothing_to_do() {
        let r = rig(slow());
        r.svc.start(&args("net")).unwrap();
        *r.relay.room.lock().unwrap() = Some((1, sealed_remote("same")));
        r.svc.publish("same", &json!({"items": {}}));
        r.svc.run_cycle();
        assert!(r.page.asked.lock().unwrap().is_empty() && r.relay.puts.lock().unwrap().is_empty());
        assert_eq!(last_status(&r).0, "connected");
    }

    #[test]
    fn a_conflict_reads_again_and_the_third_try_can_succeed() {
        let r = rig(slow());
        r.svc.start(&args("net")).unwrap();
        *r.relay.room.lock().unwrap() = Some((1, sealed_remote("other")));
        r.svc.publish("mine", &json!({"items": {}}));
        // get ok, put conflicts; get ok, put conflicts; get ok, put ok
        *r.relay.script.lock().unwrap() = vec![None, Some(conflict()), None, Some(conflict()), None];
        r.svc.run_cycle();
        assert_eq!(r.page.asked.lock().unwrap().len(), 3, "it merged again each time");
        assert_eq!(r.relay.puts.lock().unwrap().len(), 1);
        assert_eq!(last_status(&r).0, "connected");
    }

    #[test]
    fn three_conflicts_in_a_row_give_up_until_the_next_check() {
        let r = rig(slow());
        r.svc.start(&args("net")).unwrap();
        *r.relay.room.lock().unwrap() = Some((1, sealed_remote("other")));
        r.svc.publish("mine", &json!({"items": {}}));
        *r.relay.script.lock().unwrap() = vec![None, Some(conflict()), None, Some(conflict()), None, Some(conflict())];
        r.svc.run_cycle();
        assert_eq!(r.page.asked.lock().unwrap().len(), 3);
        assert!(r.relay.puts.lock().unwrap().is_empty());
        assert_eq!(last_status(&r), ("error".into(), "The relay had a problem. Will try again.".into()));
    }

    #[test]
    fn errors_show_plain_status_texts() {
        let r = rig(slow());
        r.svc.start(&args("net")).unwrap();
        let cases = [
            (RelayError { kind: Kind::Network, message: String::new(), rev: None }, "Cannot reach the relay. Check the internet connection."),
            (RelayError { kind: Kind::Auth, message: String::new(), rev: None }, "The relay does not recognise this connection. Pair again."),
            (RelayError { kind: Kind::TooBig, message: String::new(), rev: None }, "Your data is too big for the relay (2 MB)."),
            (RelayError { kind: Kind::Server, message: String::new(), rev: None }, "The relay had a problem. Will try again."),
        ];
        for (e, text) in cases {
            r.relay.script.lock().unwrap().push(Some(e));
            r.svc.run_cycle();
            assert_eq!(last_status(&r), ("error".into(), text.into()));
        }
        // data sealed with another key
        let other = derive_keys(&[1u8; 32]).unwrap();
        *r.relay.room.lock().unwrap() = Some((1, serde_json::to_string(&seal_msg(&other, &json!({"rev": "x", "doc": {}}))).unwrap()));
        r.svc.run_cycle();
        assert_eq!(last_status(&r).1, "The relay holds data this connection cannot read. Pair again.");
        // not even an envelope
        *r.relay.room.lock().unwrap() = Some((2, "garbage".into()));
        r.svc.run_cycle();
        assert_eq!(last_status(&r).1, "The relay holds data this connection cannot read. Pair again.");
        // page does not answer
        *r.relay.room.lock().unwrap() = Some((3, sealed_remote("other")));
        *r.page.fail.lock().unwrap() = true;
        r.svc.run_cycle();
        assert_eq!(last_status(&r), ("error".into(), "The relay had a problem. Will try again.".into()));
    }

    #[test]
    fn a_change_triggers_a_quick_relay_check_by_itself() {
        let r = rig(Timing { cycle: Duration::from_secs(3600), quick: Duration::from_millis(30) });
        r.svc.start(&args("net")).unwrap();
        r.svc.publish("r1", &json!({"items": {}}));
        let t = Instant::now();
        while r.relay.puts.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(r.relay.puts.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_regular_cycle_runs_too_and_stops_with_the_pairing() {
        let r = rig(Timing { cycle: Duration::from_millis(40), quick: Duration::from_secs(3600) });
        r.svc.publish("r1", &json!({"items": {}}));
        r.svc.start(&args("net")).unwrap();
        let t = Instant::now();
        while r.relay.puts.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(r.relay.puts.lock().unwrap().len(), 1);
        r.svc.stop();
        let n = *r.relay.room.lock().unwrap().as_ref().map(|(n, _)| n).unwrap();
        *r.relay.room.lock().unwrap() = Some((n, sealed_remote("later")));
        std::thread::sleep(Duration::from_millis(200));
        assert!(r.page.asked.lock().unwrap().is_empty(), "no checks after stop");
    }

    #[test]
    fn forget_removes_the_room_and_stops() {
        let r = rig(slow());
        r.svc.start(&args("both")).unwrap();
        r.svc.forget();
        assert_eq!(*r.relay.dels.lock().unwrap(), 1);
        assert!(!r.svc.is_running());
        assert_eq!(r.svc.status(), off_status());
    }

    #[test]
    fn both_gives_a_port_and_net_gives_no_port_and_no_addresses() {
        let r = rig(slow());
        let both = r.svc.start(&args("both")).unwrap();
        assert!(both["port"].is_u64());
        assert_eq!(both["addresses"], json!(["192.168.1.20"]));
        let net = r.svc.start(&args("net")).unwrap();
        assert!(net.get("port").is_none());
        assert_eq!(net["addresses"], json!([]));
        assert_eq!(last_status(&r), ("waiting".into(), "Connecting through the relay".into()));
    }

    #[test]
    fn restarting_keeps_the_data_the_page_published() {
        let r = rig(slow());
        r.svc.start(&args("wifi")).unwrap();
        r.svc.publish("r7", &json!({"items": {}}));
        let port = r.svc.start(&args("wifi")).unwrap()["port"].as_u64().unwrap() as u16;
        assert_eq!(phone(port, &json!({"op": "peek"}))["rev"], "r7");
    }
}
