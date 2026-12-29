//! Planner data. Same saved document and the same checks as `normalize` in app/index.html (key `study-desk-v1`),
//! so the classic page and this one read and write one document. Dates are "YYYY-MM-DD" text, moved by day counts
//! (no time zones, no daylight saving).

use crate::prefs::{hex_ok, time_ok};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

pub const STORE_KEY: &str = "study-desk-v1";
const GROUP_MAX: usize = 40;
pub const SUB_MAX: usize = 30;
pub const CLASS_MAX: usize = 100;
pub const SESSION_MAX: usize = 1000;

/// One step of a task or a project.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sub {
    pub t: String,
    pub done: bool,
}

/// A lesson of the weekly timetable. `day` is 0 for Monday.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Class {
    pub id: String,
    pub course: String,
    pub day: u8,
    pub start: String,
    pub end: String,
    pub room: String,
    pub teacher: String,
}

/// Time spent with the focus timer.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Session {
    pub id: String,
    pub date: String,
    pub course: String,
    pub minutes: u32,
}

pub const KINDS: [&str; 4] = ["exam", "assignment", "project", "other"];

// ---------- dates ----------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Day count of a real calendar date ("2026-02-30" and "2026-2-3" are not dates), else `None`.
pub fn day_num(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !s.is_ascii() {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<i64> {
        let t = &s[r];
        if t.bytes().all(|c| c.is_ascii_digit()) { t.parse().ok() } else { None }
    };
    let (y, m, d) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
    let n = days_from_civil(y, m, d);
    (civil_from_days(n) == (y, m, d)).then_some(n)
}

pub fn ymd(n: i64) -> String {
    let (y, m, d) = civil_from_days(n);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn add_days(s: &str, n: i64) -> String {
    day_num(s).map_or_else(|| s.to_string(), |d| ymd(d + n))
}

pub fn diff_days(a: &str, b: &str) -> i64 {
    day_num(a).zip(day_num(b)).map_or(0, |(x, y)| x - y)
}

/// (year, month 1-12, day 1-31) of a valid date.
pub fn parts(s: &str) -> Option<(i64, u32, u32)> {
    let (y, m, d) = civil_from_days(day_num(s)?);
    Some((y, m as u32, d as u32))
}

/// Monday is 0, Sunday is 6, like the calendar grid.
pub fn weekday(s: &str) -> u32 {
    day_num(s).map_or(0, |n| (n + 3).rem_euclid(7) as u32)
}

pub fn shift_month(y: i64, m: u32, by: i64) -> (i64, u32) {
    let t = y * 12 + i64::from(m) - 1 + by;
    (t.div_euclid(12), (t.rem_euclid(12) + 1) as u32)
}

/// The month as a grid of whole weeks (Monday first); `None` pads the days of the other months.
pub fn month_cells(y: i64, m: u32) -> Vec<Option<String>> {
    let first = format!("{y:04}-{m:02}-01");
    let lead = weekday(&first) as usize;
    let (ny, nm) = shift_month(y, m, 1);
    let len = diff_days(&format!("{ny:04}-{nm:02}-01"), &first) as usize;
    let mut cells: Vec<Option<String>> = vec![None; lead];
    cells.extend((0..len).map(|i| Some(add_days(&first, i as i64))));
    while !cells.len().is_multiple_of(7) {
        cells.push(None);
    }
    cells
}

// ---------- the document ----------

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub course: String,
    pub date: String,
    #[serde(rename = "endDate")]
    pub end_date: String,
    pub time: String,
    pub score: Option<f64>,
    pub max: f64,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sample: bool,
    /// the share of the course grade in percent (exams only)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subs: Vec<Sub>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub course: String,
    pub due: String,
    pub done: bool,
    pub note: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sample: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subs: Vec<Sub>,
}

/// Shortcuts are not edited here yet, but they are kept so saving never loses them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Link {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sample: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct State {
    pub v: u8,
    pub events: Vec<Event>,
    pub tasks: Vec<Task>,
    pub links: Vec<Link>,
    pub groups: Vec<Group>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<Class>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<Session>,
}

impl Default for State {
    fn default() -> Self {
        State { v: 1, events: vec![], tasks: vec![], links: vec![], groups: vec![], classes: vec![], sessions: vec![] }
    }
}

fn text(v: Option<&Value>, max: usize) -> String {
    match v {
        Some(Value::String(s)) => s.chars().take(max).collect(),
        Some(Value::Number(n)) => n.to_string().chars().take(max).collect(),
        _ => String::new(),
    }
}

fn clean_id(v: Option<&Value>, new_id: &mut dyn FnMut() -> String) -> String {
    match v {
        Some(Value::String(s)) if (1..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') => s.clone(),
        _ => new_id(),
    }
}

fn clean_date(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) if day_num(s).is_some() => s.clone(),
        _ => String::new(),
    }
}

/// A number, or text holding one ("7,5" too). `None` for anything else.
pub fn number(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite() && !s.trim().is_empty())
}

fn clean_num(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64().filter(|x| x.is_finite()),
        Some(Value::String(s)) => number(s),
        _ => None,
    }
}

pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

// shortcut: a link is kept when it starts with http(s):// and its host has a dot (what the classic page saves); no URL parsing. Upgrade when links are edited here.
fn link_ok(url: &str) -> bool {
    let low = url.to_ascii_lowercase();
    (low.starts_with("https://") || low.starts_with("http://")) && !url.contains(char::is_whitespace) && host_of(url).contains('.')
}

/// Rebuilds whatever was saved field by field. Bad parts are dropped or replaced; nothing is trusted.
pub fn normalize(raw: Option<&Value>, new_id: &mut dyn FnMut() -> String) -> State {
    let empty = Value::Null;
    let o = raw.filter(|v| v.is_object()).unwrap_or(&empty);
    let list = |k: &str| o.get(k).and_then(Value::as_array).cloned().unwrap_or_default();

    let mut seen = HashSet::new();
    let mut groups = vec![];
    for g in list("groups").iter().filter(|g| g.is_object()) {
        let name = text(g.get("name"), 30).trim().to_string();
        if name.is_empty() {
            continue;
        }
        let id = clean_id(g.get("id"), new_id);
        if !seen.insert(id.clone()) {
            continue;
        }
        let color = match g.get("color").and_then(Value::as_str) {
            Some(c) if hex_ok(c) => c.to_uppercase(),
            _ => "#7C8499".to_string(),
        };
        groups.push(Group { id, name, color });
    }
    groups.truncate(GROUP_MAX);
    let known: HashSet<String> = groups.iter().map(|g| g.id.clone()).collect();

    let mut events = vec![];
    for e in list("events").iter().filter(|e| e.is_object()) {
        let date = clean_date(e.get("date"));
        if date.is_empty() {
            continue;
        }
        let max = clean_num(e.get("max")).filter(|m| *m > 0.0).unwrap_or(100.0);
        events.push(Event {
            id: clean_id(e.get("id"), new_id),
            kind: match e.get("type").and_then(Value::as_str) {
                Some(k) if KINDS.contains(&k) => k.to_string(),
                _ => "other".to_string(),
            },
            title: text(e.get("title"), 120),
            course: text(e.get("course"), 60),
            end_date: clean_date(e.get("endDate")),
            time: match e.get("time").and_then(Value::as_str) {
                Some(t) if time_ok(t) => t.to_string(),
                _ => String::new(),
            },
            score: clean_num(e.get("score")),
            max,
            note: text(e.get("note"), 500),
            group: e.get("group").and_then(Value::as_str).filter(|g| known.contains(*g)).map(str::to_string),
            sample: e.get("sample") == Some(&Value::Bool(true)),
            weight: clean_num(e.get("weight")).filter(|w| *w > 0.0 && *w <= 100.0),
            subs: clean_subs(e.get("subs")),
            date,
        });
    }

    let mut tasks = vec![];
    for t in list("tasks").iter().filter(|t| t.is_object()) {
        let due = clean_date(t.get("due"));
        if due.is_empty() {
            continue;
        }
        tasks.push(Task {
            id: clean_id(t.get("id"), new_id),
            title: text(t.get("title"), 120),
            course: text(t.get("course"), 60),
            done: t.get("done") == Some(&Value::Bool(true)),
            note: text(t.get("note"), 500),
            sample: t.get("sample") == Some(&Value::Bool(true)),
            subs: clean_subs(t.get("subs")),
            due,
        });
    }

    let mut links = vec![];
    for l in list("links").iter().filter(|l| l.is_object()) {
        let Some(url) = l.get("url").and_then(Value::as_str).map(str::trim).filter(|u| link_ok(u)) else { continue };
        let name = text(l.get("name"), 40);
        links.push(Link {
            id: clean_id(l.get("id"), new_id),
            name: if name.is_empty() { host_of(url) } else { name },
            url: url.to_string(),
            sample: l.get("sample") == Some(&Value::Bool(true)),
        });
    }
    let hm = |v: Option<&Value>| v.and_then(Value::as_str).filter(|t| time_ok(t)).map(str::to_string).unwrap_or_default();
    let mut classes = vec![];
    for c in list("classes").iter().filter(|c| c.is_object()) {
        let course = text(c.get("course"), 60).trim().to_string();
        let day = clean_num(c.get("day")).filter(|d| (0.0..7.0).contains(d));
        let (start, end) = (hm(c.get("start")), hm(c.get("end")));
        let Some(day) = day else { continue };
        if course.is_empty() || start.is_empty() || classes.len() >= CLASS_MAX {
            continue;
        }
        classes.push(Class { id: clean_id(c.get("id"), new_id), course, day: day as u8, start, end, room: text(c.get("room"), 40), teacher: text(c.get("teacher"), 60) });
    }
    let mut sessions = vec![];
    for x in list("sessions").iter().filter(|x| x.is_object()) {
        let date = clean_date(x.get("date"));
        let minutes = clean_num(x.get("minutes")).filter(|m| (1.0..=600.0).contains(m));
        let Some(minutes) = minutes else { continue };
        if date.is_empty() {
            continue;
        }
        sessions.push(Session { id: clean_id(x.get("id"), new_id), date, course: text(x.get("course"), 60), minutes: minutes as u32 });
    }
    keep_newest(&mut sessions);
    State { v: 1, events, tasks, links, groups, classes, sessions }
}

fn clean_subs(v: Option<&Value>) -> Vec<Sub> {
    let list = v.and_then(Value::as_array).into_iter().flatten();
    list.filter_map(|s| {
        let t = text(s.get("t"), 120).trim().to_string();
        (!t.is_empty()).then(|| Sub { t, done: s.get("done") == Some(&Value::Bool(true)) })
    })
    .take(SUB_MAX)
    .collect()
}

/// The oldest focus sessions are dropped once the list is full.
fn keep_newest(sessions: &mut Vec<Session>) {
    if sessions.len() > SESSION_MAX {
        sessions.sort_by(|a, b| a.date.cmp(&b.date));
        sessions.drain(..sessions.len() - SESSION_MAX);
    }
}

// ---------- reading the planner ----------

/// Rounded to one decimal, like the classic page.
pub fn pct(score: f64, max: f64) -> f64 {
    if max > 0.0 { (score / max * 1000.0).round() / 10.0 } else { 0.0 }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: String,
    pub is_task: bool,
    pub id: String,
    pub title: String,
    pub course: String,
    pub time: String,
    pub group: String,
    pub span: bool,
    pub first: bool,
    pub done: bool,
}

impl State {
    pub fn pending_tasks(&self) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| !t.done).collect();
        v.sort_by(|a, b| a.due.cmp(&b.due).then_with(|| a.title.cmp(&b.title)));
        v
    }

    pub fn graded(&self) -> Vec<&Event> {
        self.events.iter().filter(|e| e.kind == "exam" && e.score.is_some() && e.max > 0.0).collect()
    }

    /// Mean of the graded exams' percentages, one decimal; `None` when nothing is graded.
    pub fn average(list: &[&Event]) -> Option<f64> {
        if list.is_empty() {
            return None;
        }
        let sum: f64 = list.iter().map(|e| e.score.unwrap_or(0.0) / e.max * 100.0).sum();
        Some((sum / list.len() as f64 * 10.0).round() / 10.0)
    }

    pub fn courses(&self) -> Vec<String> {
        let mut v: Vec<String> = vec![];
        for c in self.events.iter().map(|e| &e.course).chain(self.tasks.iter().map(|t| &t.course)) {
            if !c.is_empty() && !v.contains(c) {
                v.push(c.clone());
            }
        }
        v.sort();
        v
    }

    /// Everything on one day: events that cover it and tasks due on it, timed ones first.
    pub fn items_on(&self, date: &str) -> Vec<Item> {
        let mut out = vec![];
        for e in &self.events {
            let end = if !e.end_date.is_empty() && e.end_date >= e.date { &e.end_date } else { &e.date };
            if date >= e.date.as_str() && date <= end.as_str() {
                out.push(Item { kind: e.kind.clone(), is_task: false, id: e.id.clone(), title: e.title.clone(), course: e.course.clone(), time: e.time.clone(), group: e.group.clone().unwrap_or_default(), span: *end != e.date, first: date == e.date, done: false });
            }
        }
        for t in self.tasks.iter().filter(|t| t.due == date) {
            out.push(Item { kind: "assignment".into(), is_task: true, id: t.id.clone(), title: t.title.clone(), course: t.course.clone(), time: String::new(), group: String::new(), span: false, first: true, done: t.done });
        }
        out.sort_by(|a, b| match (a.time.is_empty(), b.time.is_empty()) {
            (false, true) => std::cmp::Ordering::Less,
            (true, false) => std::cmp::Ordering::Greater,
            _ => a.time.cmp(&b.time).then_with(|| a.title.cmp(&b.title)),
        });
        out
    }

    /// From today for `days` more days. Done tasks are left out; a multi-day event shows on its first day (or today).
    pub fn upcoming(&self, today: &str, days: i64) -> Vec<(String, Item)> {
        let mut out = vec![];
        for i in 0..=days {
            let d = add_days(today, i);
            for it in self.items_on(&d) {
                if (it.is_task && it.done) || (it.span && !it.first && i > 0) {
                    continue;
                }
                out.push((d.clone(), it));
            }
        }
        out
    }
}

// ---------- changing the planner ----------

/// What the add and edit forms hold, as typed text.
#[derive(Clone, Debug, Default)]
pub struct NewItem {
    pub kind: String,
    pub title: String,
    pub course: String,
    pub date: String,
    pub end_date: String,
    pub time: String,
    pub score: String,
    pub max: String,
    pub note: String,
    /// a group id, or empty for none
    pub group: String,
    pub weight: String,
}

impl NewItem {
    pub fn from_event(e: &Event) -> NewItem {
        NewItem {
            kind: e.kind.clone(),
            title: e.title.clone(),
            course: e.course.clone(),
            date: e.date.clone(),
            end_date: e.end_date.clone(),
            time: e.time.clone(),
            score: e.score.map(|s| s.to_string()).unwrap_or_default(),
            max: e.max.to_string(),
            note: e.note.clone(),
            group: e.group.clone().unwrap_or_default(),
            weight: e.weight.map(|w| w.to_string()).unwrap_or_default(),
        }
    }

    pub fn from_task(t: &Task) -> NewItem {
        NewItem { kind: "assignment".into(), title: t.title.clone(), course: t.course.clone(), date: t.due.clone(), note: t.note.clone(), ..NewItem::default() }
    }
}

enum Built {
    Event(Event),
    Task(Task),
}

impl State {
    /// Checks the form and makes the item. The error is a translation key.
    fn build(&self, id: String, n: &NewItem) -> Result<Built, &'static str> {
        let title: String = n.title.trim().chars().take(120).collect();
        if title.is_empty() {
            return Err("md.errTitle");
        }
        if day_num(&n.date).is_none() {
            return Err("md.errDate");
        }
        let course: String = n.course.trim().chars().take(60).collect();
        let note: String = n.note.trim().chars().take(500).collect();
        if n.kind == "assignment" {
            return Ok(Built::Task(Task { id, title, course, due: n.date.clone(), done: false, note, sample: false, subs: vec![] }));
        }
        let end_date = if day_num(&n.end_date).is_some() { n.end_date.clone() } else { String::new() };
        if !end_date.is_empty() && end_date < n.date {
            return Err("md.errEnd");
        }
        let score = score_of(&n.score)?;
        let max = if n.max.trim().is_empty() { 100.0 } else { number(&n.max).filter(|m| *m > 0.0).ok_or("md.errMax")? };
        let kind = if KINDS.contains(&n.kind.as_str()) { n.kind.clone() } else { "other".into() };
        let time = if time_ok(&n.time) { n.time.clone() } else { String::new() };
        let group = Some(n.group.clone()).filter(|g| self.groups.iter().any(|x| &x.id == g));
        let weight = match n.weight.trim() {
            "" => None,
            w => Some(number(w).filter(|w| *w > 0.0 && *w <= 100.0).ok_or("md.errWeight")?),
        }
        .filter(|_| kind == "exam");
        Ok(Built::Event(Event { id, kind, title, course, date: n.date.clone(), end_date, time, score, max, note, group, sample: false, weight, subs: vec![] }))
    }

    /// Adds an assignment (as a task) or an exam, project or other event.
    pub fn add_item(&mut self, id: String, n: &NewItem) -> Result<(), &'static str> {
        match self.build(id, n)? {
            Built::Event(e) => self.events.push(e),
            Built::Task(t) => self.tasks.push(t),
        }
        Ok(())
    }

    /// Saves an edit. An assignment can become an event and the reverse; its place in the list, its done mark and its
    /// example mark are kept. A refused edit changes nothing.
    pub fn update_item(&mut self, id: &str, n: &NewItem) -> Result<(), &'static str> {
        let built = self.build(id.to_string(), n)?;
        let ev = self.events.iter().position(|e| e.id == id);
        let tk = self.tasks.iter().position(|t| t.id == id);
        match (built, ev, tk) {
            (Built::Event(mut e), Some(i), _) => {
                e.sample = self.events[i].sample;
                e.subs = std::mem::take(&mut self.events[i].subs);
                self.events[i] = e;
            }
            (Built::Task(mut t), _, Some(i)) => {
                t.done = self.tasks[i].done;
                t.subs = std::mem::take(&mut self.tasks[i].subs);
                t.sample = self.tasks[i].sample;
                self.tasks[i] = t;
            }
            (Built::Event(mut e), None, Some(i)) => {
                e.subs = self.tasks.remove(i).subs;
                self.events.push(e);
            }
            (Built::Task(mut t), Some(i), None) => {
                t.subs = self.events.remove(i).subs;
                self.tasks.push(t);
            }
            (_, None, None) => {}
        }
        Ok(())
    }

    pub fn toggle_task(&mut self, id: &str) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.done = !t.done;
        }
    }

    pub fn delete_task(&mut self, id: &str) {
        self.tasks.retain(|t| t.id != id);
    }

    pub fn delete_event(&mut self, id: &str) {
        self.events.retain(|e| e.id != id);
    }

    /// Empty text clears the score.
    pub fn set_score(&mut self, id: &str, text: &str) -> Result<(), &'static str> {
        let score = score_of(text)?;
        if let Some(e) = self.events.iter_mut().find(|e| e.id == id) {
            e.score = score;
        }
        Ok(())
    }

    // ---- groups ----

    pub fn add_group(&mut self, id: String, name: &str, color: &str) -> Result<(), &'static str> {
        let g = self.group_of(id, name, color)?;
        if self.groups.len() >= GROUP_MAX {
            return Err("cal.errGroupMax");
        }
        self.groups.push(g);
        Ok(())
    }

    pub fn update_group(&mut self, id: &str, name: &str, color: &str) -> Result<(), &'static str> {
        let g = self.group_of(id.to_string(), name, color)?;
        if let Some(x) = self.groups.iter_mut().find(|x| x.id == id) {
            *x = g;
        }
        Ok(())
    }

    /// The group goes; its items stay, without a group.
    pub fn delete_group(&mut self, id: &str) {
        self.groups.retain(|g| g.id != id);
        for e in self.events.iter_mut().filter(|e| e.group.as_deref() == Some(id)) {
            e.group = None;
        }
    }

    fn group_of(&self, id: String, name: &str, color: &str) -> Result<Group, &'static str> {
        let name: String = name.trim().chars().take(30).collect();
        if name.is_empty() {
            return Err("cal.errGroupName");
        }
        Ok(Group { id, name, color: if hex_ok(color) { color.to_uppercase() } else { "#7C8499".into() } })
    }

    // ---- shortcuts ----

    /// "drive.google.com" becomes "https://drive.google.com/". Only http and https with a dotted host are kept.
    // shortcut: no full URL parsing (no punycode or percent-encoding clean-up); upgrade if odd addresses are reported.
    pub fn add_link(&mut self, id: String, name: &str, url: &str) -> Result<(), &'static str> {
        let url = norm_url(url).ok_or("md.errUrl")?;
        let name: String = name.trim().chars().take(40).collect();
        let name = if name.is_empty() { host_of(&url) } else { name };
        self.links.push(Link { id, name, url, sample: false });
        Ok(())
    }

    pub fn remove_link(&mut self, id: &str) {
        self.links.retain(|l| l.id != id);
    }

    /// One place earlier (-1) or later (1); the ends stay put.
    pub fn move_link(&mut self, id: &str, dir: i32) {
        let Some(i) = self.links.iter().position(|l| l.id == id) else { return };
        let j = i as i64 + i64::from(dir.signum());
        if (0..self.links.len() as i64).contains(&j) {
            self.links.swap(i, j as usize);
        }
    }

    /// Drag and drop: the shortcut takes the place of the one it is dropped on.
    pub fn move_link_to(&mut self, id: &str, target: &str) {
        let at = |x: &str| self.links.iter().position(|l| l.id == x);
        let (Some(i), Some(j)) = (at(id), at(target)) else { return };
        let link = self.links.remove(i);
        self.links.insert(j, link);
    }

    /// "Remove examples": everything the classic page marked as an example.
    pub fn clear_samples(&mut self) {
        self.events.retain(|e| !e.sample);
        self.tasks.retain(|t| !t.sample);
        self.links.retain(|l| !l.sample);
    }

    pub fn has_samples(&self) -> bool {
        self.events.iter().any(|e| e.sample) || self.tasks.iter().any(|t| t.sample) || self.links.iter().any(|l| l.sample)
    }
}

fn norm_url(raw: &str) -> Option<String> {
    let s = raw.trim();
    let scheme_end = s.find(':').filter(|&i| i > 0 && s.as_bytes()[0].is_ascii_alphabetic() && s[..i].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'.' || b == b'-'));
    let full = match scheme_end {
        Some(_) => s.to_string(),
        None if s.is_empty() => return None,
        None => format!("https://{s}"),
    };
    if !link_ok(&full) {
        return None;
    }
    let (scheme, rest) = full.split_once("://")?;
    let host_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(host_len);
    Some(format!("{}://{}{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase(), if tail.is_empty() { "/" } else { tail }))
}

/// The tile colour of a shortcut: a hue from its name, the same sum the classic page uses.
pub fn tile_hue(name: &str) -> u32 {
    let name = if name.is_empty() { "?" } else { name };
    name.encode_utf16().fold(0u32, |h, c| (h * 31 + u32::from(c)) % 360)
}

fn score_of(s: &str) -> Result<Option<f64>, &'static str> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    match number(s) {
        None => Err("md.errScore"),
        Some(n) if n < 0.0 => Err("md.errNeg"),
        Some(n) => Ok(Some(n)),
    }
}

// ---------- steps, lessons, focus time, weighted grades and search ----------

/// Where a course stands against the pass mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Need {
    /// the average to reach on the exams still open, and their share of the grade in percent
    Score { score: f64, left: f64 },
    Passed,
    Failed,
    OutOfReach { score: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CourseGrade {
    pub average: Option<f64>,
    pub weighted: bool,
    pub need: Option<Need>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// "exam", "assignment", "project", "other", "class" or "link"
    pub kind: String,
    pub id: String,
    pub title: String,
    pub course: String,
    pub date: String,
}

/// Lower case for searching; the Turkish dotted and dotless i all count as "i".
pub fn fold(s: &str) -> String {
    s.chars().map(|c| if matches!(c, 'İ' | 'I' | 'ı') { 'i' } else { c }).flat_map(char::to_lowercase).collect()
}

fn tenth(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

impl State {
    fn subs_mut(&mut self, id: &str) -> Option<&mut Vec<Sub>> {
        match self.tasks.iter_mut().find(|t| t.id == id) {
            Some(t) => Some(&mut t.subs),
            None => self.events.iter_mut().find(|e| e.id == id).map(|e| &mut e.subs),
        }
    }

    pub fn subs_of(&self, id: &str) -> &[Sub] {
        let task = self.tasks.iter().find(|t| t.id == id).map(|t| &t.subs);
        task.or_else(|| self.events.iter().find(|e| e.id == id).map(|e| &e.subs)).map_or(&[], Vec::as_slice)
    }

    pub fn add_sub(&mut self, id: &str, text: &str) {
        let t: String = text.trim().chars().take(120).collect();
        if let Some(v) = self.subs_mut(id).filter(|v| !t.is_empty() && v.len() < SUB_MAX) {
            v.push(Sub { t, done: false });
        }
    }

    pub fn toggle_sub(&mut self, id: &str, i: usize) {
        if let Some(x) = self.subs_mut(id).and_then(|v| v.get_mut(i)) {
            x.done = !x.done;
        }
    }

    pub fn remove_sub(&mut self, id: &str, i: usize) {
        if let Some(v) = self.subs_mut(id).filter(|v| i < v.len()) {
            v.remove(i);
        }
    }

    /// Adds a lesson to the week. The error is a translation key.
    pub fn add_class(&mut self, c: Class) -> Result<(), &'static str> {
        let cut = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
        let c = Class { course: cut(&c.course, 60), room: cut(&c.room, 40), teacher: cut(&c.teacher, 60), ..c };
        if c.course.is_empty() {
            return Err("tt.errCourse");
        }
        if !time_ok(&c.start) || (!c.end.is_empty() && (!time_ok(&c.end) || c.end <= c.start)) {
            return Err("tt.errTime");
        }
        if c.day > 6 || self.classes.len() >= CLASS_MAX {
            return Err("tt.errFull");
        }
        self.classes.push(c);
        Ok(())
    }

    pub fn delete_class(&mut self, id: &str) {
        self.classes.retain(|c| c.id != id);
    }

    /// The lessons of one weekday (0 is Monday), earliest first.
    pub fn classes_on(&self, day: u8) -> Vec<&Class> {
        let mut v: Vec<&Class> = self.classes.iter().filter(|c| c.day == day).collect();
        v.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.course.cmp(&b.course)));
        v
    }

    pub fn add_session(&mut self, id: String, date: &str, course: &str, minutes: u32) {
        if minutes == 0 || day_num(date).is_none() {
            return;
        }
        self.sessions.push(Session { id, date: date.into(), course: course.trim().chars().take(60).collect(), minutes: minutes.min(600) });
        keep_newest(&mut self.sessions);
    }

    /// Focus minutes per course from `from` to `to` (both included), most first.
    pub fn focus_between(&self, from: &str, to: &str) -> Vec<(String, u32)> {
        let mut v: Vec<(String, u32)> = vec![];
        for x in self.sessions.iter().filter(|x| x.date.as_str() >= from && x.date.as_str() <= to) {
            match v.iter_mut().find(|(c, _)| *c == x.course) {
                Some(e) => e.1 += x.minutes,
                None => v.push((x.course.clone(), x.minutes)),
            }
        }
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// The course's average. Once any of its exams has a weight, only weighted exams count, and `need` says what is
    /// still needed to reach `pass`. Weights that do not add up to 100 yet leave the rest open.
    pub fn course_grade(&self, course: &str, pass: f64) -> CourseGrade {
        let exams: Vec<&Event> = self.events.iter().filter(|e| e.kind == "exam" && e.course == course && e.max > 0.0).collect();
        if !exams.iter().any(|e| e.weight.is_some()) {
            let graded: Vec<&Event> = exams.into_iter().filter(|e| e.score.is_some()).collect();
            return CourseGrade { average: State::average(&graded), weighted: false, need: None };
        }
        let total = exams.iter().filter_map(|e| e.weight).sum::<f64>().max(100.0);
        let (mut done, mut got) = (0.0, 0.0);
        for e in &exams {
            if let (Some(w), Some(score)) = (e.weight, e.score) {
                done += w;
                got += score / e.max * 100.0 * w;
            }
        }
        if done <= 0.0 {
            return CourseGrade { average: None, weighted: true, need: None };
        }
        let left = total - done;
        let need = if left < 0.001 {
            if got / total >= pass - 1e-9 { Need::Passed } else { Need::Failed }
        } else {
            // rounded up, so that reaching the number shown really passes
            let score = ((pass * total - got) / left * 10.0 - 1e-6).ceil() / 10.0;
            if score <= 0.0 {
                Need::Passed
            } else if score > 100.0 {
                Need::OutOfReach { score }
            } else {
                Need::Score { score, left: tenth(left / total * 100.0) }
            }
        };
        CourseGrade { average: Some(tenth(got / done)), weighted: true, need: Some(need) }
    }

    /// The average shown for the whole planner: every graded exam counts once, or, when weights are in use, every course does.
    pub fn overall(&self) -> Option<f64> {
        if !self.events.iter().any(|e| e.kind == "exam" && e.weight.is_some()) {
            return State::average(&self.graded());
        }
        let mut seen: Vec<&str> = vec![];
        let mut list = vec![];
        for e in self.events.iter().filter(|e| e.kind == "exam") {
            if !seen.contains(&e.course.as_str()) {
                seen.push(&e.course);
                list.extend(self.course_grade(&e.course, 0.0).average);
            }
        }
        (!list.is_empty()).then(|| tenth(list.iter().sum::<f64>() / list.len() as f64))
    }

    /// Everything whose title, course, note or steps hold all the words of `q`, newest date first.
    pub fn search(&self, q: &str) -> Vec<Hit> {
        let words: Vec<String> = fold(q).split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            return vec![];
        }
        let has = |parts: &[&str]| {
            let all = fold(&parts.join("\n"));
            words.iter().all(|w| all.contains(w.as_str()))
        };
        let subs = |v: &[Sub]| v.iter().map(|x| x.t.as_str()).collect::<Vec<_>>().join("\n");
        let hit = |kind: &str, id: &str, title: &str, course: &str, date: &str| Hit { kind: kind.into(), id: id.into(), title: title.into(), course: course.into(), date: date.into() };
        let mut out = vec![];
        for e in self.events.iter().filter(|e| has(&[&e.title, &e.course, &e.note, &subs(&e.subs)])) {
            out.push(hit(&e.kind, &e.id, &e.title, &e.course, &e.date));
        }
        for t in self.tasks.iter().filter(|t| has(&[&t.title, &t.course, &t.note, &subs(&t.subs)])) {
            out.push(hit("assignment", &t.id, &t.title, &t.course, &t.due));
        }
        out.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.title.cmp(&b.title)));
        for c in self.classes.iter().filter(|c| has(&[&c.course, &c.room, &c.teacher])) {
            out.push(hit("class", &c.id, &c.course, &c.room, ""));
        }
        for l in self.links.iter().filter(|l| has(&[&l.name, &l.url])) {
            out.push(hit("link", &l.id, &l.name, &l.url, ""));
        }
        out.truncate(100);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("n{n}")
        }
    }

    fn state(v: Value) -> State {
        normalize(Some(&v), &mut ids())
    }

    #[test]
    fn a_dragged_shortcut_takes_the_place_it_is_dropped_on() {
        let mut s = State::default();
        for n in ["a", "b", "c"] {
            s.add_link(n.into(), n, "https://a.com/").unwrap();
        }
        let ids = |s: &State| s.links.iter().map(|l| l.id.clone()).collect::<String>();
        s.move_link_to("a", "c");
        assert_eq!(ids(&s), "bca");
        s.move_link_to("a", "b");
        assert_eq!(ids(&s), "abc");
        s.move_link_to("zz", "a");
        assert_eq!(ids(&s), "abc");
    }

    #[test]
    fn dates_are_real_dates_only() {
        assert!(day_num("2024-02-29").is_some());
        for bad in ["2023-02-29", "2026-13-01", "2026-00-10", "2026-2-3", "2026/12/19", "", "2026-12-1é", "20261219"] {
            assert!(day_num(bad).is_none(), "{bad}");
        }
        assert_eq!(day_num("1970-01-01"), Some(0));
    }

    #[test]
    fn day_arithmetic_crosses_months_years_and_leap_days() {
        assert_eq!(add_days("2026-12-19", 13), "2027-01-01");
        assert_eq!(add_days("2024-02-28", 1), "2024-02-29");
        assert_eq!(add_days("2023-02-28", 1), "2023-03-01");
        assert_eq!(add_days("2026-01-01", -1), "2025-12-31");
        assert_eq!(diff_days("2026-12-25", "2026-12-19"), 6);
        assert_eq!(add_days("bad", 3), "bad");
        for n in [-719_000, -1, 0, 1, 19_000, 2_900_000] {
            assert_eq!(day_num(&ymd(n)), Some(n));
        }
    }

    #[test]
    fn weekdays_start_on_monday() {
        assert_eq!(weekday("2026-12-19"), 5); // Saturday
        assert_eq!(weekday("2026-12-21"), 0); // Monday
        assert_eq!(weekday("2026-12-20"), 6); // Sunday
        assert_eq!(weekday("1970-01-01"), 3); // Thursday
    }

    #[test]
    fn month_grids_are_whole_weeks() {
        let c = month_cells(2026, 12); // 1 Dec 2026 is a Tuesday, 31 days
        assert_eq!(c.len() % 7, 0);
        assert_eq!(c[0], None);
        assert_eq!(c[1].as_deref(), Some("2026-12-01"));
        assert_eq!(c.iter().flatten().count(), 31);
        assert_eq!(month_cells(2024, 2).iter().flatten().count(), 29);
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
        assert_eq!(shift_month(2026, 6, -18), (2024, 12));
    }

    #[test]
    fn nothing_saved_is_an_empty_planner() {
        assert_eq!(normalize(None, &mut ids()), State::default());
        assert_eq!(state(json!([1, 2])), State::default());
        assert_eq!(state(json!({"events": "x", "tasks": 5})), State::default());
    }

    #[test]
    fn a_document_saved_by_the_classic_page_loads_and_saves_back_the_same() {
        let saved = json!({
            "v": 1,
            "events": [
                {"id":"e1","type":"exam","title":"Calculus midterm","course":"Calculus II","date":"2026-12-25","endDate":"","time":"10:00","score":null,"max":100.0,"note":"Ch 5 to 8","group":"g1"},
                {"id":"e2","type":"project","title":"Project","course":"","date":"2026-12-20","endDate":"2027-01-05","time":"","score":88.5,"max":100.0,"note":"","sample":true}
            ],
            "tasks": [{"id":"t1","title":"Lab report","course":"Physics","due":"2026-12-21","done":false,"note":""}],
            "links": [{"id":"l1","name":"Gmail","url":"https://mail.google.com/"}],
            "groups": [{"id":"g1","name":"Medicine","color":"#D6336C"}]
        });
        let s = state(saved.clone());
        assert_eq!(s.events.len(), 2);
        assert_eq!(s.events[0].group.as_deref(), Some("g1"));
        assert_eq!(serde_json::to_value(&s).unwrap(), saved);
    }

    #[test]
    fn bad_parts_are_dropped_or_replaced_one_by_one() {
        let s = state(json!({
            "events": [
                {"id":"<b>","type":"party","title":"T","date":"2026-02-30"},
                {"id":"ok","type":"party","title":7,"date":"2026-12-25","max":-5,"score":"7,5","time":"9:00","group":"missing","note":"n"},
                "text", null
            ],
            "tasks": [{"title":"no date"}, {"id":"t","title":"A","due":"2026-12-25","done":"yes"}],
            "links": [{"name":"x","url":"javascript:alert(1)"}, {"url":"https://www.example.com/a"}, {"url":"https://localhost"}, {"url":"drive.google.com"}],
            "groups": [{"id":"g","name":"  "}, {"id":"g","name":"A","color":"red"}, {"id":"g","name":"B"}]
        }));
        assert_eq!(s.events.len(), 1);
        let e = &s.events[0];
        assert_eq!((e.kind.as_str(), e.title.as_str(), e.max, e.score, e.time.as_str(), e.group.clone()), ("other", "7", 100.0, Some(7.5), "", None));
        assert_eq!(s.tasks.len(), 1);
        assert!(!s.tasks[0].done);
        assert!(!s.tasks[0].id.is_empty());
        assert_eq!(s.links.len(), 1);
        assert_eq!(s.links[0].name, "example.com");
        assert_eq!(s.groups, vec![Group { id: "g".into(), name: "A".into(), color: "#7C8499".into() }]);
    }

    #[test]
    fn at_most_forty_groups() {
        let g: Vec<Value> = (0..60).map(|i| json!({"id": format!("g{i}"), "name": format!("G{i}")})).collect();
        assert_eq!(state(json!({ "groups": g })).groups.len(), 40);
    }

    #[test]
    fn grades_average_and_percent() {
        let s = state(json!({"events":[
            {"id":"a","type":"exam","title":"A","date":"2026-12-01","score":88,"max":100},
            {"id":"b","type":"exam","title":"B","date":"2026-12-02","score":41,"max":50},
            {"id":"c","type":"exam","title":"C","date":"2026-12-03"},
            {"id":"d","type":"project","title":"D","date":"2026-12-04","score":5,"max":10}
        ]}));
        let g = s.graded();
        assert_eq!(g.len(), 2);
        assert_eq!(State::average(&g), Some(85.0)); // (88 + 82) / 2
        assert_eq!(State::average(&[]), None);
        assert_eq!(pct(41.0, 50.0), 82.0);
        assert_eq!(pct(1.0, 3.0), 33.3);
        assert_eq!(pct(1.0, 0.0), 0.0);
    }

    fn planner() -> State {
        state(json!({
            "events": [
                {"id":"x","type":"exam","title":"Exam","date":"2026-12-22","time":"10:00"},
                {"id":"p","type":"project","title":"Project","date":"2026-12-17","endDate":"2026-12-24"}
            ],
            "tasks": [
                {"id":"t1","title":"Late","due":"2026-12-18","done":false},
                {"id":"t2","title":"Done","due":"2026-12-20","done":true},
                {"id":"t3","title":"B task","due":"2026-12-22","done":false},
                {"id":"t4","title":"A task","due":"2026-12-22","done":false}
            ]
        }))
    }

    #[test]
    fn a_day_lists_timed_items_first_then_by_title() {
        let t: Vec<String> = planner().items_on("2026-12-22").into_iter().map(|i| i.title).collect();
        assert_eq!(t, ["Exam", "A task", "B task", "Project"]);
    }

    #[test]
    fn upcoming_skips_done_tasks_and_repeats_no_span() {
        let up = planner().upcoming("2026-12-19", 5);
        let titles: Vec<&str> = up.iter().map(|(_, i)| i.title.as_str()).collect();
        assert!(!titles.contains(&"Done"));
        assert!(!titles.contains(&"Late")); // before today
        // the project began on the 17th: it shows once, today, not on every day it runs
        assert_eq!(titles.iter().filter(|t| **t == "Project").count(), 1);
        assert_eq!(up[0].0, "2026-12-19");
        let first_project = up.iter().find(|(_, i)| i.title == "Project").unwrap();
        assert_eq!(first_project.0, "2026-12-19");
    }

    #[test]
    fn pending_tasks_come_by_due_date_then_title() {
        let s = planner();
        let order: Vec<&str> = s.pending_tasks().iter().map(|t| t.title.as_str()).collect();
        assert_eq!(order, ["Late", "A task", "B task"]);
    }

    #[test]
    fn adding_checks_every_field_and_names_the_message() {
        let mut s = State::default();
        let base = NewItem { kind: "exam".into(), title: " Physics ".into(), date: "2026-12-25".into(), ..NewItem::default() };
        let bad = |f: &dyn Fn(&mut NewItem)| { let mut n = base.clone(); f(&mut n); State::default().add_item("i".into(), &n) };
        assert_eq!(bad(&|n| n.title = "  ".into()), Err("md.errTitle"));
        assert_eq!(bad(&|n| n.date = "".into()), Err("md.errDate"));
        assert_eq!(bad(&|n| n.end_date = "2026-12-01".into()), Err("md.errEnd"));
        assert_eq!(bad(&|n| n.score = "abc".into()), Err("md.errScore"));
        assert_eq!(bad(&|n| n.score = "-1".into()), Err("md.errNeg"));
        assert_eq!(bad(&|n| n.max = "0".into()), Err("md.errMax"));
        assert_eq!(s.add_item("e1".into(), &base), Ok(()));
        assert_eq!((s.events[0].title.as_str(), s.events[0].max, s.events[0].score), ("Physics", 100.0, None));
        let task = NewItem { kind: "assignment".into(), title: "Lab".into(), date: "2026-12-26".into(), course: " Physics ".into(), ..NewItem::default() };
        assert_eq!(s.add_item("t1".into(), &task), Ok(()));
        assert_eq!((s.tasks[0].due.as_str(), s.tasks[0].course.as_str()), ("2026-12-26", "Physics"));
    }

    #[test]
    fn tasks_toggle_and_delete_and_scores_set_and_clear() {
        let mut s = planner();
        s.toggle_task("t1");
        assert!(s.tasks[0].done);
        s.toggle_task("t1");
        assert!(!s.tasks[0].done);
        s.toggle_task("nope");
        s.delete_task("t1");
        assert_eq!(s.tasks.len(), 3);
        assert_eq!(s.set_score("x", "7,5"), Ok(()));
        assert_eq!(s.events[0].score, Some(7.5));
        assert_eq!(s.set_score("x", "-2"), Err("md.errNeg"));
        assert_eq!(s.events[0].score, Some(7.5)); // a refused score changes nothing
        assert_eq!(s.set_score("x", ""), Ok(()));
        assert_eq!(s.events[0].score, None);
        s.delete_event("x");
        assert_eq!(s.events.len(), 1);
    }

    #[test]
    fn courses_are_listed_once_and_sorted() {
        let s = state(json!({"events":[{"id":"a","title":"a","date":"2026-12-01","course":"Physics"}],"tasks":[{"id":"b","title":"b","due":"2026-12-01","course":"Art"},{"id":"c","title":"c","due":"2026-12-01","course":"Physics"}]}));
        assert_eq!(s.courses(), ["Art", "Physics"]);
    }

    #[test]
    fn editing_keeps_place_done_mark_and_refuses_bad_input() {
        let mut s = planner();
        let mut n = NewItem::from_task(&s.tasks[2]); // "B task"
        assert_eq!((n.kind.as_str(), n.title.as_str()), ("assignment", "B task"));
        n.title = " Renamed ".into();
        n.course = "Art".into();
        s.toggle_task("t3");
        assert_eq!(s.update_item("t3", &n), Ok(()));
        assert_eq!((s.tasks[2].title.as_str(), s.tasks[2].course.as_str(), s.tasks[2].done), ("Renamed", "Art", true));
        assert_eq!(s.tasks.len(), 4);
        n.title = "".into();
        assert_eq!(s.update_item("t3", &n), Err("md.errTitle"));
        assert_eq!(s.tasks[2].title, "Renamed");
        // an event keeps its example mark; its score text survives the round trip through the form
        let mut e = NewItem::from_event(&s.events[0]);
        assert_eq!((e.score.as_str(), e.max.as_str()), ("", "100"));
        e.score = "7,5".into();
        e.title = "Exam 2".into();
        assert_eq!(s.update_item("x", &e), Ok(()));
        assert_eq!((s.events[0].title.as_str(), s.events[0].score), ("Exam 2", Some(7.5)));
        assert_eq!(NewItem::from_event(&s.events[0]).score, "7.5");
    }

    #[test]
    fn an_assignment_can_become_an_event_and_back() {
        let mut s = planner();
        let mut n = NewItem::from_task(&s.tasks[0]);
        n.kind = "exam".into();
        assert_eq!(s.update_item("t1", &n), Ok(()));
        assert!(s.tasks.iter().all(|t| t.id != "t1"));
        assert_eq!(s.events.last().map(|e| (e.id.as_str(), e.kind.as_str())), Some(("t1", "exam")));
        n.kind = "assignment".into();
        assert_eq!(s.update_item("t1", &n), Ok(()));
        assert!(s.events.iter().all(|e| e.id != "t1"));
        assert_eq!(s.tasks.last().map(|t| t.id.as_str()), Some("t1"));
        assert_eq!(s.update_item("nope", &n), Ok(())); // unknown id: nothing happens
        assert_eq!((s.events.len(), s.tasks.len()), (2, 4));
    }

    #[test]
    fn groups_are_added_edited_and_deleted_without_losing_items() {
        let mut s = State::default();
        assert_eq!(s.add_group("g1".into(), "  ", "#D6336C"), Err("cal.errGroupName"));
        assert_eq!(s.add_group("g1".into(), " Medicine ", "#d6336c"), Ok(()));
        assert_eq!(s.add_group("g2".into(), "Birthdays", "red"), Ok(()));
        assert_eq!((s.groups[0].name.as_str(), s.groups[0].color.as_str(), s.groups[1].color.as_str()), ("Medicine", "#D6336C", "#7C8499"));
        let n = NewItem { kind: "other".into(), title: "Pills".into(), date: "2026-12-20".into(), group: "g1".into(), ..NewItem::default() };
        assert_eq!(s.add_item("a".into(), &n), Ok(()));
        let bad = NewItem { group: "missing".into(), ..n.clone() };
        assert_eq!(s.add_item("b".into(), &bad), Ok(()));
        assert_eq!((s.events[0].group.as_deref(), s.events[1].group.as_deref()), (Some("g1"), None));
        assert_eq!(s.update_group("g1", "Meds", "#0B8F63"), Ok(()));
        assert_eq!(s.groups[0].name, "Meds");
        s.delete_group("g1");
        assert_eq!((s.groups.len(), s.events.len(), s.events[0].group.clone()), (1, 2, None));
        for i in 0..GROUP_MAX {
            let _ = s.add_group(format!("n{i}"), "G", "#2540D9");
        }
        assert_eq!(s.groups.len(), GROUP_MAX);
        assert_eq!(s.add_group("x".into(), "One more", "#2540D9"), Err("cal.errGroupMax"));
    }

    #[test]
    fn shortcut_addresses_are_cleaned_and_checked() {
        let mut s = State::default();
        assert_eq!(s.add_link("a".into(), "", "drive.google.com"), Ok(()));
        assert_eq!((s.links[0].url.as_str(), s.links[0].name.as_str()), ("https://drive.google.com/", "drive.google.com"));
        assert_eq!(s.add_link("b".into(), " Wiki ", "HTTP://WWW.Wikipedia.org/Wiki/Rust?x=1"), Ok(()));
        assert_eq!((s.links[1].url.as_str(), s.links[1].name.as_str()), ("http://www.wikipedia.org/Wiki/Rust?x=1", "Wiki"));
        for bad in ["", "   ", "javascript:alert(1)", "ftp://files.example.com", "localhost", "https://localhost", "not a url.com", "mailto:a@b.com"] {
            assert_eq!(s.add_link("z".into(), "", bad), Err("md.errUrl"), "{bad}");
        }
        assert_eq!(s.links.len(), 2);
        // what is saved loads back unchanged
        let doc = serde_json::to_value(&s).unwrap();
        assert_eq!(normalize(Some(&doc), &mut ids()).links, s.links);
    }

    #[test]
    fn shortcuts_move_and_go() {
        let mut s = State::default();
        for (i, u) in ["a.com", "b.com", "c.com"].iter().enumerate() {
            s.add_link(format!("l{i}"), "", u).unwrap();
        }
        let order = |s: &State| s.links.iter().map(|l| l.id.clone()).collect::<Vec<_>>();
        s.move_link("l0", -1); // already first
        s.move_link("l2", 1); // already last
        assert_eq!(order(&s), ["l0", "l1", "l2"]);
        s.move_link("l0", 1);
        assert_eq!(order(&s), ["l1", "l0", "l2"]);
        s.move_link("l2", -1);
        assert_eq!(order(&s), ["l1", "l2", "l0"]);
        s.remove_link("l2");
        assert_eq!(order(&s), ["l1", "l0"]);
    }

    #[test]
    fn tile_colour_matches_the_classic_page_and_examples_can_be_cleared() {
        assert_eq!(tile_hue("Gmail"), ("Gmail".chars().fold(0u32, |h, c| (h * 31 + c as u32) % 360)));
        assert_eq!(tile_hue(""), tile_hue("?"));
        assert!(tile_hue("日本語") < 360);
        let mut s = state(json!({"events":[{"id":"a","title":"x","date":"2026-12-01","sample":true},{"id":"b","title":"y","date":"2026-12-01"}],
            "tasks":[{"id":"t","title":"z","due":"2026-12-01","sample":true}],"links":[{"id":"l","url":"https://a.com/","sample":true}]}));
        assert!(s.has_samples());
        s.clear_samples();
        assert_eq!((s.events.len(), s.tasks.len(), s.links.len(), s.has_samples()), (1, 0, 0, false));
    }

    #[test]
    fn steps_are_added_ticked_removed_and_survive_edits_and_reloading() {
        let mut s = State::default();
        s.add_item("t1".into(), &NewItem { kind: "assignment".into(), title: "Lab".into(), date: "2027-01-05".into(), ..NewItem::default() }).unwrap();
        s.add_sub("t1", "  read  ");
        s.add_sub("t1", "write");
        s.add_sub("t1", "   ");
        s.toggle_sub("t1", 0);
        s.toggle_sub("t1", 9);
        s.update_item("t1", &NewItem { kind: "project".into(), title: "Lab".into(), date: "2027-01-05".into(), ..NewItem::default() }).unwrap();
        assert_eq!(s.subs_of("t1").len(), 2);
        let back = state(serde_json::to_value(&s).unwrap());
        assert_eq!(back.subs_of("t1"), [Sub { t: "read".into(), done: true }, Sub { t: "write".into(), done: false }]);
        s.remove_sub("t1", 0);
        assert_eq!(s.subs_of("t1")[0].t, "write");
    }

    #[test]
    fn a_weighted_course_says_what_the_rest_must_bring() {
        let exam = |id: &str, score: Value, weight: Value| json!({"id":id,"type":"exam","title":id,"course":"Math","date":"2027-01-01","score":score,"max":100,"weight":weight});
        let s = state(json!({"events":[exam("mid", json!(40), json!(40)), exam("final", json!(null), json!(60))]}));
        let g = s.course_grade("Math", 50.0);
        assert_eq!((g.average, g.weighted), (Some(40.0), true));
        // 40·40 + x·60 = 50·100, so x = 56.66… rounded up
        assert_eq!(g.need, Some(Need::Score { score: 56.7, left: 60.0 }));
        // the final is not entered yet: the other 60 percent is still open
        let only = state(json!({"events":[exam("mid", json!(100), json!(40))]}));
        assert_eq!(only.course_grade("Math", 50.0).need, Some(Need::Score { score: 16.7, left: 60.0 }));
        assert_eq!(only.course_grade("Math", 30.0).need, Some(Need::Passed));
        let low = state(json!({"events":[exam("mid", json!(0), json!(80)), exam("final", json!(null), json!(20))]}));
        assert_eq!(low.course_grade("Math", 50.0).need, Some(Need::OutOfReach { score: 250.0 }));
        let over = state(json!({"events":[exam("mid", json!(30), json!(100))]}));
        assert_eq!(over.course_grade("Math", 50.0).need, Some(Need::Failed));
    }

    #[test]
    fn without_weights_the_average_is_as_before() {
        let exam = |id: &str, course: &str, score: u32, weight: Value| json!({"id":id,"type":"exam","title":id,"course":course,"date":"2027-01-01","score":score,"max":100,"weight":weight});
        let s = state(json!({"events":[exam("a","X",100,json!(null)), exam("b","X",100,json!(null)), exam("c","Y",40,json!(null))]}));
        assert_eq!(s.overall(), Some(80.0));
        // with a weight anywhere, each course counts once
        let w = state(json!({"events":[exam("a","X",100,json!(100)), exam("c","Y",40,json!(null))]}));
        assert_eq!(w.overall(), Some(70.0));
    }

    #[test]
    fn lessons_are_checked_and_listed_by_time() {
        let c = |id: &str, start: &str, end: &str| Class { id: id.into(), course: "Math".into(), day: 2, start: start.into(), end: end.into(), room: String::new(), teacher: String::new() };
        let mut s = State::default();
        assert_eq!(s.add_class(c("a", "", "")), Err("tt.errTime"));
        assert_eq!(s.add_class(c("a", "10:00", "09:00")), Err("tt.errTime"));
        assert_eq!(s.add_class(Class { course: " ".into(), ..c("a", "10:00", "") }), Err("tt.errCourse"));
        s.add_class(c("b", "13:00", "14:00")).unwrap();
        s.add_class(c("a", "09:00", "")).unwrap();
        assert_eq!(s.classes_on(2).iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(s.classes_on(3).is_empty());
        s.delete_class("a");
        assert_eq!(state(serde_json::to_value(&s).unwrap()), s);
    }

    #[test]
    fn focus_time_is_summed_per_course_and_capped() {
        let mut s = State::default();
        s.add_session("1".into(), "2027-01-04", "Math", 25);
        s.add_session("2".into(), "2027-01-05", "Art", 50);
        s.add_session("3".into(), "2027-01-05", "Math", 30);
        s.add_session("4".into(), "2027-01-05", "Math", 0);
        assert_eq!(s.focus_between("2027-01-04", "2027-01-10"), [("Math".to_string(), 55), ("Art".to_string(), 50)]);
        for i in 0..SESSION_MAX {
            s.add_session(format!("n{i}"), "2027-02-01", "", 1);
        }
        assert_eq!(s.sessions.len(), SESSION_MAX);
        assert!(s.sessions.iter().all(|x| x.date == "2027-02-01"));
    }

    #[test]
    fn search_finds_every_word_in_any_field_and_reads_turkish_letters() {
        let s = state(json!({
            "events":[{"id":"e1","type":"exam","title":"İngilizce vize","course":"ING 101","date":"2027-01-10","note":"unit 3"}],
            "tasks":[{"id":"t1","title":"Rapor","course":"Fizik","due":"2027-01-02","subs":[{"t":"grafik çiz"}]}],
            "classes":[{"id":"c1","course":"Fizik","day":0,"start":"09:00","room":"B12"}]
        }));
        let ids = |q: &str| s.search(q).into_iter().map(|h| h.id).collect::<Vec<_>>();
        assert_eq!(ids("ingilizce UNIT"), ["e1"]);
        assert_eq!(ids("fizik"), ["t1", "c1"]);
        assert_eq!(ids("GRAFİK"), ["t1"]);
        assert!(ids("  ").is_empty() && ids("kimya").is_empty());
    }
}
