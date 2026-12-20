//! Phone reminders: which notifications should be scheduled (plain logic, tested natively) and how they are handed to
//! the phone app's LocalNotifications plugin (browser part, at the bottom).

use crate::bridge;
use crate::i18n;
use crate::model::{add_days, State};
use crate::prefs::Prefs;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

/// The phone only keeps a limited number of alarms.
const MAX: usize = 60;
const LOOK_AHEAD_DAYS: i64 = 90;
pub const LEADS: [u32; 5] = [0, 1, 2, 3, 7];

#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub id: u32,
    /// the day the reminder rings, "YYYY-MM-DD"
    pub date: String,
    /// "exam", "assignment", "project" or "other"
    pub kind: &'static str,
    pub group: String,
    pub title: String,
}

/// The same id the classic page makes (FNV-1a over UTF-16 units), so a reminder keeps its alarm when the page changes.
pub fn alarm_id(s: &str) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for c in s.encode_utf16() {
        h ^= u32::from(c);
        h = h.wrapping_mul(16_777_619);
    }
    h % 2_147_480_000 + 1
}

pub fn parse_hm(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

/// Every open item whose reminder moment is still ahead, soonest first. `now_hm` is the local clock.
/// Finished assignments, example entries and the later days of a project are skipped.
pub fn plan(s: &State, today: &str, now_hm: (u32, u32), lead: u32, at: (u32, u32)) -> Vec<Planned> {
    let mut out = vec![];
    let group_name = |id: &Option<String>| id.as_ref().and_then(|g| s.groups.iter().find(|x| &x.id == g)).map(|g| g.name.clone()).unwrap_or_default();
    for i in 0..=i64::from(lead) + LOOK_AHEAD_DAYS {
        let day = add_days(today, i);
        let fire = add_days(&day, -i64::from(lead));
        if fire.as_str() < today || (fire == today && at <= now_hm) {
            continue;
        }
        let mut items: Vec<(String, Planned)> = vec![];
        for e in s.events.iter().filter(|e| !e.sample && e.date == day) {
            let kind = match e.kind.as_str() {
                "exam" => "exam",
                "project" => "project",
                _ => "other",
            };
            items.push((e.time.clone(), Planned { id: alarm_id(&format!("event|{}|{lead}", e.id)), date: fire.clone(), kind, group: group_name(&e.group), title: e.title.clone() }));
        }
        for t in s.tasks.iter().filter(|t| !t.sample && !t.done && t.due == day) {
            items.push((String::new(), Planned { id: alarm_id(&format!("task|{}|{lead}", t.id)), date: fire.clone(), kind: "assignment", group: String::new(), title: t.title.clone() }));
        }
        // the order the calendar shows a day in: timed first, then by title
        items.sort_by(|a, b| match (a.0.is_empty(), b.0.is_empty()) {
            (false, true) => std::cmp::Ordering::Less,
            (true, false) => std::cmp::Ordering::Greater,
            _ => a.0.cmp(&b.0).then_with(|| a.1.title.cmp(&b.1.title)),
        });
        out.extend(items.into_iter().map(|x| x.1));
    }
    out.sort_by(|a, b| a.date.cmp(&b.date));
    out.truncate(MAX);
    out
}

pub fn body(l: &str, p: &Planned, lead: u32) -> String {
    let text = if p.group.is_empty() {
        i18n::t(l, &format!("nt.b.{}", p.kind), &[("title", &p.title)])
    } else {
        i18n::t(l, "nt.b.group", &[("group", &p.group), ("title", &p.title)])
    };
    let when = match lead {
        0 => i18n::t(l, "rel.today", &[]),
        1 => i18n::t(l, "rel.tomorrow", &[]),
        n => i18n::tp(l, "rel.in", u64::from(n), &[]),
    };
    format!("{text} · {when}")
}

// ---------- browser part ----------

pub fn available() -> bool {
    bridge::has_plugin("LocalNotifications", &["schedule", "cancel", "checkPermissions", "requestPermissions"])
}

fn granted(v: &Value) -> bool {
    v.get("display").and_then(Value::as_str) == Some("granted")
}

/// "YYYY-MM-DD" and a time as a local-time ISO string, which `Date` reads as the phone's own clock.
fn at_iso(date: &str, hm: (u32, u32)) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(&format!("{date}T{:02}:{:02}:00", hm.0, hm.1)));
    d.to_iso_string().as_string().unwrap_or_default()
}

fn local_now() -> (String, (u32, u32)) {
    let d = js_sys::Date::new_0();
    (format!("{:04}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date()), (d.get_hours(), d.get_minutes()))
}

/// Cancels what is scheduled and schedules the current plan (or nothing when reminders are off).
/// `token` lets a newer call win over an older one that is still waiting for the phone.
pub async fn sync_now(state: State, prefs: Prefs, lang: String, token: RwSignal<u32>, mine: u32) {
    let clear = async {
        let pending = bridge::call_plugin("LocalNotifications", "getPending", None).await.unwrap_or(Value::Null);
        let list = pending.get("notifications").cloned().unwrap_or(json!([]));
        if list.as_array().is_some_and(|a| !a.is_empty()) {
            let ids: Vec<Value> = list.as_array().into_iter().flatten().filter_map(|n| n.get("id").cloned()).map(|id| json!({ "id": id })).collect();
            let _ = bridge::call_plugin("LocalNotifications", "cancel", Some(&json!({ "notifications": ids }))).await;
        }
    };
    if !prefs.n_on {
        clear.await;
        return;
    }
    let ok = bridge::call_plugin("LocalNotifications", "checkPermissions", None).await.is_ok_and(|r| granted(&r));
    if !ok {
        return;
    }
    clear.await;
    if token.get_untracked() != mine {
        return;
    }
    let (today, now_hm) = local_now();
    let at = parse_hm(&prefs.n_time).unwrap_or((9, 0));
    let items = plan(&state, &today, now_hm, prefs.n_lead, at);
    if items.is_empty() {
        return;
    }
    let notes: Vec<Value> = items
        .iter()
        .map(|p| json!({ "id": p.id, "title": "Study Desk", "body": body(&lang, p, prefs.n_lead), "schedule": { "at": at_iso(&p.date, at), "allowWhileIdle": true } }))
        .collect();
    let _ = bridge::call_plugin("LocalNotifications", "schedule", Some(&json!({ "notifications": notes }))).await;
}

/// Asks for permission when switching on. Returns false when the phone said no.
pub async fn ask_permission() -> bool {
    bridge::call_plugin("LocalNotifications", "requestPermissions", None).await.is_ok_and(|r| granted(&r))
}

/// A reminder three seconds from now. Returns the translation key to show.
pub async fn send_test(lang: &str) -> &'static str {
    if !ask_permission().await {
        return "nt.denied";
    }
    let at = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(js_sys::Date::now() + 3000.0)).to_iso_string().as_string().unwrap_or_default();
    let note = json!({ "notifications": [{ "id": 1, "title": "Study Desk", "body": i18n::t(lang, "nt.testBody", &[]), "schedule": { "at": at, "allowWhileIdle": true } }] });
    if bridge::call_plugin("LocalNotifications", "schedule", Some(&note)).await.is_ok() { "nt.testSent" } else { "nt.denied" }
}

/// Runs `sync_now` shortly after the planner or the reminder settings change.
pub fn keep_in_step(state: RwSignal<State>, prefs: RwSignal<Prefs>, lang: RwSignal<String>) {
    let token = RwSignal::new(0u32);
    Effect::new(move |_| {
        let (s, p, l) = (state.get(), prefs.get(), lang.get());
        let mine = token.get_untracked() + 1;
        token.set(mine);
        set_timeout(move || spawn_local(sync_now(s, p, l, token, mine)), std::time::Duration::from_millis(500));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(v: Value) -> State {
        crate::model::normalize(Some(&v), &mut || "gen".to_string())
    }

    #[test]
    fn alarm_ids_match_the_classic_page() {
        // values from the classic page's ntHash, run in node
        assert_eq!(alarm_id("task|t1|1"), 1_227_406_833);
        assert_eq!(alarm_id("event|e1|0"), 108_896_076);
        assert_eq!(alarm_id("event|é😀|3"), 183_741_449);
    }

    #[test]
    fn times_are_read_strictly() {
        assert_eq!(parse_hm("09:30"), Some((9, 30)));
        assert_eq!(parse_hm("24:00"), None);
        assert_eq!(parse_hm("9"), None);
    }

    fn sample_state() -> State {
        state(json!({
            "events": [
                {"id":"e1","type":"exam","title":"Midterm","course":"","date":"2026-12-25","endDate":"","time":"10:00","score":null,"max":100,"note":"","group":"g1"},
                {"id":"e2","type":"project","title":"Poster","course":"","date":"2026-12-21","endDate":"2026-12-24","time":"","score":null,"max":100,"note":""},
                {"id":"e3","type":"exam","title":"Example","course":"","date":"2026-12-22","endDate":"","time":"","score":null,"max":100,"note":"","sample":true}
            ],
            "tasks": [
                {"id":"t1","title":"Lab","course":"","due":"2026-12-22","done":false,"note":""},
                {"id":"t2","title":"Done one","course":"","due":"2026-12-22","done":true,"note":""}
            ],
            "links": [], "groups": [{"id":"g1","name":"Medicine","color":"#D6336C"}]
        }))
    }

    #[test]
    fn plans_open_items_once_and_skips_examples_and_done_work() {
        let p = plan(&sample_state(), "2026-12-20", (8, 0), 1, (9, 0));
        let seen: Vec<(&str, &str)> = p.iter().map(|x| (x.date.as_str(), x.title.as_str())).collect();
        // poster starts 21st -> rings the 20th; lab due 22nd -> the 21st; midterm 25th -> the 24th
        assert_eq!(seen, vec![("2026-12-20", "Poster"), ("2026-12-21", "Lab"), ("2026-12-24", "Midterm")]);
        assert_eq!(p[2].group, "Medicine");
    }

    #[test]
    fn a_moment_that_has_passed_today_is_skipped() {
        let late = plan(&sample_state(), "2026-12-20", (9, 0), 1, (9, 0));
        assert_eq!(late[0].title, "Lab");
        let before = plan(&sample_state(), "2026-12-20", (8, 59), 1, (9, 0));
        assert_eq!(before[0].title, "Poster");
    }

    #[test]
    fn at_most_sixty_and_in_date_order() {
        let tasks: Vec<Value> = (0..100).map(|i| json!({"id":format!("t{i}"),"title":format!("T{i:03}"),"course":"","due":add_days("2026-12-21", i % 30),"done":false,"note":""})).collect();
        let p = plan(&state(json!({"events":[],"tasks":tasks,"links":[],"groups":[]})), "2026-12-20", (0, 0), 0, (9, 0));
        assert_eq!(p.len(), 60);
        assert!(p.windows(2).all(|w| w[0].date <= w[1].date));
    }

    #[test]
    fn the_text_names_the_group_and_the_day() {
        let p = Planned { id: 1, date: "2026-12-24".into(), kind: "exam", group: "Medicine".into(), title: "Midterm".into() };
        assert_eq!(body("en", &p, 1), "Medicine: Midterm · Tomorrow");
        let q = Planned { group: String::new(), ..p };
        assert_eq!(body("en", &q, 3), "Your exam is coming up: Midterm · in 3 days");
    }
}
