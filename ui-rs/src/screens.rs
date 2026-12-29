//! The planner screens: Overview, Calendar, To-Do, Grades and Shortcuts. They only show `model::State` and call its
//! methods; every rule (checks, sorting, counting) lives in model.rs where it is tested.

use crate::app::{seg, swatches};
use crate::extras;
use crate::i18n;
use crate::model::{self, diff_days, month_cells, parts, shift_month, Need, NewItem, State};
use crate::prefs::{Prefs, COLORS};
use leptos::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Calendar,
    Timetable,
    Todo,
    Grades,
    Focus,
    Search,
    Links,
    Tutor,
    Settings,
}

impl Page {
    pub const ALL: [Page; 10] = [Page::Overview, Page::Calendar, Page::Timetable, Page::Todo, Page::Grades, Page::Focus, Page::Search, Page::Links, Page::Tutor, Page::Settings];
    pub fn key(self) -> &'static str {
        match self {
            Page::Overview => "nav.overview",
            Page::Calendar => "nav.calendar",
            Page::Timetable => "nav.timetable",
            Page::Focus => "nav.focus",
            Page::Search => "nav.search",
            Page::Todo => "nav.todo",
            Page::Grades => "nav.grades",
            Page::Links => "nav.shortcuts",
            Page::Tutor => "nav.tutor",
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
    /// the id of the item being edited, if any
    pub edit: RwSignal<Option<String>>,
    /// the focus timer; it keeps running whichever screen is shown
    pub timer: RwSignal<crate::focus::Timer>,
    /// moves on while the timer runs, so that the clock is drawn again
    pub now: RwSignal<f64>,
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
fn date_text(lang: &str, date: &str, opts: &[(&str, &str)]) -> String {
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
    pub(crate) fn t(self, k: &str) -> String {
        i18n::t(&self.lang.get(), k, &[])
    }
    /// like `t`, for click handlers and timers, which must not follow the language
    pub(crate) fn t_now(self, k: &str) -> String {
        i18n::t(&self.lang.get_untracked(), k, &[])
    }
    pub(crate) fn tv(self, k: &str, v: &[(&str, &str)]) -> String {
        i18n::t(&self.lang.get(), k, v)
    }
    pub(crate) fn tp(self, base: &str, n: u64) -> String {
        i18n::tp(&self.lang.get(), base, n, &[])
    }
    pub(crate) fn fmt(self, date: &str, o: &[(&str, &str)]) -> String {
        date_text(&self.lang.get(), date, o)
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
    pub(crate) fn open_date(self, date: &str) {
        if let Some((y, m, _)) = parts(date) {
            self.month.set((y, m));
        }
        self.sel.set(date.to_string());
        self.page.set(Page::Calendar);
    }
    pub(crate) fn change(self, f: impl FnOnce(&mut State)) {
        self.state.update(f);
    }
}

// ---------- small pieces ----------

pub(crate) fn head(title: String, sub: String) -> impl IntoView {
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

/// The kind of an item, or its group's name and colour when it has a group.
pub(crate) fn pill(c: Ctx, kind: &str, group: &str) -> impl IntoView {
    let g = c.state.get().groups.into_iter().find(|g| g.id == group);
    match g {
        Some(g) => view! { <span class="pill" style=format!("--k:{}", g.color)>{g.name}</span> }.into_any(),
        None => {
            let (cls, label) = (format!("pill k-{kind}"), c.t(&format!("type.{kind}")));
            view! { <span class=cls>{label}</span> }.into_any()
        }
    }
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

fn edit_btn(c: Ctx, id: String) -> impl IntoView {
    view! {
        <button type="button" class="btn small quiet" on:click=move |_| c.edit.set(Some(id.clone()))>
            {c.t("cal.edit")}
        </button>
    }
}

/// "Delete" that asks once ("Delete? Yes / No") before it removes the item. `remove` does the removing.
pub(crate) fn delete_ctl(c: Ctx, confirm: RwSignal<Option<String>>, id: String, name: String, remove: impl Fn() + Clone + Send + Sync + 'static) -> impl IntoView {
    move || {
        let (id, remove, id2) = (id.clone(), remove.clone(), id.clone());
        if confirm.get().as_deref() == Some(id.as_str()) {
            view! {
                <span class="ask">
                    {c.t("td.deleteQ")}
                    <button type="button" class="btn small danger" on:click=move |_| {
                        remove();
                        confirm.set(None);
                    }>{c.t("td.yes")}</button>
                    <button type="button" class="btn small" on:click=move |_| confirm.set(None)>{c.t("td.no")}</button>
                </span>
            }
            .into_any()
        } else {
            let label = c.tv("td.deleteAria", &[("name", &name)]);
            view! {
                <button type="button" class="btn small quiet" aria-label=label on:click=move |_| confirm.set(Some(id2.clone()))>
                    {c.t("td.delete")}
                </button>
            }
            .into_any()
        }
    }
}

fn delete_item(c: Ctx, confirm: RwSignal<Option<String>>, id: String, is_task: bool, name: String) -> impl IntoView {
    let target = id.clone();
    delete_ctl(c, confirm, id, name, move || c.change(|s| if is_task { s.delete_task(&target) } else { s.delete_event(&target) }))
}

pub(crate) fn text_input(label: String, value: RwSignal<String>, ty: &'static str, placeholder: String) -> impl IntoView {
    view! {
        <label class="field">
            <span>{label}</span>
            <input type=ty placeholder=placeholder prop:value=move || value.get() on:input=move |e| value.set(event_target_value(&e)) />
        </label>
    }
}

pub(crate) fn select_field(label: String, value: RwSignal<String>, options: Vec<(String, String)>) -> impl IntoView {
    let opts = options
        .into_iter()
        .map(|(v, text)| {
            let mine = v.clone();
            view! { <option value=v prop:selected=move || value.get() == mine>{text}</option> }
        })
        .collect_view();
    view! {
        <label class="field">
            <span>{label}</span>
            <select on:change=move |e| value.set(event_target_value(&e))>{opts}</select>
        </label>
    }
}

/// The item form, for adding (`edit` false: clears itself after a save and follows the calendar's day) and for editing.
/// `fixed` pins the kind (Grades only adds exams). `on_submit` returns a translation key when it refuses.
fn form_card(
    c: Ctx,
    heading: &'static str,
    init: NewItem,
    fixed: Option<&'static str>,
    edit: bool,
    on_submit: impl Fn(NewItem) -> Result<(), &'static str> + 'static,
) -> impl IntoView {
    let kind = RwSignal::new(match (fixed, init.kind.is_empty()) {
        (Some(k), _) => k.to_string(),
        (None, true) => "exam".to_string(),
        (None, false) => init.kind.clone(),
    });
    let f = |v: &str| RwSignal::new(v.to_string());
    let (title, course, date, end, time, score, max, note, group) =
        (f(&init.title), f(&init.course), f(&init.date), f(&init.end_date), f(&init.time), f(&init.score), f(&init.max), f(&init.note), f(&init.group));
    let weight = f(&init.weight);
    if !edit {
        // picking another day in the calendar fills the date in
        Effect::new(move |_| date.set(c.sel.get()));
    }
    let err: RwSignal<Option<&'static str>> = RwSignal::new(None);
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
            note: note.get_untracked(),
            group: group.get_untracked(),
            weight: weight.get_untracked(),
        };
        match on_submit(n) {
            Ok(()) if !edit => {
                for s in [title, end, time, score, max, note, weight] {
                    s.set(String::new());
                }
                err.set(None);
            }
            Ok(()) => {}
            Err(k) => err.set(Some(k)),
        }
    };
    let kinds = move || {
        fixed.is_none().then(|| {
            let opts = model::KINDS.iter().map(|k| (k.to_string(), c.t(&format!("type.{k}")))).collect();
            seg(opts, move || kind.get(), move |v| kind.set(v))
        })
    };
    let groups = move || {
        (kind.get() != "assignment" && !c.state.get().groups.is_empty()).then(|| {
            let opts = [(String::new(), c.t("md.noGroup"))].into_iter().chain(c.state.get().groups.into_iter().map(|g| (g.id, g.name))).collect();
            select_field(c.t("md.group"), group, opts)
        })
    };
    view! {
        <section class="card" id=if edit { "edit-panel" } else { "" }>
            <h2>{move || c.t(heading)}</h2>
            {kinds}
            <div class="form-grid">
                {move || text_input(c.t("md.title"), title, "text", String::new())}
                {move || text_input(c.t("md.course"), course, "text", String::new())}
                {move || text_input(c.t(match kind.get().as_str() { "assignment" => "md.dueDate", "project" => "md.startDate", _ => "md.date" }), date, "date", String::new())}
                {move || (kind.get() == "project").then(|| text_input(c.t("md.endDate"), end, "date", String::new()))}
                {move || (kind.get() != "assignment").then(|| text_input(c.t("md.time"), time, "time", String::new()))}
                {move || (kind.get() == "exam").then(|| view! {
                    {text_input(c.t("md.score"), score, "text", c.t("md.scorePh"))}
                    {text_input(c.t("md.outOf"), max, "text", "100".to_string())}
                    {text_input(c.t("md.weight"), weight, "text", c.t("md.weightPh"))}
                })}
                {groups}
                {move || text_input(c.t("md.note"), note, "text", String::new())}
            </div>
            {move || err.get().map(|k| view! { <p class="err" role="alert">{c.t(k)}</p> })}
            <button type="button" class="btn primary" on:click=submit>{move || c.t(if edit { "common.save" } else { "common.add" })}</button>
            {edit.then(|| view! { <button type="button" class="btn" on:click=move |_| c.edit.set(None)>{move || c.t("common.cancel")}</button> })}
        </section>
    }
}

fn add_form(c: Ctx, fixed: Option<&'static str>) -> impl IntoView {
    let heading = if fixed == Some("exam") { "gr.addExam" } else { "cal.addItem" };
    form_card(c, heading, NewItem::default(), fixed, false, move |n| {
        let mut s = c.state.get_untracked();
        s.add_item(new_id(), &n)?;
        c.state.set(s);
        Ok(())
    })
}

/// The edit form of the item picked with an Edit button; nothing while none is picked.
fn edit_panel(c: Ctx) -> impl IntoView {
    move || {
        let id = c.edit.get()?;
        let s = c.state.get_untracked();
        let init = match (s.events.iter().find(|e| e.id == id), s.tasks.iter().find(|t| t.id == id)) {
            (Some(e), _) => NewItem::from_event(e),
            (_, Some(t)) => NewItem::from_task(t),
            _ => return None,
        };
        // the panel sits under the whole list: bring it to the screen once it is in the page
        request_animation_frame(|| {
            if let Some(f) = extras::element("edit-panel") {
                f.scroll_into_view();
            }
        });
        Some(form_card(c, "md.edit", init, None, true, move |n| {
            let mut s = c.state.get_untracked();
            s.update_item(&id, &n)?;
            c.state.set(s);
            c.edit.set(None);
            Ok(())
        }))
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
        let avg = s.overall();
        let none = c.t("ov.none");

        let samples = s.has_samples().then(|| {
            view! {
                <p class="note-bar">
                    {c.t("ch.sample")}" "
                    <button type="button" class="btn small" on:click=move |_| c.change(State::clear_samples)>{c.t("ch.removeSamples")}</button>
                </p>
            }
        });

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
                                <span class="course">{pill(c, &it.kind, &it.group)}" "{sub}</span>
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
            let tiles = s.links.iter().take(6).map(link_tile).collect_view();
            view! { <div class="links">{tiles}</div> }.into_any()
        };

        view! {
            <header class="view-head">
                <h1>{greet}</h1>
                <p class="muted">{c.fmt(&td, &LONG)}</p>
                <button type="button" class="btn primary" on:click=move |_| c.page.set(Page::Calendar)>{c.t("ov.add")}</button>
            </header>
            {samples}
            {stats}
            {extras::today_lessons(c)}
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
                <div class="panel-h">
                    <h2>{c.t("nav.shortcuts")}</h2>
                    <button type="button" class="btn small quiet" on:click=move |_| c.page.set(Page::Links)>{c.t("ov.manage")}</button>
                </div>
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

fn link_inner(l: &model::Link) -> impl IntoView {
    let letter = l.name.chars().find(|ch| ch.is_alphanumeric()).map_or('?', |ch| ch.to_uppercase().next().unwrap_or(ch));
    view! {
        <span class="tile" style=format!("--tc:hsl({} 48% 40%)", model::tile_hue(&l.name))>{letter.to_string()}</span>
        <span class="tx"><strong>{l.name.clone()}</strong><span>{model::host_of(&l.url)}</span></span>
    }
}

pub fn link_tile(l: &model::Link) -> impl IntoView {
    view! { <a class="lk" href=l.url.clone() target="_blank" rel="noopener noreferrer">{link_inner(l)}</a> }
}

// ---------- To-Do ----------

pub fn todo(c: Ctx) -> impl IntoView {
    let filter = RwSignal::new(0u8); // 0 all, 1 pending, 2 done
    let confirm: RwSignal<Option<String>> = RwSignal::new(None);
    let open: RwSignal<Option<String>> = RwSignal::new(None);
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
                    <li class="stepped" class:done=t.done>
                        <div class="d">{bubble(c, t.id.clone(), t.title.clone(), t.done)}</div>
                        <span class="t"><strong>{t.title.clone()}</strong><span class="course">{course}</span>{extras::steps_button(c, open, t.id.clone())}</span>
                        <span class=rel_class(&td, &t.due, t.done)>{when}</span>
                        {edit_btn(c, t.id.clone())}
                        {delete_item(c, confirm, t.id.clone(), true, t.title.clone())}
                        {extras::steps(c, open, t.id.clone())}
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
        {edit_panel(c)}
    }
}

// ---------- Calendar ----------

pub fn calendar(c: Ctx) -> impl IntoView {
    let confirm: RwSignal<Option<String>> = RwSignal::new(None);
    let open: RwSignal<Option<String>> = RwSignal::new(None);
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
                        .map(|it| {
                            let style = s.groups.iter().find(|g| g.id == it.group).map(|g| format!("--k:{}", g.color)).unwrap_or_default();
                            view! { <span class=format!("chip k-{}", it.kind) style=style class:done=it.done>{it.title.clone()}</span> }
                        })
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
                    let ev = s.events.iter().find(|e| e.id == it.id);
                    let score = ev.filter(|e| e.kind == "exam").and_then(|e| e.score.map(|x| format!("{x}/{}", e.max)));
                    let span = ev.filter(|_| it.span).map(|e| {
                        let short = [("day", "numeric"), ("month", "short")];
                        c.tv("cal.to", &[("a", &c.fmt(&e.date, &short)), ("b", &c.fmt(&e.end_date, &short))])
                    });
                    let sub = [Some(sub), score, span].into_iter().flatten().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                    let stepped = it.is_task || it.kind == "project" || !s.subs_of(&it.id).is_empty();
                    view! {
                        <li class="stepped" class:done=it.done>
                            <div class="d">{if it.is_task { bubble(c, it.id.clone(), it.title.clone(), it.done).into_any() } else { ().into_any() }}</div>
                            <span class="t"><strong>{it.title.clone()}</strong><span class="course">{pill(c, &it.kind, &it.group)}" "{sub}</span>{stepped.then(|| extras::steps_button(c, open, it.id.clone()))}</span>
                            {edit_btn(c, it.id.clone())}
                            {delete_item(c, confirm, it.id.clone(), it.is_task, it.title.clone())}
                            {extras::steps(c, open, it.id.clone())}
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
        {edit_panel(c)}
        {add_form(c, None)}
        {groups_card(c)}
    }
}

/// Own groups ("Birthdays", "Medicine") with a colour; an item can be put in one.
fn groups_card(c: Ctx) -> impl IntoView {
    let editing: RwSignal<Option<String>> = RwSignal::new(None);
    let confirm: RwSignal<Option<String>> = RwSignal::new(None);
    let (name, color) = (RwSignal::new(String::new()), RwSignal::new(COLORS[0].to_string()));
    let err: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let reset = move || {
        editing.set(None);
        name.set(String::new());
        color.set(COLORS[0].to_string());
        err.set(None);
    };
    let save = move |_| {
        let mut s = c.state.get_untracked();
        let r = match editing.get_untracked() {
            Some(id) => s.update_group(&id, &name.get_untracked(), &color.get_untracked()),
            None => s.add_group(new_id(), &name.get_untracked(), &color.get_untracked()),
        };
        match r {
            Ok(()) => {
                c.state.set(s);
                reset();
            }
            Err(k) => err.set(Some(k)),
        }
    };
    let list = move || {
        let s = c.state.get();
        let rows = s
            .groups
            .into_iter()
            .map(|g| {
                let (id, gname, gcolor) = (g.id.clone(), g.name.clone(), g.color.clone());
                let load = {
                    let (id, n, col) = (g.id.clone(), g.name.clone(), g.color.clone());
                    move |_| {
                        editing.set(Some(id.clone()));
                        name.set(n.clone());
                        color.set(col.clone());
                        err.set(None);
                    }
                };
                let target = id.clone();
                view! {
                    <li>
                        <span class="dot" style=format!("--k:{gcolor}")></span>
                        <span class="t"><strong>{gname.clone()}</strong></span>
                        <button type="button" class="btn small quiet" aria-label=c.tv("cal.editGroup", &[("name", &gname)]) on:click=load>{c.t("cal.edit")}</button>
                        {delete_ctl(c, confirm, id, gname, move || c.change(|s| s.delete_group(&target)))}
                    </li>
                }
            })
            .collect_view();
        view! { <ul class="agenda">{rows}</ul> }
    };
    view! {
        <section class="card">
            <h2>{move || c.t("cal.groups")}</h2>
            <p class="muted">{move || c.t("cal.groupHint")}</p>
            {list}
            <h3>{move || c.t(if editing.get().is_some() { "cal.editGroupTitle" } else { "cal.newGroup" })}</h3>
            <div class="form-grid">
                {move || text_input(c.t("cal.groupName"), name, "text", c.t("cal.groupPh"))}
                <div class="field">
                    <span>{move || c.t("cal.groupColor")}</span>
                    {swatches(COLORS.iter().map(|x| x.to_string()).collect(), move || color.get(), move |v| color.set(v), None)}
                </div>
            </div>
            {move || err.get().map(|k| view! { <p class="err" role="alert">{c.t(k)}</p> })}
            <button type="button" class="btn primary" on:click=save>{move || c.t(if editing.get().is_some() { "common.save" } else { "common.add" })}</button>
            {move || editing.get().is_some().then(|| view! { <button type="button" class="btn" on:click=move |_| reset()>{c.t("common.cancel")}</button> })}
        </section>
    }
}

// ---------- Grades ----------

pub fn grades(c: Ctx) -> impl IntoView {
    let body = move || {
        let (s, td) = (c.state.get(), today());
        let exams: Vec<_> = s.events.iter().filter(|e| e.kind == "exam").collect();
        let graded = s.graded();
        let avg = s.overall();
        let pass = f64::from(c.prefs.with(|p| p.pass));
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
        let hint = (!exams.is_empty() && exams.iter().all(|e| e.weight.is_none())).then(|| view! { <p class="muted">{c.t("gr.weightHint")}</p> });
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
                let course = list.first().map(|e| e.course.clone()).unwrap_or_default();
                let grade = s.course_grade(&course, pass);
                let avg_text = grade.average.map_or(c.t("ov.noScores"), |a| format!("{a}%"));
                let need = grade.need.map(|n| need_text(c, n, pass));
                let unweighted = grade.weighted && list.iter().any(|e| e.weight.is_none());
                let rows = list.into_iter().map(|e| grade_row(c, e, &td)).collect_view();
                view! {
                    <section class="card">
                        <div class="panel-h"><h2>{name}</h2><span class="avg">{avg_text}</span></div>
                        {need.map(|x| view! { <p class="note-bar">{x}</p> })}
                        {unweighted.then(|| view! { <p class="muted">{c.t("gr.unweighted")}</p> })}
                        {rows}
                    </section>
                }
            })
            .collect_view();
        view! { {stats} {hint} {panels} }.into_any()
    };
    view! {
        {move || head(c.t("view.grades.title"), c.t("view.grades.sub"))}
        {body}
        {edit_panel(c)}
        {add_form(c, Some("exam"))}
    }
}

fn need_text(c: Ctx, need: Need, pass: f64) -> String {
    let pass = pass.to_string();
    match need {
        Need::Score { score, left } => c.tv("gr.need", &[("pass", &pass), ("score", &score.to_string()), ("left", &left.to_string())]),
        Need::Passed => c.tv("gr.passed", &[("pass", &pass)]),
        Need::Failed => c.tv("gr.failed", &[("pass", &pass)]),
        Need::OutOfReach { score } => c.tv("gr.unreachable", &[("pass", &pass), ("score", &score.to_string())]),
    }
}

fn grade_row(c: Ctx, e: &model::Event, td: &str) -> impl IntoView {
    let share = e.weight.map(|w| format!(" · {w}%")).unwrap_or_default();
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
            <div class="t"><strong>{e.title.clone()}</strong><span class="course">{when}" · "{c.fmt(&e.date, &[("day", "numeric"), ("month", "short")])}{share}</span></div>
            <div class="bar" role="img" aria-label=aria><i style=format!("width:{}%", p.min(100.0))></i></div>
            <div class="score">{score_text}</div>
            <input class="score-in" inputmode="decimal" aria-label=c.t("md.score") placeholder=c.t("md.scorePh") prop:value=move || input.get() on:input=move |ev| input.set(event_target_value(&ev)) />
            <span class="row-btns">
                <button type="button" class="btn small" on:click=save>{c.t(if has { "common.save" } else { "gr.addScore" })}</button>
                {edit_btn(c, e.id.clone())}
            </span>
            {move || err.get().map(|k| view! { <p class="err" role="alert">{c.t(k)}</p> })}
        </div>
    }
}

// ---------- Shortcuts ----------

pub fn links(c: Ctx) -> impl IntoView {
    let editing = RwSignal::new(false);
    let adding = RwSignal::new(false);
    let (name, url) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let err: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let add = move |_| {
        let mut s = c.state.get_untracked();
        match s.add_link(new_id(), &name.get_untracked(), &url.get_untracked()) {
            Ok(()) => {
                c.state.set(s);
                name.set(String::new());
                url.set(String::new());
                err.set(None);
                adding.set(false);
            }
            Err(k) => err.set(Some(k)),
        }
    };
    let tiles = move || {
        let (s, ed) = (c.state.get(), editing.get());
        let n = s.links.len();
        let hint = (ed && n > 1).then(|| view! { <p class="muted">{c.t("lk.dragHint")}</p> });
        let items = s
            .links
            .iter()
            .map(|l| {
                if !ed {
                    return link_tile(l).into_any();
                }
                let (a, b, d) = (l.id.clone(), l.id.clone(), l.id.clone());
                let (from, to) = (l.id.clone(), l.id.clone());
                view! {
                    <div
                        class="lk editing"
                        draggable="true"
                        on:dragstart=move |e: web_sys::DragEvent| {
                            if let Some(d) = e.data_transfer() {
                                let _ = d.set_data("text/plain", &from);
                            }
                        }
                        on:dragover=|e: web_sys::DragEvent| e.prevent_default()
                        on:drop=move |e: web_sys::DragEvent| {
                            e.prevent_default();
                            if let Some(id) = e.data_transfer().and_then(|d| d.get_data("text/plain").ok()) {
                                c.change(|s| s.move_link_to(&id, &to));
                            }
                        }
                    >
                        {link_inner(l)}
                        <button type="button" class="rm" aria-label=c.tv("lk.removeAria", &[("name", &l.name)]) on:click=move |_| c.change(|s| s.remove_link(&a))>"×"</button>
                        {(n > 1).then(|| view! {
                            <span class="mvs">
                                <button type="button" class="mv" aria-label=c.tv("lk.earlier", &[("name", &l.name)]) on:click=move |_| c.change(|s| s.move_link(&b, -1))>"‹"</button>
                                <button type="button" class="mv" aria-label=c.tv("lk.later", &[("name", &l.name)]) on:click=move |_| c.change(|s| s.move_link(&d, 1))>"›"</button>
                            </span>
                        })}
                    </div>
                }
                .into_any()
            })
            .collect_view();
        view! {
            {hint}
            <div class="links">
                {items}
                <button type="button" class="lk add" on:click=move |_| adding.update(|a| *a = !*a)>{c.t("lk.add")}</button>
            </div>
        }
    };
    view! {
        <header class="view-head">
            <h1>{move || c.t("view.links.title")}</h1>
            <button type="button" class="btn" on:click=move |_| editing.update(|e| *e = !*e)>
                {move || c.t(if editing.get() { "lk.doneEditing" } else { "lk.remove" })}
            </button>
            <p class="muted">{move || c.t("view.links.sub")}</p>
        </header>
        <section class="card">{tiles}</section>
        {move || adding.get().then(|| view! {
            <section class="card">
                <h2>{c.t("md.addShortcut")}</h2>
                <div class="form-grid">
                    {text_input(c.t("md.url"), url, "text", c.t("md.urlPh"))}
                    {text_input(c.t("md.name"), name, "text", c.t("md.namePh"))}
                </div>
                {move || err.get().map(|k| view! { <p class="err" role="alert">{c.t(k)}</p> })}
                <button type="button" class="btn primary" on:click=add>{c.t("common.add")}</button>
            </section>
        })}
    }
}
