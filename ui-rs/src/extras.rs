//! Weekly timetable, focus timer, search and the steps under a task. Like `screens`, they only show `model::State` and
//! call its methods; the timer's rules are in `focus.rs`.

use crate::focus::{self, Timer};
use crate::model::{self, Class};
use crate::reminders;
use crate::screens::{delete_ctl, head, new_id, pill, select_field, text_input, today, Ctx};
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::time::Duration;
use wasm_bindgen::{JsCast, JsValue};

pub(crate) fn element(id: &str) -> Option<web_sys::Element> {
    web_sys::window()?.document()?.get_element_by_id(id)
}

// ---------- steps of a task or project ----------

/// The button under a title that opens and closes its steps.
pub fn steps_button(c: Ctx, open: RwSignal<Option<String>>, id: String) -> impl IntoView {
    let subs = c.state.with(|s| s.subs_of(&id).to_vec());
    let done = subs.iter().filter(|x| x.done).count();
    let label = if subs.is_empty() { c.t("sub.add") } else { c.tv("sub.count", &[("done", &done.to_string()), ("total", &subs.len().to_string())]) };
    let shown = open.get().as_deref() == Some(id.as_str());
    view! {
        <button type="button" class="bare steps-btn" aria-expanded=if shown { "true" } else { "false" }
            on:click=move |_| open.set((!shown).then(|| id.clone()))>{label}</button>
    }
}

/// The steps themselves, when open.
pub fn steps(c: Ctx, open: RwSignal<Option<String>>, id: String) -> Option<impl IntoView> {
    if open.get().as_deref() != Some(id.as_str()) {
        return None;
    }
    let rows = c
        .state
        .with(|s| s.subs_of(&id).to_vec())
        .into_iter()
        .enumerate()
        .map(|(i, x)| {
            let (a, b) = (id.clone(), id.clone());
            let remove = c.tv("sub.remove", &[("name", &x.t)]);
            view! {
                <div class="sub-row">
                    <label class:done=x.done>
                        <input type="checkbox" prop:checked=x.done on:change=move |_| c.change(|s| s.toggle_sub(&a, i)) />
                        <span>{x.t}</span>
                    </label>
                    <button type="button" class="btn small quiet" aria-label=remove on:click=move |_| c.change(|s| s.remove_sub(&b, i))>"×"</button>
                </div>
            }
        })
        .collect_view();
    let input = NodeRef::<leptos::html::Input>::new();
    let add = move |e: web_sys::SubmitEvent| {
        e.prevent_default();
        let Some(text) = input.get_untracked().map(|i| i.value()) else { return };
        c.change(|s| s.add_sub(&id, &text));
        // the list is drawn again; put the cursor back for the next step
        set_timeout(
            || {
                if let Some(f) = element("sub-add").and_then(|x| x.dyn_into::<web_sys::HtmlElement>().ok()) {
                    let _ = f.focus();
                }
            },
            Duration::from_millis(30),
        );
    };
    Some(view! {
        <div class="subs">
            {rows}
            <form class="sub-new" on:submit=add>
                <input id="sub-add" node_ref=input maxlength="120" aria-label=c.t("sub.placeholder") placeholder=c.t("sub.placeholder") />
                <button type="submit" class="btn small">{c.t("common.add")}</button>
            </form>
        </div>
    })
}

// ---------- timetable ----------

fn day_name(c: Ctx, day: u8) -> String {
    c.fmt(&model::add_days("2024-01-01", i64::from(day)), &[("weekday", "long")])
}

pub fn timetable(c: Ctx) -> impl IntoView {
    let editing: RwSignal<Option<String>> = RwSignal::new(None);
    let confirm: RwSignal<Option<String>> = RwSignal::new(None);
    let field = |v: &str| RwSignal::new(v.to_string());
    let (course, start, end, room, teacher) = (field(""), field(""), field(""), field(""), field(""));
    let day = field(&model::weekday(&today()).to_string());
    let err: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let clear = move || {
        editing.set(None);
        for f in [course, start, end, room, teacher] {
            f.set(String::new());
        }
        err.set(None);
    };
    let save = move |e: web_sys::SubmitEvent| {
        e.prevent_default();
        let mut s = c.state.get_untracked();
        let old = editing.get_untracked();
        if let Some(id) = &old {
            s.delete_class(id);
        }
        let lesson = Class {
            id: old.unwrap_or_else(new_id),
            course: course.get_untracked(),
            day: day.get_untracked().parse().unwrap_or(0),
            start: start.get_untracked(),
            end: end.get_untracked(),
            room: room.get_untracked(),
            teacher: teacher.get_untracked(),
        };
        match s.add_class(lesson) {
            Ok(()) => {
                c.state.set(s);
                clear();
            }
            Err(k) => err.set(Some(k)),
        }
    };
    let form = view! {
        <section class="card" id="class-form">
            <h2>{move || c.t(if editing.get().is_some() { "tt.edit" } else { "tt.add" })}</h2>
            <form on:submit=save>
                <div class="form-grid">
                    {move || text_input(c.t("md.course"), course, "text", String::new())}
                    {move || select_field(c.t("tt.day"), day, (0..7).map(|d| (d.to_string(), day_name(c, d))).collect())}
                    {move || text_input(c.t("tt.start"), start, "time", String::new())}
                    {move || text_input(c.t("tt.end"), end, "time", String::new())}
                    {move || text_input(c.t("tt.room"), room, "text", c.t("td.optional"))}
                    {move || text_input(c.t("tt.teacher"), teacher, "text", c.t("td.optional"))}
                </div>
                {move || err.get().map(|k| view! { <p class="err" role="alert">{c.t(k)}</p> })}
                <button type="submit" class="btn primary">{move || c.t(if editing.get().is_some() { "common.save" } else { "common.add" })}</button>
                {move || editing.get().is_some().then(|| view! { <button type="button" class="btn" on:click=move |_| clear()>{c.t("common.cancel")}</button> })}
            </form>
        </section>
    };
    let week = move || {
        let s = c.state.get();
        if s.classes.is_empty() {
            return view! { <section class="card"><div class="empty">{c.t("tt.empty")}</div></section> }.into_any();
        }
        let now = model::weekday(&today()) as u8;
        let days = (0..7u8)
            .filter_map(|d| {
                let list = s.classes_on(d);
                if list.is_empty() {
                    return None;
                }
                let rows = list
                    .into_iter()
                    .map(|x| {
                        let (id, rm, x2) = (x.id.clone(), x.id.clone(), x.clone());
                        let load = move |_| {
                            editing.set(Some(x2.id.clone()));
                            course.set(x2.course.clone());
                            day.set(x2.day.to_string());
                            start.set(x2.start.clone());
                            end.set(x2.end.clone());
                            room.set(x2.room.clone());
                            teacher.set(x2.teacher.clone());
                            err.set(None);
                            if let Some(f) = element("class-form") {
                                f.scroll_into_view();
                            }
                        };
                        view! {
                            <li>
                                <div class="d lesson-time"><b>{x.start.clone()}</b>{x.end.clone()}</div>
                                <span class="t"><strong>{x.course.clone()}</strong><span class="course">{lesson_place(x)}</span></span>
                                <button type="button" class="btn small quiet" on:click=load>{c.t("cal.edit")}</button>
                                {delete_ctl(c, confirm, id, x.course.clone(), move || c.change(|s| s.delete_class(&rm)))}
                            </li>
                        }
                    })
                    .collect_view();
                Some(view! {
                    <section class="card day" class:today=d == now>
                        <h2 class="day-name">{day_name(c, d)}</h2>
                        <ul class="agenda">{rows}</ul>
                    </section>
                })
            })
            .collect_view();
        view! { {days} }.into_any()
    };
    view! {
        {move || head(c.t("view.timetable.title"), c.t("view.timetable.sub"))}
        {week}
        {form}
    }
}

fn lesson_place(x: &Class) -> String {
    [x.room.as_str(), x.teacher.as_str()].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Today's lessons for the Overview; nothing when there are none.
pub fn today_lessons(c: Ctx) -> Option<impl IntoView> {
    let d = model::weekday(&today()) as u8;
    let rows: Vec<_> = c.state.with(|s| {
        s.classes_on(d)
            .into_iter()
            .map(|x| {
                view! {
                    <li>
                        <div class="d lesson-time"><b>{x.start.clone()}</b>{x.end.clone()}</div>
                        <span class="t"><strong>{x.course.clone()}</strong><span class="course">{lesson_place(x)}</span></span>
                    </li>
                }
            })
            .collect()
    });
    (!rows.is_empty()).then(|| {
        view! {
            <section class="card">
                <div class="panel-h">
                    <h2>{c.t("tt.today")}</h2>
                    <button type="button" class="btn small quiet" on:click=move |_| c.page.set(crate::screens::Page::Timetable)>{c.t("ov.manage")}</button>
                </div>
                <ul class="agenda">{rows}</ul>
            </section>
        }
    })
}

// ---------- focus timer ----------

fn local_day(ms: f64) -> String {
    let d = js_sys::Date::new(&JsValue::from_f64(ms));
    format!("{:04}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date())
}

fn end_alarm(c: Ctx, t: &Timer) {
    let alarm = t.running().then(|| (t.ends, c.t_now(if t.rest { "fc.breakOver" } else { "fc.workOver" })));
    spawn_local(reminders::focus_alarm(alarm));
    crate::blocker::apply(c, t);
}

/// Runs for as long as the app does, whichever screen is shown: saves the timer and records finished work.
pub fn run_focus(c: Ctx) {
    Effect::new(move |_| {
        let t = c.timer.get();
        if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
            let _ = s.set_item(focus::KEY, &serde_json::to_string(&t).unwrap_or_default());
        }
    });
    let step = move || {
        if !c.timer.with_untracked(Timer::running) {
            return;
        }
        let now = js_sys::Date::now();
        let mut t = c.timer.get_untracked();
        match t.finish(now) {
            Some((ended, minutes)) => {
                if minutes > 0 {
                    let course = t.course.clone();
                    c.change(|s| s.add_session(new_id(), &local_day(ended), &course, minutes));
                }
                c.timer.set(t);
            }
            None => c.now.set(now),
        }
    };
    set_interval(step, Duration::from_millis(500));
    // the computer program forgets its alarm when it is closed
    let t = c.timer.get_untracked();
    if t.running() && t.ends > js_sys::Date::now() {
        set_timeout(move || end_alarm(c, &t), Duration::from_millis(800));
    }
}

pub fn focus_page(c: Ctx) -> impl IntoView {
    let full = move || {
        let p = c.prefs.get();
        if c.timer.with(|t| t.rest) { p.rest } else { p.focus }
    };
    let left = move || {
        c.now.track();
        let n = full();
        c.timer.with(|t| t.remaining(js_sys::Date::now(), n))
    };
    let change = move |f: fn(&mut Timer, f64, u32)| {
        let n = untrack(full);
        let mut t = c.timer.get_untracked();
        f(&mut t, js_sys::Date::now(), n);
        end_alarm(c, &t);
        c.timer.set(t);
    };
    let buttons = move || {
        let (running, paused, rest) = c.timer.with(|t| (t.running(), t.left > 0, t.rest));
        let main = if running {
            view! { <button type="button" class="btn primary big" on:click=move |_| change(|t, now, _| t.pause(now))>{c.t("fc.pause")}</button> }.into_any()
        } else {
            let k = if paused { "fc.resume" } else if rest { "fc.startBreak" } else { "fc.start" };
            view! { <button type="button" class="btn primary big" on:click=move |_| change(|t, now, n| t.start(now, n))>{c.t(k)}</button> }.into_any()
        };
        view! {
            {main}
            {(running || paused).then(|| view! { <button type="button" class="btn" on:click=move |_| change(|t, _, _| t.reset())>{c.t("fc.reset")}</button> })}
            {rest.then(|| view! { <button type="button" class="btn" on:click=move |_| change(|t, _, _| t.skip_break())>{c.t("fc.skip")}</button> })}
        }
    };
    let part = move || {
        let n = full();
        let total = c.timer.with(|t| if t.running() || t.left > 0 { t.minutes } else { n }).max(1) * 60;
        format!("width:{}%", 100.0 - (f64::from(left()) * 100.0 / f64::from(total)).min(100.0))
    };
    let number = move |label: &'static str, max: u32, get: fn(&crate::prefs::Prefs) -> u32, set: fn(&mut crate::prefs::Prefs, u32)| {
        view! {
            <label class="field">
                <span>{move || c.t(label)}</span>
                <input type="number" min="1" max=max.to_string() prop:value=move || c.prefs.with(|p| get(p).to_string())
                    on:change=move |e| {
                        if let Ok(n) = event_target_value(&e).parse::<u32>() {
                            c.prefs.update(|p| set(p, n.clamp(1, max)));
                        }
                    } />
            </label>
        }
    };
    let week = move || {
        let td = today();
        let monday = model::add_days(&td, -i64::from(model::weekday(&td)));
        let list = c.state.with(|s| s.focus_between(&monday, &model::add_days(&monday, 6)));
        if list.is_empty() {
            return view! { <div class="empty">{c.t("fc.none")}</div> }.into_any();
        }
        let total: u32 = list.iter().map(|x| x.1).sum();
        let top = list[0].1.max(1);
        let rows = list
            .into_iter()
            .map(|(course, n)| {
                let name = if course.is_empty() { c.t("ov.noCourse") } else { course };
                view! {
                    <div class="focus-row">
                        <span>{name}</span>
                        <div class="bar"><i style=format!("width:{}%", n * 100 / top)></i></div>
                        <span class="score">{c.tv("fc.minutes", &[("n", &n.to_string())])}</span>
                    </div>
                }
            })
            .collect_view();
        view! { {rows} <p class="muted">{c.tv("fc.total", &[("n", &total.to_string())])}</p> }.into_any()
    };
    let courses = move || c.state.with(|s| s.courses()).into_iter().map(|x| view! { <option value=x></option> }).collect_view();
    view! {
        {move || head(c.t("view.focus.title"), c.t("view.focus.sub"))}
        <section class="card focus-face">
            <p class="muted">{move || c.t(if c.timer.with(|t| t.rest) { "fc.break" } else { "fc.work" })}</p>
            <div class="clock" role="timer">{move || focus::clock(left())}</div>
            <div class="bar" aria-hidden="true"><i style=part></i></div>
            <div class="focus-btns">{buttons}</div>
        </section>
        {crate::blocker::card(c)}
        <section class="card">
            <div class="form-grid">
                <label class="field">
                    <span>{move || c.t("md.course")}</span>
                    <input list="focus-courses" maxlength="60" prop:value=move || c.timer.with(|t| t.course.clone())
                        on:input=move |e| c.timer.update(|t| t.course = event_target_value(&e)) />
                    <datalist id="focus-courses">{courses}</datalist>
                </label>
                {number("fc.workLen", 180, |p| p.focus, |p, n| p.focus = n)}
                {number("fc.breakLen", 60, |p| p.rest, |p, n| p.rest = n)}
            </div>
        </section>
        <section class="card">
            <h2>{move || c.t("fc.week")}</h2>
            {week}
        </section>
    }
}

// ---------- search ----------

pub fn search(c: Ctx) -> impl IntoView {
    let q = RwSignal::new(String::new());
    let results = move || {
        let words = q.get();
        if words.trim().is_empty() {
            return view! { <p class="muted">{c.t("sr.hint")}</p> }.into_any();
        }
        let hits = c.state.with(|s| s.search(&words));
        if hits.is_empty() {
            return view! { <div class="empty">{c.t("sr.none")}</div> }.into_any();
        }
        let rows = hits
            .into_iter()
            .map(|h| {
                let date = if h.date.is_empty() { String::new() } else { c.fmt(&h.date, &[("day", "numeric"), ("month", "short"), ("year", "numeric")]) };
                let sub = [h.course.clone(), date].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                let tag = match h.kind.as_str() {
                    "class" => view! { <span class="pill">{c.t("sr.class")}</span> }.into_any(),
                    "link" => view! { <span class="pill">{c.t("sr.link")}</span> }.into_any(),
                    k => pill(c, k, "").into_any(),
                };
                let inner = view! { <strong>{h.title.clone()}</strong><span class="course">{tag}" "{sub}</span> };
                let row = match h.kind.as_str() {
                    "link" => view! { <a class="bare t" href=h.course.clone() target="_blank" rel="noopener noreferrer">{inner}</a> }.into_any(),
                    "class" => view! { <button type="button" class="bare t" on:click=move |_| c.page.set(crate::screens::Page::Timetable)>{inner}</button> }.into_any(),
                    _ => {
                        let date = h.date.clone();
                        view! { <button type="button" class="bare t" on:click=move |_| c.open_date(&date)>{inner}</button> }.into_any()
                    }
                };
                view! { <li>{row}</li> }
            })
            .collect_view();
        view! { <ul class="agenda">{rows}</ul> }.into_any()
    };
    view! {
        {move || head(c.t("view.search.title"), c.t("view.search.sub"))}
        <section class="card">
            <input type="search" class="search-in" maxlength="100" autofocus aria-label=move || c.t("nav.search") placeholder=move || c.t("sr.placeholder")
                on:input=move |e| q.set(event_target_value(&e)) />
            {results}
        </section>
    }
}
