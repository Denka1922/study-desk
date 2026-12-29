//! The page: side menu, theme button, the planner screens (screens.rs) and Settings > Appearance and General.
//! Settings are stored under the same keys as the classic page, so the two read each other's choices.

use crate::devpanels;
use crate::i18n;
use crate::model::{self, State, STORE_KEY};
use crate::screens::{self, Ctx, Page};
use crate::reminders;
use crate::prefs::{Look, Prefs, COLORS, GRADS, LANG_KEY, PREF_KEY, SIZES, THEME_KEY};
use leptos::prelude::*;
use serde_json::Value;
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::HtmlElement;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Theme {
    Auto,
    Light,
    Dark,
}

impl Theme {
    pub(crate) fn parse(s: &str) -> Self {
        match s {
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            _ => Theme::Auto,
        }
    }
    pub(crate) fn stored(self) -> &'static str {
        match self {
            Theme::Auto => "auto",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }
    fn text_key(self) -> &'static str {
        match self {
            Theme::Auto => "theme.auto",
            Theme::Light => "theme.light",
            Theme::Dark => "theme.dark",
        }
    }
    /// auto -> light -> dark -> auto, like the classic page
    fn next(self) -> Self {
        match self {
            Theme::Auto => Theme::Light,
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::Auto,
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Theme::Auto => "◐",
            Theme::Light => "☀",
            Theme::Dark => "☾",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Look,
    General,
    Notify,
    Perf,
}

// ---------- browser storage and page ----------

fn load(key: &str) -> Option<String> {
    web_sys::window()?.local_storage().ok()??.get_item(key).ok()?
}

fn save(key: &str, value: &str) {
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.set_item(key, value);
    }
}

fn system_dark() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
        .is_some_and(|m| m.matches())
}

/// Language saved by either page ({"code":"tr","tutor":false}), else the browser's, else English.
fn initial_lang() -> String {
    let saved: Option<Value> = load(LANG_KEY).and_then(|s| serde_json::from_str(&s).ok());
    if let Some(c) = saved.as_ref().and_then(|v| v.get("code")).and_then(Value::as_str) {
        if i18n::is_known(c) {
            return c.to_string();
        }
    }
    let browser = web_sys::window().and_then(|w| w.navigator().language()).into_iter().collect::<Vec<_>>();
    i18n::pick(&browser).to_string()
}

fn tutor_flag() -> bool {
    load(LANG_KEY).and_then(|s| serde_json::from_str::<Value>(&s).ok()).is_some_and(|v| v["tutor"] == Value::Bool(true))
}

fn save_tutor_flag(on: bool) {
    let mut v: Value = load(LANG_KEY).and_then(|s| serde_json::from_str(&s).ok()).filter(Value::is_object).unwrap_or_else(|| serde_json::json!({}));
    v["tutor"] = Value::Bool(on);
    save(LANG_KEY, &v.to_string());
}

fn save_lang(code: &str) {
    let mut v: Value = load(LANG_KEY).and_then(|s| serde_json::from_str(&s).ok()).filter(Value::is_object).unwrap_or_else(|| serde_json::json!({ "tutor": false }));
    v["code"] = Value::String(code.to_string());
    save(LANG_KEY, &v.to_string());
}

/// Puts the theme, the look and the language on the page (`applyTheme` + `applyLook` of the classic page).
fn apply(theme: Theme, p: &Prefs, lang: &str) {
    let Some(win) = web_sys::window() else { return };
    let Some(root) = win.document().and_then(|d| d.document_element()) else { return };
    let dark = match theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::Auto => system_dark(),
    };
    let width = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1200.0);
    let look: Look = p.look(dark, width);
    let attr = |k: &str, v: Option<&str>| match v {
        Some(v) => {
            let _ = root.set_attribute(k, v);
        }
        None => {
            let _ = root.remove_attribute(k);
        }
    };
    attr("data-theme", (theme != Theme::Auto).then(|| theme.stored()));
    attr("data-glass", Some(if look.glass { "on" } else { "off" }));
    attr("data-round", look.round);
    attr("data-motion", look.motion_off.then_some("off"));
    attr("data-bgx", look.bgx.as_ref().map(|_| "1"));
    attr("lang", Some(lang));
    attr("dir", Some(i18n::dir(lang)));
    let Ok(el) = root.dyn_into::<HtmlElement>() else { return };
    let st = el.style();
    let var = |k: &str, v: Option<String>| match v {
        Some(v) => {
            let _ = st.set_property(k, &v);
        }
        None => {
            let _ = st.remove_property(k);
        }
    };
    var("--bgx-col", look.bgx.as_ref().map(|b| b.0.clone()));
    var("--bgx-img", look.bgx.as_ref().map(|b| b.1.clone()));
    var("--accent-lt", look.accent.as_ref().map(|a| a.lt.clone()));
    var("--accent-dk", look.accent.as_ref().map(|a| a.dk.clone()));
    var("--accent", look.accent.as_ref().map(|a| a.used.clone()));
    var("--accent-ink", look.accent.as_ref().map(|a| a.ink.clone()));
    var("--accent-soft", look.accent.as_ref().map(|a| a.soft.clone()));
    var("zoom", look.zoom.map(|z| z.to_string()));
    var("--zm", look.zoom.map(|z| z.to_string()));
}

/// Counts up when the computer's light/dark choice or the window size changes, so Auto and the size setting follow.
fn watch_surroundings(tick: RwSignal<u32>) {
    let Some(win) = web_sys::window() else { return };
    let cb = Closure::<dyn FnMut()>::new(move || tick.update(|n| *n += 1));
    let f = cb.as_ref().unchecked_ref();
    if let Some(m) = win.match_media("(prefers-color-scheme: dark)").ok().flatten() {
        let _ = m.add_event_listener_with_callback("change", f);
    }
    let _ = win.add_event_listener_with_callback("resize", f);
    cb.forget();
}

// ---------- small controls ----------

/// A row of buttons, one of them chosen.
pub fn seg<T: Clone + PartialEq + Send + Sync + 'static>(
    opts: Vec<(T, String)>,
    cur: impl Fn() -> T + Copy + Send + Sync + 'static,
    set: impl Fn(T) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    view! {
        <div class="seg" role="group">
            {opts
                .into_iter()
                .map(|(v, label)| {
                    let pick = v.clone();
                    view! {
                        <button type="button" class:on=move || cur() == v on:click=move |_| set(pick.clone())>
                            {label}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// Colour dots. An empty colour is the "no colour chosen" dot.
pub fn swatches(
    colors: Vec<String>,
    cur: impl Fn() -> String + Copy + Send + Sync + 'static,
    set: impl Fn(String) + Copy + Send + Sync + 'static,
    // the last dot, when the user may also mix a colour of their own
    own: Option<AnyView>,
) -> impl IntoView {
    view! {
        <div class="swatches" role="group">
            {colors
                .into_iter()
                .map(|c| {
                    let pick = c.clone();
                    let name = if c.is_empty() { "—".to_string() } else { c.clone() };
                    let style = if c.is_empty() { String::new() } else { format!("--sw:{c}") };
                    view! {
                        <button
                            type="button"
                            class="sw"
                            class:none=c.is_empty()
                            class:on=move || cur() == c
                            style=style
                            aria-label=name
                            on:click=move |_| set(pick.clone())
                        ></button>
                    }
                })
                .collect_view()}
            {own}
        </div>
    }
}

/// The "own colour" dot: the device's colour picker behind a dot that shows the colour it gave.
fn own_color(
    label: String,
    presets: &'static [&'static str],
    cur: impl Fn() -> String + Copy + Send + Sync + 'static,
    on_input: impl Fn(leptos::ev::Event) + 'static,
) -> AnyView {
    let picked = move || Some(cur()).filter(|c| !c.is_empty() && !presets.iter().any(|p| p.eq_ignore_ascii_case(c)));
    let tip = label.clone();
    view! {
        <label
            class="sw own"
            class:on=move || picked().is_some()
            style=move || picked().map(|c| format!("--sw:{c}")).unwrap_or_default()
            title=tip
        >
            <input
                type="color"
                aria-label=label
                prop:value=move || Some(cur()).filter(|c| !c.is_empty()).unwrap_or_else(|| presets[0].into()).to_lowercase()
                on:input=on_input
            />
        </label>
    }
    .into_any()
}

fn slider(
    min: u32,
    max: u32,
    cur: impl Fn() -> u32 + Copy + Send + Sync + 'static,
    set: impl Fn(u32) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    view! {
        <div class="slider">
            <input
                type="range"
                min=min
                max=max
                prop:value=move || cur().to_string()
                on:input=move |e| {
                    if let Ok(v) = event_target_value(&e).parse::<u32>() {
                        set(v.clamp(min, max));
                    }
                }
            />
            <output>{move || cur()}</output>
        </div>
    }
}

fn switch(cur: impl Fn() -> bool + Copy + Send + Sync + 'static, set: impl Fn(bool) + Copy + 'static, label: String) -> impl IntoView {
    view! {
        <input
            type="checkbox"
            role="switch"
            class="switch"
            aria-label=label
            prop:checked=cur
            on:change=move |e| set(event_target_checked(&e))
        />
    }
}

// ---------- pages ----------

#[component]
pub fn App() -> impl IntoView {
    let theme = RwSignal::new(Theme::parse(&load(THEME_KEY).unwrap_or_default()));
    let prefs = RwSignal::new(Prefs::cleaned(load(PREF_KEY).and_then(|s| serde_json::from_str::<Value>(&s).ok()).as_ref()));
    let lang = RwSignal::new(initial_lang());
    let page = RwSignal::new(Page::Overview);
    // the same saved planner the classic page keeps; nothing saved yet means an empty planner (no sample data)
    let state = RwSignal::new(model::normalize(load(STORE_KEY).and_then(|s| serde_json::from_str::<Value>(&s).ok()).as_ref(), &mut screens::new_id));
    let td = screens::today();
    let ym = model::parts(&td).map_or((2026, 1), |p| (p.0, p.1));
    let timer = RwSignal::new(crate::focus::Timer::parse(load(crate::focus::KEY).as_deref()));
    let c = Ctx { lang, state, prefs, page, sel: RwSignal::new(td), month: RwSignal::new(ym), edit: RwSignal::new(None), timer, now: RwSignal::new(0.0) };
    crate::extras::run_focus(c);
    let tab = RwSignal::new(Tab::Look);
    let tick = RwSignal::new(0u32);
    watch_surroundings(tick);

    Effect::new(move |_| {
        let (th, p, l) = (theme.get(), prefs.get(), lang.get());
        tick.track();
        apply(th, &p, &l);
        save(THEME_KEY, th.stored());
        save(PREF_KEY, &serde_json::to_string(&p).unwrap_or_default());
        save_lang(&l);
    });

    Effect::new(move |first: Option<()>| {
        let st: State = state.get();
        if first.is_some() {
            save(STORE_KEY, &serde_json::to_string(&st).unwrap_or_default());
        }
    });

    if reminders::available() {
        reminders::keep_in_step(state, prefs, lang);
    }
    let ai = crate::aitutor::Tutor::new(lang, state);
    Effect::new(move |_| {
        if page.get() != Page::Tutor && ai.busy.get_untracked() {
            ai.cancel();
        }
    });
    crate::voice::keep_in_step(ai, move || page.get() == Page::Tutor);
    // the AI Tutor writes in the interface language when the user asked for that
    Effect::new(move |_| {
        lang.track();
        ai.tlang.set(crate::aitutor::tutor_language());
    });
    let sync = crate::syncrt::Link::new(state, ai);
    crate::syncrt::boot(sync);

    let tx = move |key: &'static str| i18n::t(&lang.get(), key, &[]);

    let menu = NodeRef::<leptos::html::Nav>::new();
    let lens = crate::lens::watch(menu);

    view! {
        <div class="lens" aria-hidden="true" inner_html=move || lens.get()></div>
        <div class="shell">
            <nav class="side" aria-label="Study Desk" node_ref=menu>
                <div class="brand">"Study Desk"</div>
                <div class="nav-list">
                    {Page::ALL
                        .into_iter()
                        .map(|p| {
                            view! {
                                <button
                                    type="button"
                                    class="nav-btn"
                                    aria-current=move || (page.get() == p).then_some("page")
                                    on:click=move |_| page.set(p)
                                >
                                    {move || tx(p.key())}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                // the first five shortcuts, one click away from every screen
                <Show when=move || state.with(|s| !s.links.is_empty())>
                    <div class="quick">
                        <span class="quick-label">{move || tx("nav.quick")}</span>
                        {move || state.with(|s| s.links.iter().take(5).map(crate::screens::link_tile).collect_view())}
                    </div>
                </Show>
                {crate::syncui::button(lang, sync)}
                <button
                    type="button"
                    class="theme-btn"
                    aria-label=move || i18n::t(&lang.get(), "theme.label", &[("mode", &tx(theme.get().text_key()))])
                    title=move || i18n::t(&lang.get(), "theme.label", &[("mode", &tx(theme.get().text_key()))])
                    on:click=move |_| theme.update(|t| *t = t.next())
                >
                    {move || theme.get().icon()}
                </button>
                <span class="app-ver">{move || i18n::t(&lang.get(), "ab.version", &[("v", env!("CARGO_PKG_VERSION"))])}</span>
            </nav>
            <main class="pane">
                {move || match page.get() {
                    Page::Overview => screens::overview(c).into_any(),
                    Page::Calendar => screens::calendar(c).into_any(),
                    Page::Timetable => crate::extras::timetable(c).into_any(),
                    Page::Focus => crate::extras::focus_page(c).into_any(),
                    Page::Search => crate::extras::search(c).into_any(),
                    Page::Todo => screens::todo(c).into_any(),
                    Page::Grades => screens::grades(c).into_any(),
                    Page::Links => screens::links(c).into_any(),
                    Page::Tutor => crate::aitutor::screen(ai).into_any(),
                    Page::Settings => settings(c, theme, tab, ai).into_any(),
                }}
            </main>
            {crate::voice::card(ai)}
            {crate::syncui::dialog(lang, sync)}
            {crate::update::notice(lang)}
        </div>
    }
}

fn settings(c: Ctx, theme: RwSignal<Theme>, tab: RwSignal<Tab>, ai: crate::aitutor::Tutor) -> impl IntoView {
    let (lang, prefs) = (c.lang, c.prefs);
    // Read here on purpose: when the language changes this whole screen is built again in the new language.
    let l = lang.get();
    let tt = |k: &str| i18n::t(&l, k, &[]);
    let mut names = vec![
        (Tab::Look, tt("settings.tab.look")),
        (Tab::General, tt("settings.tab.general")),
        (Tab::Notify, tt("settings.tab.notify")),
    ];
    // the phone app has no meters to show
    if !crate::bridge::native_phone() {
        names.push((Tab::Perf, tt("settings.tab.performance")));
    }
    let tabs = seg(
        names,
        move || tab.get(),
        move |v| tab.set(v),
    );
    let panel = move || match tab.get() {
        Tab::Look => look_panel(lang.get_untracked(), theme, prefs).into_any(),
        Tab::General => general_panel(c, theme, ai).into_any(),
        Tab::Notify if reminders::available() => notify_panel(lang, prefs).into_any(),
        Tab::Notify => bridge_panel(lang.get_untracked(), "nt.title", "nt.sub", "nt.phoneOnly").into_any(),
        Tab::Perf if devpanels::available() => devpanels::performance(lang).into_any(),
        Tab::Perf => bridge_panel(lang.get_untracked(), "pf.title", "pf.sub", "pf.desktopOnly").into_any(),
    };
    view! {
        <h1>{tt("settings.title")}</h1>
        <p class="muted">{tt("settings.sub")}</p>
        {tabs}
        {panel}
    }
}

fn row(title: impl IntoView + 'static, hint: Option<String>, control: impl IntoView + 'static) -> impl IntoView {
    view! {
        <div class="row">
            <div class="row-text">
                <b>{title}</b>
                {hint.map(|h| view! { <small class="muted">{h}</small> })}
            </div>
            <div class="row-ctl">{control}</div>
        </div>
    }
}

fn look_panel(l: String, theme: RwSignal<Theme>, prefs: RwSignal<Prefs>) -> impl IntoView {
    let tt = |k: &str| i18n::t(&l, k, &[]);
    let grads: Vec<(String, String)> = GRADS
        .iter()
        .map(|g| (g.0.to_string(), tt(&format!("ap.g.{}", g.0))))
        .chain([("custom".to_string(), tt("ap.custom"))])
        .collect();
    let hexes = |list: &[&str]| list.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    let accents: Vec<String> = [String::new()].into_iter().chain(hexes(&COLORS)).collect();
    let (s_color, s_grad, s_c1, s_c2, s_angle, s_strength) =
        (tt("ap.color"), tt("ap.bg.gradient"), tt("ap.c1"), tt("ap.c2"), tt("ap.angle"), tt("ap.strength"));
    let tint_color = |pick: fn(&mut Prefs) -> &mut String| {
        move |e: leptos::ev::Event| {
            let v = event_target_value(&e).to_uppercase();
            if v.len() == 7 {
                prefs.update(|p| *pick(p) = v);
            }
        }
    };
    let (on_c1, on_c2) = (tint_color(|p| &mut p.c1), tint_color(|p| &mut p.c2));
    let (on_color, on_accent) = (tint_color(|p| &mut p.color), tint_color(|p| &mut p.accent));
    let s_custom = tt("ap.custom");
    view! {
        <section class="card">
            <h2>{tt("ap.title")}</h2>
            <p class="muted">{tt("ap.sub")}</p>

            {row(
                tt("ap.theme"),
                None,
                seg(
                    [Theme::Auto, Theme::Light, Theme::Dark].map(|t| (t, tt(t.text_key()))).to_vec(),
                    move || theme.get(),
                    move |v| theme.set(v),
                ),
            )}
            {row(tt("ap.glass"), Some(tt("ap.glassHint")), switch(move || prefs.get().glass, move |v| prefs.update(|p| p.glass = v), tt("ap.glass")))}
            {row(
                tt("ap.bg"),
                None,
                seg(
                    vec![("default".to_string(), tt("ap.bg.default")), ("color".to_string(), tt("ap.bg.color")), ("gradient".to_string(), tt("ap.bg.gradient"))],
                    move || prefs.get().bg,
                    move |v| prefs.update(|p| p.bg = v),
                ),
            )}
            {move || {
                (prefs.get().bg == "color")
                    .then(|| {
                        row(
                            s_color.clone(),
                            None,
                            view! {
                                {swatches(hexes(&COLORS), move || prefs.get().color, move |v| prefs.update(|p| p.color = v),
                                    Some(own_color(s_custom.clone(), &COLORS, move || prefs.get().color, on_color)))}
                            },
                        )
                    })
            }}
            {move || {
                (prefs.get().bg == "gradient")
                    .then(|| {
                        let (s_c1, s_c2) = (s_c1.clone(), s_c2.clone());
                        view! {
                            {row(
                                s_grad.clone(),
                                None,
                                seg(grads.clone(), move || prefs.get().g, move |v| prefs.update(|p| p.g = v)),
                            )}
                            {move || {
                                (prefs.get().g == "custom")
                                    .then(|| {
                                        view! {
                                            <div class="row-pair">
                                                <label>
                                                    {s_c1.clone()}
                                                    <input type="color" prop:value=move || prefs.get().c1.to_lowercase() on:input=on_c1 />
                                                </label>
                                                <label>
                                                    {s_c2.clone()}
                                                    <input type="color" prop:value=move || prefs.get().c2.to_lowercase() on:input=on_c2 />
                                                </label>
                                            </div>
                                        }
                                    })
                            }}
                            {row(
                                s_angle.clone(),
                                None,
                                slider(0, 360, move || prefs.get().angle, move |v| prefs.update(|p| p.angle = v)),
                            )}
                        }
                    })
            }}
            {move || {
                (prefs.get().bg != "default")
                    .then(|| {
                        row(
                            s_strength.clone(),
                            None,
                            slider(15, 70, move || prefs.get().strength, move |v| prefs.update(|p| p.strength = v)),
                        )
                    })
            }}
            {row(
                tt("ap.accent"),
                None,
                view! {
                    {swatches(accents, move || prefs.get().accent, move |v| prefs.update(|p| p.accent = v),
                        Some(own_color(tt("ap.custom"), &COLORS, move || prefs.get().accent, on_accent)))}
                },
            )}
            {row(
                tt("ap.size"),
                None,
                seg(SIZES.iter().map(|s| (*s, format!("{s}%"))).collect(), move || prefs.get().size, move |v| prefs.update(|p| p.size = v)),
            )}
            {row(
                tt("ap.round"),
                None,
                seg(
                    vec![("sharp".to_string(), tt("ap.round.sharp")), ("normal".to_string(), tt("ap.round.normal")), ("round".to_string(), tt("ap.round.round"))],
                    move || prefs.get().round,
                    move |v| prefs.update(|p| p.round = v),
                ),
            )}
            {row(tt("ap.motion"), Some(tt("ap.motionHint")), switch(move || prefs.get().motion, move |v| prefs.update(|p| p.motion = v), tt("ap.motion")))}
            <button type="button" class="btn" on:click=move |_| prefs.update(|p| p.reset_look())>
                {tt("ap.reset")}
            </button>
        </section>
    }
}

/// Reminders (the phone app): on/off, how many days before, at what time, and a test.
fn notify_panel(lang: RwSignal<String>, prefs: RwSignal<Prefs>) -> impl IntoView {
    let l = lang.get_untracked();
    let tt = |k: &str| i18n::t(&l, k, &[]);
    let msg: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let toggle = move |on: bool| {
        if !on {
            prefs.update(|p| p.n_on = false);
            msg.set(None);
            return;
        }
        leptos::task::spawn_local(async move {
            let ok = reminders::ask_permission().await;
            prefs.update(|p| p.n_on = ok);
            msg.set((!ok).then_some("nt.denied"));
        });
    };
    let test = move |_| {
        let l = lang.get_untracked();
        leptos::task::spawn_local(async move { msg.set(Some(reminders::send_test(&l).await)) });
    };
    let leads = reminders::LEADS
        .iter()
        .map(|n| {
            let n = *n;
            view! { <option value=n.to_string() selected=move || prefs.get().n_lead == n>{i18n::t(&l, &format!("nt.lead{n}"), &[])}</option> }
        })
        .collect_view();
    let classes = crate::prefs::CLASS_LEADS
        .iter()
        .map(|n| {
            let n = *n;
            let text = if n == 0 { tt("nt.classOff") } else { i18n::t(&l, "nt.classBefore", &[("n", &n.to_string())]) };
            view! { <option value=n.to_string() selected=move || prefs.get().n_class == n>{text}</option> }
        })
        .collect_view();
    view! {
        <section class="card">
            <h2>{tt("nt.title")}</h2>
            <p class="muted">{tt("nt.sub")}</p>
            {row(tt("nt.on"), None, switch(move || prefs.get().n_on, toggle, tt("nt.on")))}
            {row(
                tt("nt.lead"),
                None,
                view! {
                    <select aria-label=tt("nt.lead") on:change=move |e| {
                        if let Ok(n) = event_target_value(&e).parse::<u32>() {
                            prefs.update(|p| p.n_lead = n);
                        }
                    }>{leads}</select>
                },
            )}
            {row(
                tt("nt.time"),
                None,
                view! {
                    <input type="time" aria-label=tt("nt.time") prop:value=move || prefs.get().n_time on:input=move |e| {
                        let v = event_target_value(&e);
                        if crate::prefs::time_ok(&v) {
                            prefs.update(|p| p.n_time = v);
                        }
                    } />
                },
            )}
            {row(
                tt("nt.class"),
                None,
                view! {
                    <select aria-label=tt("nt.class") on:change=move |e| {
                        if let Ok(n) = event_target_value(&e).parse::<u32>() {
                            prefs.update(|p| p.n_class = n);
                        }
                    }>{classes}</select>
                },
            )}
            <button type="button" class="btn" on:click=test>{tt("nt.test")}</button>
            <p class="muted" role="status">{move || msg.get().map(|k| i18n::t(&lang.get(), k, &[]))}</p>
            <p class="muted">{tt("nt.hint")}</p>
            {(!crate::bridge::native_phone()).then(|| view! { <p class="muted">{tt("nt.hintPc")}</p> })}
        </section>
    }
}

/// Reminders need the phone app and the live meters need the computer app; in a plain browser the classic page shows the same note.
fn bridge_panel(l: String, title: &str, sub: &str, note: &str) -> impl IntoView {
    view! {
        <section class="card">
            <h2>{i18n::t(&l, title, &[])}</h2>
            <p class="muted">{i18n::t(&l, sub, &[])}</p>
            <p class="note-bar">{i18n::t(&l, note, &[])}</p>
        </section>
    }
}

fn general_panel(c: Ctx, theme: RwSignal<Theme>, ai: crate::aitutor::Tutor) -> impl IntoView {
    let (lang, prefs) = (c.lang, c.prefs);
    let l = lang.get_untracked();
    let tt = |k: &str| i18n::t(&l, k, &[]);
    let lc = l.clone();
    let options = i18n::languages()
        .into_iter()
        .map(|x| {
            let on = x.code == l;
            view! { <option value=x.code selected=on>{x.native}</option> }
        })
        .collect_view();
    let machine = (l != "en").then(|| view! { <p class="muted">{tt("lg.machine")}</p> });
    view! {
        <section class="card">
            <h2>{tt("gn.title")}</h2>
            <p class="muted">{tt("gn.sub")}</p>
            {row(
                move || i18n::t(&lc, "gn.range", &[("n", &prefs.get().range.to_string())]),
                Some(tt("gn.rangeHint")),
                slider(1, 30, move || prefs.get().range, move |v| prefs.update(|p| p.range = v)),
            )}
            <div role="group" aria-label=tt("gn.rangeQuick")>
                {seg([1, 3, 7, 14, 30].map(|n| (n, n.to_string())).to_vec(), move || prefs.get().range, move |v| prefs.update(|p| p.range = v))}
            </div>
        </section>
        <section class="card">
            <h2>{tt("gr.settings")}</h2>
            {row(tt("gr.passMark"), Some(tt("gr.passHint")), view! {
                <input type="number" class="num" min="1" max="100" aria-label=tt("gr.passMark") prop:value=move || prefs.get().pass.to_string()
                    on:change=move |e| {
                        if let Ok(n) = event_target_value(&e).parse::<u32>() {
                            prefs.update(|p| p.pass = n.clamp(1, 100));
                        }
                    } />
            })}
        </section>
        {crate::backup::card(c, theme, ai)}
        <section class="card">
            <h2>{tt("lg.title")}</h2>
            <p class="muted">{tt("lg.sub")}</p>
            <label class="field">
                <span>{tt("lg.label")}</span>
                <select on:change=move |e| {
                    let c = event_target_value(&e);
                    if i18n::is_known(&c) {
                        lang.set(c);
                    }
                }>{options}</select>
            </label>
            <label class="ai-check">
                <input
                    type="checkbox"
                    prop:checked=tutor_flag()
                    on:change=move |e| {
                        save_tutor_flag(event_target_checked(&e));
                        ai.tlang.set(crate::aitutor::tutor_language());
                    }
                />
                <span>{tt("lg.tutor")}</span>
            </label>
            <p class="muted">{tt("lg.tutorHint")}</p>
            {machine}
            <p><a href="https://github.com/Denka1922/study-desk/tree/main/app/lang" target="_blank" rel="noopener noreferrer">{tt("lg.help")}</a></p>
        </section>
        {if devpanels::available() {
            view! { {devpanels::storage(lang)} {devpanels::files(lang)} }.into_any()
        } else if crate::bridge::native_phone() {
            // storage and folders are the computer program's: the phone does not mention them
            ().into_any()
        } else {
            view! {
                {bridge_panel(l.clone(), "st.title", "st.sub", "st.desktopOnly")}
                {bridge_panel(l.clone(), "fl.title", "fl.sub", "fl.desktopOnly")}
            }
            .into_any()
        }}
    }
}
