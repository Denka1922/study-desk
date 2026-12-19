//! The planner screens (stage 2): Overview, Calendar, To-Do and Grades. They only show `model::State` and call its
//! methods; every rule (checks, sorting, counting) lives in model.rs where it is tested.

use crate::app::seg;
use crate::i18n;
use crate::model::{self, diff_days, month_cells, parts, shift_month, NewItem, State};
use crate::prefs::Prefs;
use leptos::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Calendar,
    Todo,
    Grades,
    Settings,
}

impl Page {
    pub const ALL: [Page; 5] = [Page::Overview, Page::Calendar, Page::Todo, Page::Grades, Page::Settings];
    pub fn key(self) -> &'static str {
        match self {
            Page::Overview => "nav.overview",
            Page::Calendar => "nav.calendar",
            Page::Todo => "nav.todo",
            Page::Grades => "nav.grades",
            Page::Settings => "nav.settings",
        }
    }
}

/// What every screen shares. All fields are signals, so it is `Copy`.
#[derive(Clone, Copy)]
pub struct Ctx {
    pub lang: RwSignal<String>,
    pub state: RwSignal<State>,
    pub prefs: RwSignal<Prefs>,
    pub page: RwSignal<Page>,
    /// the day picked in the calendar
    pub sel: RwSignal<String>,
    /// the month shown in the calendar
    pub month: RwSignal<(i64, u32)>,
}

// ---------- the browser's clock and number/date formatting ----------

pub fn today() -> String {
    let d = js_sys::Date::new_0();
    format!("{:04}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date())
}

fn hour() -> u32 {
    js_sys::Date::new_0().get_hours()
}

pub fn new_id() -> String {
    format!("x{:x}{:x}", js_sys::Date::now() as u64, (js_sys::Math::random() * 1e9) as u64)
}

/// A date in the language's own form, e.g. [("month","long"),("year","numeric")].
fn fmt(lang: &str, date: &str, opts: &[(&str, &str)]) -> String {
    let Some((y, m, d)) = parts(date) else { return date.to_string() };
    let dt = js_sys::Date::new_with_year_month_day(y as u32, m as i32 - 1, d as i32);
    let o = js_sys::Object::new();
    for (k, v) in opts {
        let _ = js_sys::Reflect::set(&o, &(*k).into(), &(*v).into());
    }
    dt.to_locale_date_string(lang, &o).into()
}

const LONG: [(&str, &str); 4] = [("weekday", "long"), ("day", "numeric"), ("month", "long"), ("year", "numeric")];

impl Ctx {
    fn t(self, k: &str) -> String {
        i18n::t(&self.lang.get(), k, &[])
    }
    fn tv(self, k: &str, v: &[(&str, &str)]) -> String {
        i18n::t(&self.lang.get(), k, v)
    }
    fn tp(self, base: &str, n: u64) -> String {
        i18n::tp(&self.lang.get(), base, n, &[])
    }
    fn fmt(self, date: &str, o: &[(&str, &str)]) -> String {
        fmt(&self.lang.get(), date, o)
    }
    /// "Today", "Tomorrow", "in 3 days", "2 days ago"
    fn rel(self, today: &str, date: &str) -> String {
        match diff_days(date, today) {
            0 => self.t("rel.today"),
            1 => self.t("rel.tomorrow"),
            -1 => self.t("rel.yesterday"),
            n if n > 1 => self.tp("rel.in", n as u64),
            n => self.tp("rel.ago", n.unsigned_abs()),
        }
    }
    fn open_date(self, date: &str) {
        if let Some((y, m, _)) = parts(date) {
            self.month.set((y, m));
        }
        self.sel.set(date.to_string());
        self.page.set(Page::Calendar);
    }
    fn change(self, f: impl FnOnce(&mut State)) {
        self.state.update(f);
    }
}

// ---------- small pieces ----------

fn head(title: String, sub: String) -> impl IntoView {
    view! {
        <header class="view-head">
            <h1>{title}</h1>
            <p class="muted">{sub}</p>
        </header>
    }
}

fn stat(k: String, v: String, n: String) -> impl IntoView {
    view! {
        <div class="stat">
            <div class="k">{k}</div>
            <div class="v">{v}</div>
            <div class="n">{n}</div>
        </div>
    }
}

fn pill(c: Ctx, kind: &str) -> impl IntoView {
    let (cls, label) = (format!("pill k-{kind}"), c.t(&format!("type.{kind}")));
    view! { <span class=cls>{label}</span> }
}

fn bubble(c: Ctx, id: String, title: String, done: bool) -> impl IntoView {
    let label = c.tv(if done { "td.markPending" } else { "td.markDone" }, &[("name", &title)]);
    view! {
        <button
            type="button"
            class="bubble"
            aria-pressed=if done { "true" } else { "false" }
            aria-label=label
            on:click=move |_| c.change(|s| s.toggle_task(&id))
        ></button>
    }
}

/// "Delete" that asks once ("Delete? Yes / No") before it removes the item.
fn delete_ctl(c: Ctx, confirm: RwSignal<Option<String>>, id: String, is_task: bool, name: String) -> impl IntoView {
    let (id2, id3) = (id.clone(), id.clone());
    move || {
        let (id, id2, id3) = (id.clone(), id2.clone(), id3.clone());
        if confirm.get().as_deref() == Some(id.as_str()) {
            view! {
                <span class="ask">
                    {c.t("td.deleteQ")}
                    <button type="button" class="btn small danger" on:click=move |_| {
                        c.change(|s| if is_task { s.delete_task(&id2) } else { s.delete_event(&id2) });
                        confirm.set(None);
                    }>{c.t("td.yes")}</button>
                    <button type="button" class="btn small" on:click=move |_| confirm.set(None)>{c.t("td.no")}</button>
                </span>
            }
            .into_any()
        } else {
            let label = c.tv("td.deleteAria", &[("name", &name)]);
            view! {
                <button type="button" class="btn small quiet" aria-label=label on:click=move |_| confirm.set(Some(id3.clone()))>
                    {c.t("td.delete")}
                </button>
            }
            .into_any()
        }
    }
}

fn text_input(label: String, value: RwSignal<String>, ty: &'static str, placeholder: String) -> impl IntoView {
    view! {
        <label class="field">
            <span>{label}</span>
            <input type=ty placeholder=placeholder prop:value=move || value.get() on:input=move |e| value.set(event_target_value(&e)) />
        </label>
    }
}

/// The add form. `fixed` pins the kind (Grades only adds exams); otherwise the person picks it.
fn item_form(c: Ctx, fixed: Option<&'static str>) -> impl IntoView {
    let kind = RwSignal::new(fixed.unwrap_or("exam").to_string());
    let (title, course, date, end, time, score, max) = (
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
        RwSignal::new(c.sel.get_untracked()),
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
    );
    let err: RwSignal<Option<&'static str>> = RwSignal::new(None);
    // picking another day in the calendar fills the date in
    Effect::new(move |_| date.set(c.sel.get()));
    let submit = move |_| {
        let n = NewItem {
            kind: kind.get_untracked(),
            title: title.get_untracked(),
            course: course.get_untracked(),
            date: date.get_untracked(),
            end_date: end.get_untracked(),
            time: time.get_untracked(),
            score: score.get_untracked(),
            max: max.get_untracked(),
        };
        let mut s = c.state.get_untracked();
        match s.add_item(new_id(), &n) {
            Ok(()) => {
                c.state.set(s);
                for f in [title, end, time, score, max] {
                    f.set(String::new());
                }
                err.set(None);
            }
            Err(k) => err.set(Some(k)),
        }
    };
    let kinds = move || {
        fixed.is_none().then(|| {
            let opts = model::KINDS.iter().map(|k| (k.to_string(), c.t(&format!("type.{k}")))).collect();
            seg(opts, move || kind.get(), move |v| kind.set(v))
        })
    };
    view! {
        <section class="card">
            <h2>{move || c.t(if fixed == Some("exam") { "gr.addExam" } else { "cal.addItem" })}</h2>
            {kinds}
            <div class="form-grid">
                {move || text_input(c.t("md.title"), title, "text", String::new())}
                {move || text_input(c.t("md.course"), course, "text", String::new())}
                {move || text_input(c.t(if kind.get() == "assignment" { "md.dueDate" } else { "md.date" }), date, "date", String::new())}
                {move || (kind.get() == "project").then(|| text_input(c.t("md.endDate"), end, "date", String::new()))}
                {move || (kind.get() != "assignment").then(|| text_input(c.t("md.time"), time, "time", String::new()))}
                {move || (kind.get() == "exam").then(|| view! {
                    {text_input(c.t("md.score"), score, "text", c.t("md.scorePh"))}
                    {text_input(c.t("md.outOf"), max, "text", "100".to_string())}
                })}
            </div>
            {move || err.get().map(|k| view! { <p class="err" role="alert">{c.t(k)}</p> })}
            <button type="button" class="btn primary" on:click=submit>{move || c.t("common.add")}</button>
        </section>
    }
}

// ---------- Overview ----------

pub fn overview(c: Ctx) -> impl IntoView {
    move || {
        let (s, p, td) = (c.state.get(), c.prefs.get(), today());
        let hr = hour();
        let greet = c.t(match hr {
            0..=4 => "ov.greet.night",
            5..=11 => "ov.greet.morning",
            12..=17 => "ov.greet.afternoon",
            _ => "ov.greet.evening",
        });
        let pend = s.pending_tasks();
        let late = pend.iter().filter(|t| t.due < td).count();
        let week_end = model::add_days(&td, 7);
        let week = pend.iter().filter(|t| t.due >= td && t.due <= week_end).count();
        let next = s.events.iter().filter(|e| e.kind == "exam" && e.date >= td).min_by(|a, b| a.date.cmp(&b.date));
        let graded = s.graded();
        let avg = State::average(&graded);
        let none = c.t("ov.none");

        let stats = view! {
            <div class="glance">
                {stat(c.t("ov.pending"), pend.len().to_string(), if late > 0 { c.tv("ov.overdue", &[("n", &late.to_string())]) } else { c.t("ov.nothingOverdue") })}
                {stat(c.t("ov.due7"), week.to_string(), c.t("ov.assignments"))}
                {stat(c.t("ov.nextExam"), next.map_or(none, |e| c.rel(&td, &e.date)), next.map_or(c.t("ov.noExams"), |e| e.title.clone()))}
                {stat(c.t("ov.avgGrade"), avg.map_or(c.t("ov.noScores"), |a| format!("{a}%")), c.tp("ov.graded", graded.len() as u64))}
            </div>
        };

        let range = i64::from(p.range);
        let up: Vec<_> = s.upcoming(&td, range - 1).into_iter().take(if p.range > 14 { 12 } else { 8 }).collect();
        let agenda = if up.is_empty() {
            view! { <div class="empty">{c.t("ov.nothingScheduled")}</div> }.into_any()
        } else {
            let rows = up
                .into_iter()
                .map(|(date, it)| {
                    let d = date.clone();
                    let day = parts(&date).map_or(0, |x| x.2);
                    let sub = [it.course.clone(), it.time.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                    view! {
                        <li>
                            <div class="d"><b>{day}</b>{c.fmt(&date, &[("month", "short")])}</div>
                            <button type="button" class="bare t" on:click=move |_| c.open_date(&d)>
                                <strong>{it.title.clone()}</strong>
                                <span class="course">{pill(c, &it.kind)}" "{sub}</span>
                            </button>
                            <span class=rel_class(&td, &date, false)>{c.rel(&td, &date)}</span>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="agenda">{rows}</ul> }.into_any()
        };

        let pending = if pend.is_empty() {
            view! { <div class="empty">{c.t("ov.allDone")}</div> }.into_any()
        } else {
            let rows = pend
                .iter()
                .take(6)
                .map(|t| {
                    let course = if t.course.is_empty() { c.t("ov.noCourse") } else { t.course.clone() };
                    view! {
                        <li>
                            <div class="d">{bubble(c, t.id.clone(), t.title.clone(), false)}</div>
                            <span class="t"><strong>{t.title.clone()}</strong><span class="course">{course}</span></span>
                            <span class=rel_class(&td, &t.due, false)>{c.rel(&td, &t.due)}</span>
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="agenda">{rows}</ul> }.into_any()
        };

        let links = if s.links.is_empty() {
            view! { <p class="empty">{c.t("ov.noShortcuts")}</p> }.into_any()
        } else {
            let tiles = s
                .links
                .iter()
                .take(6)
                .map(|l| {
                    let letter = l.name.chars().find(|ch| ch.is_alphanumeric()).map_or('?', |ch| ch.to_ascii_uppercase());
                    view! {
                        <a class="lk" href=l.url.clone() target="_blank" rel="noopener noreferrer">
                            <span class="tile">{letter.to_string()}</span>
                            <span class="tx"><strong>{l.name.clone()}</strong></span>
                        </a>
                    }
                })
                .collect_view();
            view! { <div class="links">{tiles}</div> }.into_any()
        };

        view! {
            <header class="view-head">
                <h1>{greet}</h1>
                <p class="muted">{c.fmt(&td, &LONG)}</p>
                <button type="button" class="btn primary" on:click=move |_| c.page.set(Page::Calendar)>{c.t("ov.add")}</button>
            </header>
            {stats}
            <div class="two">
                <section class="card">
                    <h2>{c.tp("ov.coming", p.range.into())}</h2>
                    {agenda}
                </section>
                <section class="card">
                    <h2>{c.t("ov.pendingAssign")}</h2>
                    {pending}
                </section>
            </div>
            <section class="card">
                <h2>{c.t("nav.shortcuts")}</h2>
                {links}
            </section>
        }
    }
}

/// "late" (before today), "hot" (today or within 2 days), else plain; done items are plain.
fn rel_class(today: &str, date: &str, done: bool) -> String {
    let n = diff_days(date, today);
    let k = if done { "" } else if n < 0 { " late" } else if n <= 2 { " hot" } else { "" };
    format!("rel{k}")
}

// ---------- To-Do ----------

pub fn todo(c: Ctx) -> impl IntoView {
    let filter = RwSignal::new(0u8); // 0 all, 1 pending, 2 done
    let confirm: RwSignal<Option<String>> = RwSignal::new(None);
    let (title, course, due) = (RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(today()));
    let err: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let add = move |_| {
        let n = NewItem { kind: "assignment".into(), title: title.get_untracked(), course: course.get_untracked(), date: due.get_untracked(), ..NewItem::default() };
        let mut s = c.state.get_untracked();
        match s.add_item(new_id(), &n) {
            Ok(()) => {
                c.state.set(s);
                title.set(String::new());
                err.set(None);
            }
            Err(k) => err.set(Some(k)),
        }
    };
    let tabs = move || {
        let s = c.state.get();
        let done = s.tasks.iter().filter(|t| t.done).count();
        let opts = vec![
            (0u8, format!("{} ({})", c.t("td.all"), s.tasks.len())),
            (1, format!("{} ({})", c.t("td.pending"), s.tasks.len() - done)),
            (2, format!("{} ({})", c.t("common.done"), done)),
        ];
        seg(opts, move || filter.get(), move |v| filter.set(v))
    };
    let list = move || {
        let (s, td, f) = (c.state.get(), today(), filter.get());
        let mut tasks: Vec<_> = s.tasks.iter().filter(|t| f == 0 || (f == 1) != t.done).cloned().collect();
        tasks.sort_by(|a, b| a.done.cmp(&b.done).then_with(|| a.due.cmp(&b.due)).then_with(|| a.title.cmp(&b.title)));
        if tasks.is_empty() {
            let k = match (s.tasks.is_empty(), f) {
                (true, _) => "td.emptyAll",
                (false, 2) => "td.emptyDone",
                _ => "td.emptyPending",
            };
            return view! { <div class="empty">{c.t(k)}</div> }.into_any();
        }
        let rows = tasks
            .into_iter()
            .map(|t| {
                let late = !t.done && t.due < td;
                let when = if late { c.tp("due.overdue", diff_days(&td, &t.due) as u64) } else { c.rel(&td, &t.due) };
                let course = if t.course.is_empty() { c.t("ov.noCourse") } else { t.course.clone() };
                view! {
                    <li class:done=t.done>
                        <div class="d">{bubble(c, t.id.clone(), t.title.clone(), t.done)}</div>
                        <span class="t"><strong>{t.title.clone()}</strong><span class="course">{course}</span></span>
                        <span class=rel_class(&td, &t.due, t.done)>{when}</span>
                        {delete_ctl(c, confirm, t.id.clone(), true, t.title.clone())}
                    </li>
                }
            })
            .collect_view();
        view! { <ul class="agenda">{rows}</ul> }.into_any()
    };
    view! {
        {move || head(c.t("view.todo.title"), c.t("view.todo.sub"))}
        <section class="card">
            <h2>{move || c.t("td.newAssign")}</h2>
            <div class="form-grid">
                {move || text_input(c.t("md.title"), title, "text", c.t("td.titlePh"))}
                {move || text_input(c.t("td.course"), course, "text", c.t("td.optional"))}
                {move || text_input(c.t("td.due"), due, "date", String::new())}
            </div>
            {move || err.get().map(|k| view! { <p class="err" role="alert">{c.t(k)}</p> })}
            <button type="button" class="btn primary" on:click=add>{move || c.t("common.add")}</button>
        </section>
        <section class="card">
            {tabs}
            {list}
        </section>
    }
}

// ---------- Calendar ----------

pub fn calendar(c: Ctx) -> impl IntoView {
    let confirm: RwSignal<Option<String>> = RwSignal::new(None);
    let grid = move || {
        let (s, (y, m), td, sel) = (c.state.get(), c.month.get(), today(), c.sel.get());
        let days = (0..7).map(|i| view! { <div class="wd">{c.fmt(&model::add_days("2024-01-01", i), &[("weekday", "short")])}</div> }).collect_view();
        let cells = month_cells(y, m)
            .into_iter()
            .map(|cell| match cell {
                None => view! { <div class="cell off"></div> }.into_any(),
                Some(date) => {
                    let items = s.items_on(&date);
                    let more = items.len().saturating_sub(2);
                    let shown = items
                        .iter()
                        .take(2)
                        .map(|it| view! { <span class=format!("chip k-{}", it.kind) class:done=it.done>{it.title.clone()}</span> })
                        .collect_view();
                    let day = parts(&date).map_or(0, |x| x.2);
                    let d = date.clone();
                    view! {
                        <button type="button" class="cell" class:today=date == td class:sel=date == sel on:click=move |_| c.sel.set(d.clone())>
                            <b>{day}</b>
                            {shown}
                            {(more > 0).then(|| view! { <small class="muted">{c.tv("cal.more", &[("n", &more.to_string())])}</small> })}
                        </button>
                    }
                    .into_any()
                }
            })
            .collect_view();
        view! { <div class="cal-grid">{days}{cells}</div> }
    };
    let title = move || {
        let (y, m) = c.month.get();
        c.fmt(&format!("{y:04}-{m:02}-01"), &[("month", "long"), ("year", "numeric")])
    };
    let day_panel = move || {
        let (s, sel, td) = (c.state.get(), c.sel.get(), today());
        let items = s.items_on(&sel);
        let body = if items.is_empty() {
            view! { <div class="empty">{c.t("cal.nothing")}</div> }.into_any()
        } else {
            let rows = items
                .into_iter()
                .map(|it| {
                    let sub = [it.course.clone(), it.time.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                    view! {
                        <li class:done=it.done>
                            <div class="d">{if it.is_task { bubble(c, it.id.clone(), it.title.clone(), it.done).into_any() } else { ().into_any() }}</div>
                            <span class="t"><strong>{it.title.clone()}</strong><span class="course">{pill(c, &it.kind)}" "{sub}</span></span>
                            {delete_ctl(c, confirm, it.id.clone(), it.is_task, it.title.clone())}
                        </li>
                    }
                })
                .collect_view();
            view! { <ul class="agenda">{rows}</ul> }.into_any()
        };
        let sub = c.rel(&td, &sel);
        view! {
            <section class="card">
                <h2>{c.fmt(&sel, &LONG)}</h2>
                <p class="muted">{sub}</p>
                {body}
            </section>
        }
    };
    let go = move |by: i64| c.month.update(|(y, m)| (*y, *m) = shift_month(*y, *m, by));
    let to_today = move |_| {
        let td = today();
        c.open_date(&td);
    };
    view! {
        {move || head(c.t("view.calendar.title"), c.t("view.calendar.sub"))}
        <section class="card">
            <div class="cal-bar">
                <button type="button" class="btn small" aria-label=move || c.t("cal.prev") on:click=move |_| go(-1)>"‹"</button>
                <h2>{title}</h2>
                <button type="button" class="btn small" aria-label=move || c.t("cal.next") on:click=move |_| go(1)>"›"</button>
                <button type="button" class="btn small" on:click=to_today>{move || c.t("cal.today")}</button>
            </div>
            {grid}
        </section>
        {day_panel}
        {item_form(c, None)}
    }
}

// ---------- Grades ----------

pub fn grades(c: Ctx) -> impl IntoView {
    let body = move || {
        let (s, td) = (c.state.get(), today());
        let exams: Vec<_> = s.events.iter().filter(|e| e.kind == "exam").collect();
        let graded = s.graded();
        let avg = State::average(&graded);
        let best = graded.iter().copied().fold(None::<&model::Event>, |b, e| match b {
            Some(x) if x.score.unwrap_or(0.0) / x.max >= e.score.unwrap_or(0.0) / e.max => Some(x),
            _ => Some(e),
        });
        let missing = exams.iter().filter(|e| e.date <= td && e.score.is_none()).count();
        let stats = view! {
            <div class="glance">
                {stat(c.t("gr.overall"), avg.map_or(c.t("ov.noScores"), |a| format!("{a}%")), c.tp("ov.graded", graded.len() as u64))}
                {stat(
                    c.t("gr.best"),
                    best.map_or(c.t("ov.none"), |e| format!("{}%", model::pct(e.score.unwrap_or(0.0), e.max))),
                    best.map_or(c.t("gr.addToSee"), |e| e.title.clone()),
                )}
                {stat(c.t("gr.toAdd"), missing.to_string(), c.t("gr.pastNoScore"))}
            </div>
        };
        if exams.is_empty() {
            return view! { {stats} <section class="card"><div class="empty">{c.t("gr.noExams")}</div></section> }.into_any();
        }
        let no_course = c.t("ov.noCourse");
        let mut names: Vec<String> = vec![];
        for e in &exams {
            let k = if e.course.is_empty() { no_course.clone() } else { e.course.clone() };
            if !names.contains(&k) {
                names.push(k);
            }
        }
        names.sort();
        let panels = names
            .into_iter()
            .map(|name| {
                let mut list: Vec<_> = exams.iter().filter(|e| (if e.course.is_empty() { &no_course } else { &e.course }) == &name).copied().collect();
                list.sort_by(|a, b| b.date.cmp(&a.date));
                let ca = State::average(&list.iter().copied().filter(|e| e.score.is_some() && e.max > 0.0).collect::<Vec<_>>());
                let avg_text = ca.map_or(c.t("ov.noScores"), |a| format!("{a}%"));
                let rows = list.into_iter().map(|e| grade_row(c, e, &td)).collect_view();
                view! {
                    <section class="card">
                        <div class="panel-h"><h2>{name}</h2><span class="avg">{avg_text}</span></div>
                        {rows}
                    </section>
                }
            })
            .collect_view();
        view! { {stats} {panels} }.into_any()
    };
    view! {
        {move || head(c.t("view.grades.title"), c.t("view.grades.sub"))}
        {body}
        {item_form(c, Some("exam"))}
    }
}

fn grade_row(c: Ctx, e: &model::Event, td: &str) -> impl IntoView {
    let has = e.score.is_some() && e.max > 0.0;
    let p = e.score.map_or(0.0, |s| model::pct(s, e.max));
    let when = if e.date.as_str() > td { c.rel(td, &e.date) } else { c.t("gr.taken") };
    let score_text = if has { format!("{}/{} · {p}%", e.score.unwrap_or(0.0), e.max) } else { c.t("gr.noScore") };
    let aria = if has { c.tv("gr.percentAria", &[("p", &p.to_string())]) } else { c.t("gr.noScoreYet") };
    let input = RwSignal::new(e.score.map(|s| s.to_string()).unwrap_or_default());
    let err: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let id = e.id.clone();
    let save = move |_| {
        let mut s = c.state.get_untracked();
        match s.set_score(&id, &input.get_untracked()) {
            Ok(()) => c.state.set(s),
            Err(k) => err.set(Some(k)),
        }
    };
    view! {
        <div class="g-row">
            <div class="t"><strong>{e.title.clone()}</strong><span class="course">{when}" · "{c.fmt(&e.date, &[("day", "numeric"), ("month", "short")])}</span></div>
            <div class="bar" role="img" aria-label=aria><i style=format!("width:{}%", p.min(100.0))></i></div>
            <div class="score">{score_text}</div>
            <input class="score-in" inputmode="decimal" aria-label=c.t("md.score") placeholder=c.t("md.scorePh") prop:value=move || input.get() on:input=move |ev| input.set(event_target_value(&ev)) />
            <button type="button" class="btn small" on:click=save>{c.t(if has { "cal.edit" } else { "gr.addScore" })}</button>
            {move || err.get().map(|k| view! { <p class="err" role="alert">{c.t(k)}</p> })}
        </div>
    }
}
