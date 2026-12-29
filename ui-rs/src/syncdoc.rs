//! The sync document: what a device holds, how two devices' documents are merged, the pairing code, and the saved
//! connection. Port of the classic page's sync logic (see SYNC.md); the bytes written (canonical text, hashes, revisions)
//! match it exactly so a classic page and this page can sync with each other. Plain logic, tested natively.

use crate::ai_core::{self, Course};
use crate::model::{self, State};
use crate::sync_crypto::{from_b64url, b64url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const GONE_DAYS: u64 = 90;
pub const MAX_ITEMS: usize = 5000;
const KINDS: [&str; 7] = ["event", "task", "link", "course", "group", "class", "focus"];
const DAY_MS: u64 = 86_400_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub k: String,
    pub u: u64,
    pub d: Value,
}

/// `items` by id (newest known version) and `gone`: ids deleted, with the time they were.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub items: BTreeMap<String, Entry>,
    pub gone: BTreeMap<String, u64>,
}

pub fn id_ok(s: &str) -> bool {
    (1..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

// ---------- canonical text, change hash, revision ----------

fn number(n: &serde_json::Number) -> String {
    match n.as_f64() {
        Some(0.0) => "0".into(),
        Some(f) if f.fract() == 0.0 && f.abs() < 1e21 => format!("{f:.0}"),
        Some(f) => format!("{f}"),
        None => n.to_string(),
    }
}

/// JSON with sorted keys, written like JavaScript's JSON.stringify (so `100.0` is `100`).
pub fn canon(v: &Value) -> String {
    match v {
        Value::Number(n) => number(n),
        Value::Array(a) => format!("[{}]", a.iter().map(canon).collect::<Vec<_>>().join(",")),
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort_by_key(|k| k.encode_utf16().collect::<Vec<u16>>());
            let parts: Vec<String> = keys.into_iter().map(|k| format!("{}:{}", Value::String(k.clone()), canon(&o[k]))).collect();
            format!("{{{}}}", parts.join(","))
        }
        other => other.to_string(),
    }
}

/// Only used to notice that an item changed on this device (the classic page's sHash).
pub fn hash(s: &str) -> String {
    let (mut a, mut b) = (0x811c_9dc5_u32, 0x0100_0193_u32 ^ 0x5bd1_e995);
    let mut len = 0usize;
    for c in s.encode_utf16() {
        len += 1;
        a ^= u32::from(c);
        a = a.wrapping_mul(0x0100_0193);
        b ^= u32::from(c);
        b = b.wrapping_mul(0x85eb_ca6b);
        b ^= b >> 13;
    }
    format!("{a:x}{b:x}{len:x}")
}

fn entries_value(items: &BTreeMap<String, Entry>) -> Value {
    Value::Object(items.iter().map(|(id, e)| (id.clone(), json!({ "k": e.k, "u": e.u, "d": e.d }))).collect())
}

fn gone_value(gone: &BTreeMap<String, u64>) -> Value {
    Value::Object(gone.iter().map(|(id, t)| (id.clone(), json!(t))).collect())
}

impl Doc {
    /// What is sent to the other device.
    pub fn to_value(&self) -> Value {
        json!({ "v": 1, "items": entries_value(&self.items), "gone": gone_value(&self.gone) })
    }

    /// Two devices holding the same data have the same revision.
    pub fn rev(&self) -> String {
        let text = canon(&json!({ "items": entries_value(&self.items), "gone": gone_value(&self.gone) }));
        Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
    }
}

// ---------- checking a document that came from another device ----------

pub fn clean(raw: &Value) -> Option<Doc> {
    if raw.get("v") != Some(&json!(1)) {
        return None;
    }
    let mut doc = Doc::default();
    for (id, it) in raw.get("items")?.as_object()? {
        let k = it.get("k")?.as_str()?;
        let u = it.get("u")?.as_f64().filter(|u| u.is_finite() && *u >= 0.0)?;
        let d = it.get("d")?;
        if doc.items.len() >= MAX_ITEMS || !id_ok(id) || !KINDS.contains(&k) || !d.is_object() {
            return None;
        }
        doc.items.insert(id.clone(), Entry { k: k.into(), u: u as u64, d: d.clone() });
    }
    if let Some(g) = raw.get("gone").and_then(Value::as_object) {
        for (id, t) in g {
            let t = t.as_f64().filter(|t| t.is_finite() && *t >= 0.0)?;
            if doc.gone.len() >= MAX_ITEMS || !id_ok(id) {
                return None;
            }
            doc.gone.insert(id.clone(), t as u64);
        }
    }
    Some(doc)
}

// ---------- merge: per id, the newest of item or deletion wins ----------

pub fn merge(a: &Doc, b: &Doc, now: u64) -> Doc {
    let cut = now.saturating_sub(GONE_DAYS * DAY_MS);
    let ids: BTreeSet<&String> = a.items.keys().chain(b.items.keys()).chain(a.gone.keys()).chain(b.gone.keys()).collect();
    let mut out = Doc::default();
    for id in ids {
        let (ia, ib) = (a.items.get(id), b.items.get(id));
        let g = a.gone.get(id).copied().unwrap_or(0).max(b.gone.get(id).copied().unwrap_or(0));
        let best = match (ia, ib) {
            (Some(x), Some(y)) => Some(if y.u > x.u || (y.u == x.u && canon(&y.d) > canon(&x.d)) { y } else { x }),
            (x, y) => x.or(y),
        };
        match best {
            Some(e) if g == 0 || e.u > g => {
                out.items.insert(id.clone(), e.clone());
            }
            _ if g > 0 && g >= cut => {
                out.gone.insert(id.clone(), g);
            }
            _ => {}
        }
    }
    out
}

// ---------- what this device holds, and when each item last changed ----------

/// What the planner holds, by id: its kind and the item as the app saves it. Examples are never synced.
pub fn items_of(s: &State, courses: &[Course]) -> BTreeMap<String, (String, Value)> {
    let mut m = BTreeMap::new();
    let mut put = |kind: &str, id: &str, v: Value| {
        m.insert(id.to_string(), (kind.to_string(), v));
    };
    for e in s.events.iter().filter(|e| !e.sample) {
        put("event", &e.id, json!(e));
    }
    for t in s.tasks.iter().filter(|t| !t.sample) {
        put("task", &t.id, json!(t));
    }
    for l in s.links.iter().filter(|l| !l.sample) {
        put("link", &l.id, json!(l));
    }
    for g in &s.groups {
        put("group", &g.id, json!(g));
    }
    for c in courses {
        put("course", &c.id, json!(c));
    }
    for c in &s.classes {
        put("class", &c.id, json!(c));
    }
    for x in &s.sessions {
        put("focus", &x.id, json!(x));
    }
    m
}

/// Stamps kept next to the planner (`study-desk-v1:sync`): `u` change times, `h` change hashes, `gone` deletions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub u: BTreeMap<String, u64>,
    pub h: BTreeMap<String, String>,
    pub gone: BTreeMap<String, u64>,
}

impl Meta {
    pub fn parse(raw: Option<&str>) -> Meta {
        raw.and_then(|r| serde_json::from_str(r).ok()).unwrap_or_default()
    }

    /// Notices what changed since the last look. `adopt` is a document that was just applied: its times are kept, not replaced by "now".
    pub fn scan(&mut self, cur: &BTreeMap<String, (String, Value)>, adopt: Option<&Doc>, now: u64) -> bool {
        let mut dirty = false;
        let empty = Doc::default();
        let adopt = adopt.unwrap_or(&empty);
        for (id, (k, d)) in cur {
            let h = hash(&canon(&json!({ "k": k, "d": d })));
            if self.h.get(id) != Some(&h) {
                self.h.insert(id.clone(), h);
                self.u.insert(id.clone(), adopt.items.get(id).map_or(now, |a| a.u));
                self.gone.remove(id);
                dirty = true;
            } else if let Some(a) = adopt.items.get(id) {
                if self.u.get(id) != Some(&a.u) {
                    self.u.insert(id.clone(), a.u);
                    dirty = true;
                }
            }
        }
        let vanished: Vec<String> = self.h.keys().filter(|id| !cur.contains_key(*id)).cloned().collect();
        for id in vanished {
            self.h.remove(&id);
            self.u.remove(&id);
            self.gone.insert(id.clone(), adopt.gone.get(&id).copied().unwrap_or(now));
            dirty = true;
        }
        for (id, t) in &adopt.gone {
            if !cur.contains_key(id) && !self.gone.get(id).is_some_and(|g| g >= t) {
                self.gone.insert(id.clone(), *t);
                dirty = true;
            }
        }
        let cut = now.saturating_sub(GONE_DAYS * DAY_MS);
        let before = self.gone.len();
        self.gone.retain(|_, t| *t >= cut);
        dirty || self.gone.len() != before
    }

    /// This device's document: what it holds, stamped.
    pub fn doc(&self, cur: &BTreeMap<String, (String, Value)>) -> Doc {
        let mut doc = Doc::default();
        for (id, (k, d)) in cur {
            doc.items.insert(id.clone(), Entry { k: k.clone(), u: self.u.get(id).copied().unwrap_or(0), d: d.clone() });
        }
        doc.gone = self.gone.iter().filter(|(id, _)| !cur.contains_key(*id)).map(|(i, t)| (i.clone(), *t)).collect();
        doc
    }
}

/// Puts a merged document into the planner and the AI Tutor courses. Items already here keep their place; new
/// ones come after, by id. When the document holds no real planner items, this device's examples stay.
pub fn apply(doc: &Doc, prev: &State, courses: &[Course]) -> (State, Vec<Course>) {
    let mut lists: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for (id, e) in &doc.items {
        let name = match e.k.as_str() {
            "event" => "events",
            "task" => "tasks",
            "link" => "links",
            "group" => "groups",
            "course" => "courses",
            "class" => "classes",
            "focus" => "sessions",
            _ => continue,
        };
        let mut d = e.d.clone();
        d["id"] = json!(id);
        lists.entry(name).or_default().push(d);
    }
    let position = |name: &str, id: &str| -> usize {
        match name {
            "events" => prev.events.iter().position(|x| x.id == id),
            "tasks" => prev.tasks.iter().position(|x| x.id == id),
            "links" => prev.links.iter().position(|x| x.id == id),
            "courses" => courses.iter().position(|x| x.id == id),
            "classes" => prev.classes.iter().position(|x| x.id == id),
            "sessions" => prev.sessions.iter().position(|x| x.id == id),
            _ => prev.groups.iter().position(|x| x.id == id),
        }
        .unwrap_or(usize::MAX)
    };
    for (name, list) in lists.iter_mut() {
        list.sort_by_key(|v| position(name, v["id"].as_str().unwrap_or("")));
    }
    let raw = json!({ "events": lists.get("events"), "tasks": lists.get("tasks"), "links": lists.get("links"), "groups": lists.get("groups"), "classes": lists.get("classes"), "sessions": lists.get("sessions") });
    let mut next = model::normalize(Some(&raw), &mut || "sync".to_string());
    if next.events.len() + next.tasks.len() + next.links.len() == 0 {
        next.events = prev.events.iter().filter(|x| x.sample).cloned().collect();
        next.tasks = prev.tasks.iter().filter(|x| x.sample).cloned().collect();
        next.links = prev.links.iter().filter(|x| x.sample).cloned().collect();
    }
    let got = lists.remove("courses").map(Value::Array);
    (next, ai_core::courses_from(got.as_ref(), &mut || "sync".to_string()))
}

// ---------- pairing code and saved connection ----------

const PREFIX: &str = "SDSYNC1.";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conn {
    pub role: String,
    pub s: String,
    pub m: String,
    #[serde(default)]
    pub n: String,
    #[serde(default)]
    pub dev: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub a: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
}

fn private_ip(s: &str) -> bool {
    let p: Vec<&str> = s.split('.').collect();
    let ok = |x: &&str| (1..=3).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit());
    if p.len() != 4 || !p.iter().all(ok) {
        return false;
    }
    let second: u32 = p[1].parse().unwrap_or(0);
    p[0] == "10" || (p[0] == "192" && p[1] == "168") || (p[0] == "172" && (16..=31).contains(&second))
}

/// `https://host[:port][/path]` with plain characters only.
pub fn relay_ok(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://") else { return false };
    let (hostport, path) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
    let (host, port) = hostport.split_once(':').map_or((hostport, None), |(h, p)| (h, Some(p)));
    !host.is_empty()
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~/-".contains(&b))
}

impl Conn {
    pub fn code(&self) -> String {
        let mut j = json!({ "s": self.s, "m": self.m, "n": self.n.chars().take(40).collect::<String>() });
        if self.m != "net" {
            j["p"] = json!(self.p);
            j["a"] = json!(self.a);
        }
        if self.m != "wifi" {
            if let Some(r) = &self.r {
                j["r"] = json!(r);
            }
        }
        format!("{PREFIX}{}", b64url(j.to_string().as_bytes()))
    }

    /// Reads a pairing code (QR text or pasted). `role` and `dev` are filled in by the caller.
    pub fn from_code(text: &str) -> Option<Conn> {
        let body = text.trim().strip_prefix(PREFIX)?;
        let j: Value = serde_json::from_slice(&from_b64url(body).ok()?).ok()?;
        let s = j.get("s")?.as_str()?;
        if from_b64url(s).ok()?.len() != 32 {
            return None;
        }
        let m = j.get("m")?.as_str()?;
        if !["wifi", "net", "both"].contains(&m) {
            return None;
        }
        let mut c = Conn { role: String::new(), s: s.into(), m: m.into(), n: j.get("n").and_then(Value::as_str).unwrap_or("").chars().take(40).collect(), dev: String::new(), p: None, a: vec![], r: None, last: None };
        if m != "net" {
            let p = j.get("p")?.as_u64().filter(|p| (1024..=65535).contains(p))?;
            let a: Vec<String> = j.get("a")?.as_array()?.iter().map(|x| x.as_str().map(str::to_string)).collect::<Option<_>>()?;
            if a.is_empty() || a.len() > 8 || !a.iter().all(|x| private_ip(x)) {
                return None;
            }
            c.p = Some(p as u16);
            c.a = a;
        }
        if m != "wifi" {
            let r = j.get("r")?.as_str().filter(|r| r.len() <= 200 && relay_ok(r))?;
            c.r = Some(r.trim_end_matches('/').to_string());
        }
        Some(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(id: &str, title: &str) -> Value {
        json!({ "id": id, "title": title, "course": "", "due": "2026-12-22", "done": false, "note": "" })
    }
    fn task(id: &str, u: u64, title: &str) -> Entry {
        Entry { k: "task".into(), u, d: d(id, title) }
    }

    #[test]
    fn canonical_text_hash_and_revision_match_the_classic_page() {
        // values computed with the classic page's sCanon, sHash and syncRev, run in node
        let v = json!({"z":1,"a":[1,2.5,null,true,"é\n\"x"],"m":{"y":100.0,"b":"😀"}});
        assert_eq!(canon(&v), r#"{"a":[1,2.5,null,true,"é\n\"x"],"m":{"b":"😀","y":100},"z":1}"#);
        assert_eq!(hash(&canon(&v)), "95f3b24722c6a5713d");
        assert_eq!(hash(""), "811c9dc55ad1e8060");
        assert_eq!(hash("é😀"), "44cc4da1a85f49183");
        let mut doc = Doc::default();
        doc.items.insert("t1".into(), Entry { k: "task".into(), u: 5, d: json!({"id":"t1","title":"Lab","due":"2026-12-22","done":false,"max":100}) });
        doc.gone.insert("x".into(), 9);
        assert_eq!(doc.rev(), "ee8c30dfa86ed8c4514deb93bd7e5f1a259b68761022685cd7e0de4cd392d5cf");
    }

    #[test]
    fn merge_takes_the_newest_item_or_deletion() {
        let day = DAY_MS;
        let now = 1_000 * day;
        let t = |x: u64| now - 10 * day + x;
        let mut a = Doc::default();
        let mut b = Doc::default();
        a.items.insert("t1".into(), task("t1", t(10), "old"));
        b.items.insert("t1".into(), task("t1", t(20), "new"));
        a.items.insert("t2".into(), task("t2", t(10), "kept on a"));
        b.gone.insert("t2".into(), t(30)); // deleted later on b
        a.items.insert("t3".into(), task("t3", t(50), "re-added"));
        b.gone.insert("t3".into(), t(40));
        b.gone.insert("old".into(), now - 91 * day); // too old to remember
        let m = merge(&a, &b, now);
        assert_eq!(m.items["t1"].d["title"], "new");
        assert!(!m.items.contains_key("t2") && m.gone["t2"] == t(30));
        assert_eq!(m.items["t3"].d["title"], "re-added");
        assert!(!m.gone.contains_key("old"));
        assert_eq!(merge(&a, &b, now), merge(&b, &a, now), "the same on both devices");
    }

    #[test]
    fn equal_times_pick_the_larger_text_on_both_sides() {
        let (mut a, mut b) = (Doc::default(), Doc::default());
        a.items.insert("t1".into(), task("t1", 7, "apple"));
        b.items.insert("t1".into(), task("t1", 7, "banana"));
        assert_eq!(merge(&a, &b, 1).items["t1"].d["title"], "banana");
        assert_eq!(merge(&b, &a, 1).items["t1"].d["title"], "banana");
    }

    #[test]
    fn a_bad_document_is_refused() {
        let ok = json!({"v":1,"items":{"t1":{"k":"task","u":3.7,"d":d("t1","x")}},"gone":{"g":4}});
        let doc = clean(&ok).unwrap();
        assert_eq!((doc.items["t1"].u, doc.gone["g"]), (3, 4));
        for bad in [
            json!({"v":2,"items":{}}),
            json!({"v":1}),
            json!({"v":1,"items":{"bad id":{"k":"task","u":1,"d":{}}}}),
            json!({"v":1,"items":{"t1":{"k":"nope","u":1,"d":{}}}}),
            json!({"v":1,"items":{"t1":{"k":"task","u":-1,"d":{}}}}),
            json!({"v":1,"items":{"t1":{"k":"task","u":1,"d":"text"}}}),
            json!({"v":1,"items":{},"gone":{"a":"x"}}),
        ] {
            assert!(clean(&bad).is_none(), "{bad}");
        }
    }

    fn planner() -> State {
        model::normalize(
            Some(&json!({
                "events": [{"id":"e1","type":"exam","title":"Midterm","course":"","date":"2026-12-25","endDate":"","time":"","score":null,"max":100,"note":""}],
                "tasks": [d("t1", "Lab"), {"id":"s1","title":"Example","course":"","due":"2026-12-22","done":false,"note":"","sample":true}],
                "links": [{"id":"l1","name":"Gmail","url":"https://mail.google.com/"}],
                "groups": []
            })),
            &mut || "x".into(),
        )
    }

    #[test]
    fn scanning_stamps_changes_and_remembers_deletions() {
        let mut meta = Meta::default();
        let cur = items_of(&planner(), &[]);
        assert!(!cur.contains_key("s1"), "examples are not synced");
        assert!(meta.scan(&cur, None, 1000));
        assert_eq!(meta.u["t1"], 1000);
        assert!(!meta.scan(&cur, None, 2000), "nothing changed");
        let mut s = planner();
        s.tasks.retain(|t| t.id != "t1");
        assert!(meta.scan(&items_of(&s, &[]), None, 3000));
        assert_eq!(meta.gone["t1"], 3000);
        assert!(!meta.u.contains_key("t1"));
        let doc = meta.doc(&items_of(&s, &[]));
        assert!(doc.gone.contains_key("t1") && doc.items.contains_key("e1"));
    }

    #[test]
    fn an_applied_document_keeps_the_other_devices_times() {
        let mut meta = Meta::default();
        let mut remote = Doc::default();
        remote.items.insert("t9".into(), task("t9", 555, "from phone"));
        let (next, _) = apply(&remote, &planner(), &[]);
        assert!(next.tasks.iter().any(|t| t.id == "t9") && next.tasks.iter().all(|t| t.id != "t1"));
        meta.scan(&items_of(&next, &[]), Some(&remote), 9999);
        assert_eq!(meta.u["t9"], 555);
    }

    #[test]
    fn apply_keeps_local_order_and_the_examples_when_the_document_is_empty() {
        let mut doc = Doc::default();
        for id in ["l3", "l2", "l1"] {
            doc.items.insert(id.into(), Entry { k: "link".into(), u: 1, d: json!({"id":id,"name":id,"url":"https://a.com/"}) });
        }
        let (s, _) = apply(&doc, &planner(), &[]);
        assert_eq!(s.links.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["l1", "l2", "l3"]);
        let (empty, _) = apply(&Doc::default(), &planner(), &[]);
        assert_eq!((empty.tasks.len(), empty.tasks[0].id.as_str()), (1, "s1"));
    }

    #[test]
    fn ai_courses_travel_both_ways() {
        let course = |id: &str, topic: &str| {
            json!({"id":id,"topic":topic,"level":"beginner","language":"English","createdAt":"2026-12-01",
                "outline":{"title":topic,"summary":"s","lessons":[{"title":"One","goal":"g"},{"title":"Two","goal":"g"},{"title":"Three","goal":"g"}]},
                "lessons":[null,null,null],"exam":null})
        };
        let mine = ai_core::courses_from(Some(&json!([course("zz", "Algebra")])), &mut || "x".into());
        assert_eq!(mine.len(), 1);
        let cur = items_of(&planner(), &mine);
        assert_eq!(cur["zz"].0, "course");
        let mut meta = Meta::default();
        meta.scan(&cur, None, 1000);
        let mut doc = meta.doc(&cur);
        doc.items.insert("aa".into(), Entry { k: "course".into(), u: 2, d: course("aa", "Cells") });
        let (_, got) = apply(&doc, &planner(), &mine);
        assert_eq!(got.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["zz", "aa"], "mine keeps its place");
        doc.items.remove("zz");
        assert_eq!(apply(&doc, &planner(), &mine).1.len(), 1);
    }

    #[test]
    fn pairing_code_round_trips_and_is_checked() {
        let secret = b64url(&[7u8; 32]);
        let c = Conn { role: "pc".into(), s: secret.clone(), m: "both".into(), n: "My PC".into(), dev: "d".into(), p: Some(47821), a: vec!["192.168.1.20".into()], r: Some("https://sd.example.workers.dev".into()), last: None };
        let back = Conn::from_code(&c.code()).unwrap();
        assert_eq!((back.s.as_str(), back.m.as_str(), back.p, back.a.clone(), back.r.clone()), (secret.as_str(), "both", Some(47821), vec!["192.168.1.20".to_string()], Some("https://sd.example.workers.dev".to_string())));
        let wifi = Conn { m: "wifi".into(), r: None, ..c.clone() };
        assert!(Conn::from_code(&wifi.code()).is_some());
        let public_ip = Conn { a: vec!["8.8.8.8".into()], ..wifi.clone() };
        assert!(Conn::from_code(&public_ip.code()).is_none());
        let http_relay = Conn { r: Some("http://sd.example.com".into()), ..c.clone() };
        assert!(Conn::from_code(&http_relay.code()).is_none());
        assert!(Conn::from_code("SDSYNC1.@@@").is_none() && Conn::from_code("hello").is_none());
        assert!(relay_ok("https://a.b-c.dev:8080/x/y") && !relay_ok("https://") && !relay_ok("https://a b.com") && !relay_ok("https://a.com?x=1"));
    }

    /// The same steps the PC and the phone take at their first sync (what the browser test does with two seeded planners).
    #[test]
    fn two_devices_with_different_tasks_end_up_with_both() {
        let mk = |t: Value| model::normalize(Some(&json!({"events":[],"tasks":[t],"links":[],"groups":[]})), &mut || "x".into());
        let pc = mk(json!({"id":"t1","title":"Physics lab report","course":"Physics","due":"2026-12-22","done":false,"note":""}));
        let ph = mk(json!({"id":"t9","title":"Phone only task","course":"","due":"2026-12-24","done":false,"note":""}));
        let now = 1_800_000_000_000u64;
        let doc = |st: &State| {
            let mut m = Meta::default();
            let cur = items_of(st, &[]);
            m.scan(&cur, None, now);
            m.doc(&cur)
        };
        let (pd, hd) = (doc(&pc), doc(&ph));
        assert_eq!(hd.items.len(), 1, "the phone task must be in the phone document");
        let remote = clean(&hd.to_value()).expect("clean");
        let merged = merge(&pd, &remote, now);
        assert_eq!(merged.items.len(), 2);
        let (next, _) = apply(&merged, &pc, &[]);
        assert_eq!(next.tasks.len(), 2, "{:?}", next.tasks.iter().map(|t| &t.title).collect::<Vec<_>>());
    }
}
