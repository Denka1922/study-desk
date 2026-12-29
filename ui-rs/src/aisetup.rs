//! AI Tutor set-up: the API-key form, and (desktop program only) the Local model and command-line tool panels.

use crate::ai_core::{self as core, Ask, Msg};
use crate::aitutor::{self as tutor, Screen, Tutor};
use crate::bridge;
use crate::device;
use crate::i18n;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

#[derive(Clone, Copy)]
pub struct SetupState {
    pub provider: RwSignal<String>,
    pub model: RwSignal<String>,
    pub key: RwSignal<String>,
    pub remember: RwSignal<bool>,
    pub err: RwSignal<String>,
    pub test: RwSignal<String>,
    pub testing: RwSignal<bool>,
    pub loaded: RwSignal<bool>,
    pub loading: RwSignal<bool>,
    pub hw: RwSignal<Option<Value>>,
    pub rec: RwSignal<Option<Value>>,
    pub status: RwSignal<Option<Value>>,
    pub pick: RwSignal<Option<String>>,
    pub busy: RwSignal<&'static str>,
    pub progress: RwSignal<Option<(bool, f64, f64)>>,
    pub lerr: RwSignal<String>,
    pub level: RwSignal<String>,
    pub tools: RwSignal<Option<Vec<Value>>>,
    pub cli_loading: RwSignal<bool>,
    pub cli_err: RwSignal<String>,
    pub last_tab: RwSignal<&'static str>,
    pub subscribed: RwSignal<bool>,
}

impl SetupState {
    pub fn new() -> Self {
        let st = tutor_settings();
        SetupState {
            provider: RwSignal::new(st.provider),
            model: RwSignal::new(st.model),
            key: RwSignal::new(String::new()),
            remember: RwSignal::new(tutor::key_remembered()),
            err: RwSignal::new(String::new()),
            test: RwSignal::new(String::new()),
            testing: RwSignal::new(false),
            loaded: RwSignal::new(false),
            loading: RwSignal::new(false),
            hw: RwSignal::new(None),
            rec: RwSignal::new(None),
            status: RwSignal::new(None),
            pick: RwSignal::new(None),
            busy: RwSignal::new(""),
            progress: RwSignal::new(None),
            lerr: RwSignal::new(String::new()),
            level: RwSignal::new(String::new()),
            tools: RwSignal::new(None),
            cli_loading: RwSignal::new(false),
            cli_err: RwSignal::new(String::new()),
            last_tab: RwSignal::new("local"),
            subscribed: RwSignal::new(false),
        }
    }
}

impl Default for SetupState {
    fn default() -> Self {
        Self::new()
    }
}

fn tutor_settings() -> core::Settings {
    core::clean_settings(None, "api")
}

fn sv(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn fv(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn gb(n: f64) -> String {
    format!("{} GB", (n / 1e8).round() / 10.0)
}

fn gib(n: f64) -> String {
    format!("{} GB", (n / 1_073_741_824.0 * 10.0).round() / 10.0)
}

/// A message when downloading `bytes` more would pass the limit the user set; empty otherwise.
pub async fn limit_check(lang: &str, bytes: f64) -> String {
    let lim = bridge::limit_gb();
    if lim <= 0.0 || bytes <= 0.0 || !bridge::has("settings", &["storage"]) {
        return String::new();
    }
    let used = bridge::call("settings", "storage", None).await.ok().and_then(|u| u.get("usedBytes").and_then(Value::as_f64));
    match used {
        Some(u) if device::over_limit(lim, u, bytes) => i18n::t(lang, "st.limit.blocked", &[("size", &device::size(bytes)), ("limit", &device::size(lim * 1_073_741_824.0))]),
        _ => String::new(),
    }
}

fn level_name(t: Tutor, k: &str) -> String {
    t.tr(&format!("ail.lv.{k}"))
}

fn local_lang(t: Tutor) -> String {
    let st = t.settings.get();
    if st.language != "auto" && !st.language.is_empty() {
        return st.language;
    }
    let ui = t.lang.get();
    i18n::languages().into_iter().find(|l| l.code == ui).map_or("English".into(), |l| l.name)
}

fn lang_label(t: Tutor, name: &str) -> String {
    if t.lang.get() == "en" {
        return name.to_string();
    }
    i18n::languages().into_iter().find(|l| l.name == name).map_or(name.to_string(), |l| l.native)
}

fn cur_level(t: Tutor) -> String {
    let p = t.setup.level.get();
    if p.is_empty() { t.settings.get().level } else { p }
}

fn tab_now(t: Tutor) -> &'static str {
    match t.tab.get() {
        Some(k) => k,
        None => match t.settings.get().source.as_str() {
            "local" => "local",
            "cli" => "cli",
            _ => "api",
        },
    }
}

fn err_text(t: Tutor, e: bridge::BridgeError) -> String {
    t.error_text(&tutor::bridge_error(e), "")
}

// ---------- the screen ----------

pub fn screen(t: Tutor) -> impl IntoView {
    view! {
        <div class="view-head ai-head"><div><h1>{move || t.tr("nav.tutor")}</h1><p class="sub">{move || if tutor::bridge_ai() { t.tr("ail.chooseSub") } else { t.tr("ait.setupSub") }}</p></div></div>
        {move || {
            if !tutor::bridge_ai() {
                return api_form(t).into_any();
            }
            let tab = tab_now(t);
            if tab == "local" {
                t.setup.last_tab.set("local");
                load_local(t, false);
            } else if tab == "cli" {
                t.setup.last_tab.set("cli");
                load_cli(t, false);
            }
            view! {
                {source_tabs(t, tab)}
                {match tab {
                    "local" => local_panel(t).into_any(),
                    "cli" => cli_panel(t).into_any(),
                    _ => api_form(t).into_any(),
                }}
            }
            .into_any()
        }}
        <Show when=move || t.screen.get() == Screen::Setup && !t.courses.get().is_empty() && t.ready()>
            <div class="actions"><button class="btn quiet" type="button" on:click=move |_| { t.tab.set(None); t.screen.set(Screen::New); }>{move || t.tr("ait.allCourses")}</button></div>
        </Show>
    }
}

fn source_tabs(t: Tutor, tab: &'static str) -> impl IntoView {
    let api = tab == "api";
    let go = move |k: &'static str| move |_| t.tab.set(Some(k));
    view! {
        <div class="ai-source">
            <div class="ai-tabs" role="tablist" aria-label=move || t.tr("ail.where")>
                <button type="button" role="tab" class="ai-tab" aria-selected=if tab == "local" { "true" } else { "false" } on:click=go("local")>{move || t.tr("ail.tabLocal")}</button>
                <button type="button" role="tab" class="ai-tab" aria-selected=if tab == "cli" { "true" } else { "false" } on:click=go("cli")>{move || t.tr("ail.tabCli")}</button>
            </div>
            <button type="button" class="ai-linkbtn" on:click=move |_| t.tab.set(Some(if api { t.setup.last_tab.get_untracked() } else { "api" }))>
                {move || if api { t.tr("ail.useLocalCli") } else { t.tr("ail.useOnline") }}
            </button>
        </div>
    }
}

// ---------- API key form ----------

fn provider_note(id: &'static str) -> &'static str {
    match id {
        "anthropic" => "ain.anthropic",
        "openai" => "ain.openai",
        _ => "ain.gemini",
    }
}

fn api_form(t: Tutor) -> impl IntoView {
    let s = t.setup;
    let on_provider = move |e| {
        let new = event_target_value(&e);
        let old_default = core::provider(&s.provider.get_untracked()).map_or("", |p| p.2);
        let untouched = s.model.get_untracked().trim().is_empty() || s.model.get_untracked() == old_default;
        if untouched {
            s.model.set(core::provider(&new).map_or(String::new(), |p| p.2.to_string()));
        }
        s.provider.set(new);
    };
    view! {
        <div class="panel ai-panel">
            <form
                class="panel-b ai-form"
                novalidate
                on:submit=move |e| {
                    e.prevent_default();
                    save_api(t);
                }
            >
                <h3>{move || t.tr("ait.connect")}</h3>
                <label class="field">
                    <span>{move || t.tr("ait.service")}</span>
                    <select on:change=on_provider>
                        {core::PROVIDERS.iter().map(|p| { let id = p.0; view! { <option value=id selected=move || s.provider.get() == id>{p.1}</option> } }).collect_view()}
                    </select>
                </label>
                {core::PROVIDERS.iter().map(|p| { let id = p.0; view! { <p class="ai-note" hidden=move || s.provider.get() != id>{move || t.tr(provider_note(id))}</p> } }).collect_view()}
                <label class="field">
                    <span>{move || t.tr("ait.model")}</span>
                    <input maxlength="80" autocomplete="off" spellcheck="false" prop:value=move || s.model.get() on:input=move |e| s.model.set(event_target_value(&e)) />
                </label>
                <label class="field">
                    <span>{move || t.tr("ait.apiKey")}</span>
                    <input type="password" autocomplete="off" spellcheck="false" placeholder=move || if t.has_key.get() { t.tr("ait.keySaved") } else { t.tr("ait.keyPaste") } prop:value=move || s.key.get() on:input=move |e| s.key.set(event_target_value(&e)) />
                </label>
                <label class="ai-check">
                    <input type="checkbox" prop:checked=move || s.remember.get() on:change=move |e| s.remember.set(event_target_checked(&e)) />
                    <span>{move || t.tr("ait.remember")}</span>
                </label>
                <p class="ai-note warn" hidden=move || !s.remember.get()>{move || t.tr("ait.rememberWarn")}</p>
                <div class="err" role="alert">{move || s.err.get()}</div>
                <div class="ai-test" role="status">{move || s.test.get()}</div>
                <div class="actions">
                    <button class="btn" type="button" disabled=move || s.testing.get() on:click=move |_| test_key(t)>{move || t.tr("ait.testKey")}</button>
                    <button
                        class="btn quiet danger"
                        type="button"
                        on:click=move |_| {
                            tutor::key_forget();
                            t.has_key.set(false);
                            s.key.set(String::new());
                            s.remember.set(false);
                            s.test.set(String::new());
                        }
                    >
                        {move || t.tr("ait.forgetKey")}
                    </button>
                    <button class="btn primary" type="submit">{move || t.tr("ait.saveContinue")}</button>
                </div>
            </form>
        </div>
    }
}

fn values(t: Tutor) -> (String, String, String) {
    let s = t.setup;
    let prov = { let p = s.provider.get_untracked(); if core::provider(&p).is_some() { p } else { "gemini".into() } };
    let model = { let m = s.model.get_untracked().trim().to_string(); if m.is_empty() { core::provider(&prov).map_or(String::new(), |p| p.2.to_string()) } else { m } };
    let typed = s.key.get_untracked().trim().to_string();
    let key = if typed.is_empty() { tutor::key_get() } else { typed };
    (prov, model, key)
}

fn test_key(t: Tutor) {
    let (prov, model, key) = values(t);
    let s = t.setup;
    if key.is_empty() {
        return s.test.set(t.tr("ait.pasteFirst"));
    }
    if s.testing.get_untracked() {
        return;
    }
    s.testing.set(true);
    s.test.set(t.tr("ait.testing"));
    spawn_local(async move {
        let msgs = [Msg { role: "user", text: "Say OK.".into() }];
        let ask = Ask { provider: &prov, key: &key, model: &model, system: "Reply with the single word OK.", messages: &msgs, max_tokens: 20, json: false };
        let out = tutor::send_once(&ask, 30_000).await;
        s.test.set(match out {
            Ok(_) => t.tr("ait.keyWorks"),
            Err(e) => t.error_text(&e, &prov),
        });
        s.testing.set(false);
    });
}

fn save_api(t: Tutor) {
    t.cancel();
    let (prov, model, key) = values(t);
    let s = t.setup;
    if key.is_empty() {
        return s.err.set(t.tr("ait.pasteFirst"));
    }
    let mut st = t.settings.get_untracked();
    st.provider = prov;
    st.model = model;
    st.source = "api".into();
    t.save_settings(st);
    tutor::key_set(&key, s.remember.get_untracked());
    t.has_key.set(true);
    s.key.set(String::new());
    s.err.set(String::new());
    t.err.set(String::new());
    t.tab.set(None);
    t.screen.set(Screen::New);
}

// ---------- Local ----------

fn load_local(t: Tutor, force: bool) {
    let s = t.setup;
    if (s.loading.get_untracked() || s.loaded.get_untracked()) && !force {
        return;
    }
    if !bridge::has("ai", &["getHardware", "recommend"]) {
        return;
    }
    s.loading.set(true);
    let (level, lang) = (cur_level(t), local_lang(t));
    if !s.subscribed.get_untracked() {
        s.subscribed.set(true);
        subscribe_progress(t);
    }
    spawn_local(async move {
        let hw = bridge::call("ai", "getHardware", None).await;
        let rec = bridge::call("ai", "recommend", Some(&json!({ "level": level, "language": lang }))).await;
        let status = bridge::call("ai.local", "status", None).await;
        match (hw, rec, status) {
            (Ok(h), Ok(r), Ok(st)) => {
                s.hw.set(Some(h));
                s.rec.set(Some(r));
                s.status.set(Some(st));
                if s.pick.get_untracked().is_none() {
                    let m = t.settings.get_untracked().local_model;
                    s.pick.set((!m.is_empty()).then_some(m));
                }
            }
            (a, b, c) => {
                let e = a.err().or(b.err()).or(c.err()).unwrap_or_default();
                s.rec.set(None);
                s.lerr.set(err_text(t, e));
            }
        }
        s.loading.set(false);
        s.loaded.set(true);
    });
}

fn subscribe_progress(t: Tutor) {
    use wasm_bindgen::{closure::Closure, JsValue};
    let s = t.setup;
    if !bridge::has("ai.local", &["onProgress"]) {
        return;
    }
    let cb = Closure::<dyn FnMut(JsValue) -> JsValue>::new(move |v: JsValue| {
        let p = bridge::from_js(&v);
        if p.is_object() {
            s.progress.set(Some((sv(&p, "phase") == "engine", fv(&p, "done").max(0.0), fv(&p, "total").max(0.0))));
        }
        JsValue::UNDEFINED
    });
    // the page keeps it for as long as it lives: one listener, no way to leave the tutor and miss a download
    if let Some(sub) = bridge::subscribe("ai.local", "onProgress", cb) {
        std::mem::forget(sub);
    }
}

fn refresh_status(t: Tutor) -> impl std::future::Future<Output = ()> {
    let s = t.setup;
    async move {
        if let Ok(v) = bridge::call("ai.local", "status", None).await {
            s.status.set(Some(v));
        }
    }
}

fn installed(t: Tutor, id: &str) -> bool {
    t.setup.status.get().is_some_and(|s| s.get("installed").and_then(Value::as_array).is_some_and(|a| a.iter().any(|i| sv(i, "modelId") == id)))
}

/// The model shown now: the user's pick, else the recommended one.
fn chosen(t: Tutor) -> Option<Value> {
    let rec = t.setup.rec.get()?;
    if rec.get("ok") != Some(&json!(true)) {
        return None;
    }
    let list = rec.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let by = |id: &str| list.iter().find(|m| sv(m, "id") == id).cloned();
    t.setup.pick.get().and_then(|p| by(&p)).or_else(|| by(&sv(rec.get("model")?, "id"))).or_else(|| rec.get("model").cloned())
}

fn local_panel(t: Tutor) -> impl IntoView {
    let s = t.setup;
    view! {
        <div class="panel ai-panel">
            <div class="panel-b ai-form">
                <h3>{move || t.tr("ail.title")}</h3>
                {move || {
                    if !s.loaded.get() {
                        return view! { <p class="ai-note" role="status">{t.tr("ail.reading")}</p> }.into_any();
                    }
                    local_body(t).into_any()
                }}
            </div>
        </div>
    }
}

fn local_body(t: Tutor) -> impl IntoView {
    let s = t.setup;
    let lvl = cur_level(t);
    let busy = s.busy.get();
    let rec = s.rec.get();
    let hw = s.hw.get().map(|h| {
        let g = if h.get("appleSilicon") == Some(&json!(true)) {
            t.tr("ail.gpuApple")
        } else if h.get("gpu").and_then(|g| g.get("present")) == Some(&json!(true)) {
            let n = h.get("gpu").map(|g| sv(g, "name")).unwrap_or_default();
            if n.is_empty() { t.tr("ail.gpuCard") } else { n }
        } else {
            t.tr("ail.gpuNone")
        };
        let cores = fv(&h, "cores").max(1.0).to_string();
        view! { <p class="ai-hw">{t.trv("ail.hw", &[("ram", &gib(fv(&h, "totalRamBytes"))), ("cores", &cores), ("gpu", &g)])}</p> }
    });
    let langs = i18n::languages().into_iter().map(|l| l.name).collect::<Vec<_>>();
    let cur_lang = local_lang(t);
    let lang_sel = view! {
        <label class="field">
            <span>{t.tr("ail.teachLang")}</span>
            <select
                prop:disabled=!busy.is_empty()
                on:change=move |e| {
                    let v = event_target_value(&e);
                    let mut st = t.settings.get_untracked();
                    st.language = v;
                    t.save_settings(st);
                    s.lerr.set(String::new());
                    load_local(t, true);
                }
            >
                {langs.into_iter().map(|k| { let sel = k == cur_lang; let label = lang_label(t, &k); view! { <option value=k.clone() selected=sel>{label}</option> } }).collect_view()}
            </select>
        </label>
    };
    let levels = view! {
        <div class="ai-levels" role="group" aria-label=t.tr("ail.power")>
            {core::POWER_LEVELS
                .iter()
                .map(|k| {
                    let k = *k;
                    view! {
                        <button type="button" class="btn ai-level-btn" aria-pressed=if k == lvl { "true" } else { "false" } disabled=!busy.is_empty() on:click=move |_| set_level(t, k)>{level_name(t, k)}</button>
                    }
                })
                .collect_view()}
        </div>
    };
    let budget = rec.as_ref().and_then(|r| r.get("budget")).map(|b| view! { <p class="ai-note">{t.trv("ail.budget", &[("level", &level_name(t, &lvl).to_lowercase()), ("ram", &gb(fv(b, "ramBytes"))), ("threads", &fv(b, "threads").max(1.0).to_string())])}</p> });
    let head = view! {
        <p class="ai-note">{t.tr("ail.intro")}</p>
        {hw}
        {lang_sel}
        {levels}
        {budget}
        <div class="err" role="alert">{move || s.lerr.get()}</div>
    };
    let ok = rec.as_ref().is_some_and(|r| r.get("ok") == Some(&json!(true)));
    if !ok {
        let why = rec.as_ref().map(|r| sv(r, "reason")).filter(|w| !w.is_empty()).unwrap_or_else(|| t.tr("ail.noPrep"));
        let none = rec.is_none();
        return view! {
            {head}
            <div class="ai-offer">
                <p>{why}</p>
                <p class="ai-note">{t.tr("ail.stillUse")}</p>
                <div class="actions">
                    <button type="button" class="btn" on:click=move |_| t.tab.set(Some("cli"))>{t.tr("ail.useCli")}</button>
                    <button type="button" class="btn" on:click=move |_| t.tab.set(Some("api"))>{t.tr("ail.useKey")}</button>
                    {none.then(|| view! { <button type="button" class="btn quiet" on:click=move |_| { s.lerr.set(String::new()); load_local(t, true); }>{t.tr("ail.retry")}</button> })}
                </div>
            </div>
        }
        .into_any();
    }
    let rec = rec.expect("ok implies a recommendation");
    let Some(m) = chosen(t) else { return head.into_any() };
    let (mid, mname) = (sv(&m, "id"), sv(&m, "name"));
    let inst = installed(t, &mid);
    let fits = m.get("fits") != Some(&json!(false));
    let rec_model = rec.get("model").cloned().unwrap_or(Value::Null);
    let why = rec.get("reasons").and_then(Value::as_array).and_then(|r| r.first()).and_then(Value::as_str).map(|w| view! { <p class="ai-note">{w.to_string()}</p> });
    let lang_fit = sv(&rec, "languageFit");
    let reasons: Vec<String> = rec.get("reasons").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let warn = if !lang_fit.is_empty() && lang_fit != "strong" && reasons.len() > 1 && mid == sv(&rec_model, "id") {
        Some(reasons[1..].join(" "))
    } else {
        let fit = sv(&m, "fit");
        (!fit.is_empty() && fit != "strong").then(|| t.trv(if fit == "fair" { "ail.langFair" } else { "ail.langWeak" }, &[("name", &mname), ("lang", &lang_label(t, &local_lang(t)))]))
    };
    let warn = warn.map(|w| view! { <p class="ai-note warn">{w}</p> });
    let smaller = (!fits).then(|| {
        let rid = sv(&rec_model, "id");
        let rname = sv(&rec_model, "name");
        view! {
            <div class="ai-offer">
                <p>{t.trv("ail.needMem", &[("name", &mname), ("level", &level_name(t, &lvl).to_lowercase())])}</p>
                <div class="actions"><button type="button" class="btn" on:click=move |_| pick(t, &rid)>{t.trv("ail.useInstead", &[("name", &rname)])}</button></div>
            </div>
        }
    });
    let upgrade = rec.get("upgrade").filter(|u| u.is_object() && busy.is_empty()).and_then(|u| {
        let nx = core::POWER_LEVELS.iter().position(|l| *l == lvl).and_then(|i| core::POWER_LEVELS.get(i + 1)).copied()?;
        Some(view! {
            <div class="ai-offer">
                <p>{t.trv("ail.upgrade", &[("name", &sv(u, "name")), ("size", &gb(fv(u, "sizeBytes"))), ("level", &level_name(t, nx).to_lowercase())])}</p>
                <div class="actions"><button type="button" class="btn" on:click=move |_| set_level(t, nx)>{t.trv("ail.raise", &[("level", &level_name(t, nx).to_lowercase())])}</button></div>
            </div>
        })
    });
    let license = (!inst).then(|| m.get("license").filter(|l| l.is_object()).cloned()).flatten().map(|l| {
        let url = sv(&l, "url");
        let ok_url = url.starts_with("https://");
        let parts: Vec<String> = i18n::t(&t.lang.get(), "ail.license", &[("link", "\u{1}")]).split('\u{1}').map(String::from).collect();
        view! {
            <p class="ai-note">
                {parts.first().cloned().unwrap_or_default()}
                {if ok_url { view! { <a href=url target="_blank" rel="noopener noreferrer">{sv(&l, "name")}</a> }.into_any() } else { view! { <span>{sv(&l, "name")}</span> }.into_any() }}
                {parts.get(1).cloned().unwrap_or_default()}
            </p>
        }
    });
    let progress = (busy == "install").then(|| {
        view! {
            <div role="progressbar" aria-label=t.tr("ail.dlAria") aria-valuemin="0" aria-valuemax="100" aria-valuenow=move || progress_pct(t).to_string()>
                <div class="ai-bar"><i style=move || format!("width:{}%", progress_pct(t))></i></div>
                <p class="ai-note">{move || progress_msg(t)}</p>
            </div>
        }
    });
    let loading_note = (busy == "start").then(|| view! { <p class="ai-note" role="status">{t.tr("ail.loadingModel")}</p> });
    let size = fv(&m, "sizeBytes");
    let running = s.status.get().is_some_and(|x| x.get("running") == Some(&json!(true)));
    let actions = view! {
        <div class="actions">
            {if busy == "install" {
                view! { <button type="button" class="btn" on:click=move |_| cancel_dl()>{t.tr("ail.cancelDl")}</button> }.into_any()
            } else if !inst {
                view! { <button type="button" class="btn primary" disabled=!(fits && busy.is_empty()) on:click=move |_| install(t)>{t.trv("ail.dlBtn", &[("name", &mname), ("size", &gb(size))])}</button> }.into_any()
            } else {
                ().into_any()
            }}
            <button type="button" class="btn primary" disabled=!(inst && fits && busy.is_empty()) on:click=move |_| start(t)>{if busy == "start" { t.tr("ail.starting") } else { t.tr("ail.startBtn") }}</button>
            {(running && busy.is_empty()).then(|| view! { <button type="button" class="btn" on:click=move |_| stop(t)>{t.tr("ail.stopAi")}</button> })}
            {(inst && busy.is_empty()).then(|| view! { <button type="button" class="btn quiet danger" on:click=move |_| remove(t)>{t.tr("ail.deleteModel")}</button> })}
        </div>
    };
    let all: Vec<Value> = rec.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let (usable, huge): (Vec<Value>, Vec<Value>) = all.into_iter().partition(|x| x.get("tooBig") != Some(&json!(true)));
    let list = usable
        .into_iter()
        .map(|x| {
            let id = sv(&x, "id");
            let on = id == mid;
            let line = format!("{} · {} · {}", sv(&x, "params"), gb(fv(&x, "sizeBytes")), if x.get("fits") == Some(&json!(true)) || x.get("fits").is_none() { t.tr("ail.fits") } else { t.tr("ail.noFit") });
            view! {
                <li>
                    <button type="button" class="ai-course-card" aria-pressed=if on { "true" } else { "false" } disabled=!busy.is_empty() on:click=move |_| pick(t, &id)>
                        <strong>{sv(&x, "name")}</strong>
                        <span class="sub">{line}</span>
                        <span class="sub">{sv(&x, "line")}</span>
                    </button>
                </li>
            }
        })
        .collect_view();
    let toobig = (!huge.is_empty()).then(|| {
        view! {
            <div class="ai-toobig">
                <h4>{t.tr("ail.tooBig")}</h4>
                <p class="ai-note">{t.tr("ail.tooBigNote")}</p>
                <ul class="ai-courses">
                    {huge
                        .into_iter()
                        .map(|x| view! { <li class="ai-course-card ai-card-off"><strong>{sv(&x, "name")}</strong><span class="sub">{format!("{} · {}", sv(&x, "params"), t.tr("ail.tooBig"))}</span><span class="sub">{t.trv("ail.needs", &[("x", &sv(&x, "needs"))])}</span></li> })
                        .collect_view()}
                </ul>
            </div>
        }
    });
    view! {
        {head}
        <div class="ai-model"><strong>{sv(&m, "name")}</strong>" "<span class="sub">{t.trv("ail.download", &[("size", &gb(size))])}</span><p>{sv(&m, "line")}</p></div>
        {why} {warn} {smaller} {upgrade} {license} {progress} {loading_note} {actions}
        <div class="ai-models"><h4>{t.tr("ail.another")}</h4><ul class="ai-courses">{list}</ul>{toobig}</div>
    }
    .into_any()
}

fn progress_pct(t: Tutor) -> u32 {
    t.setup.progress.get().map_or(0, |(_, d, tot)| if tot > 0.0 { (d / tot * 100.0).round().clamp(0.0, 100.0) as u32 } else { 0 })
}

fn progress_msg(t: Tutor) -> String {
    match t.setup.progress.get() {
        None => t.tr("ail.dlStart"),
        Some((engine, d, tot)) => {
            let amount = if tot > 0.0 { t.trv("ail.ofSize", &[("done", &gb(d)), ("total", &gb(tot))]) } else { gb(d) };
            t.trv(if engine { "ail.dlEngine" } else { "ail.dlModel" }, &[("amount", &amount)])
        }
    }
}

fn set_level(t: Tutor, k: &str) {
    if !core::POWER_LEVELS.contains(&k) || !t.setup.busy.get_untracked().is_empty() {
        return;
    }
    t.setup.level.set(k.to_string());
    t.setup.lerr.set(String::new());
    load_local(t, true);
}

fn pick(t: Tutor, id: &str) {
    let s = t.setup;
    if !s.busy.get_untracked().is_empty() {
        return;
    }
    let Some(rec) = s.rec.get_untracked() else { return };
    let Some(m) = rec.get("models").and_then(Value::as_array).and_then(|l| l.iter().find(|x| sv(x, "id") == id)).cloned() else { return };
    let lvl = level_name(t, &cur_level(t)).to_lowercase();
    if m.get("tooBig") == Some(&json!(true)) {
        return s.lerr.set(t.trv("ail.errTooBig", &[("name", &sv(&m, "name"))]));
    }
    if m.get("fits") == Some(&json!(false)) {
        return s.lerr.set(t.trv("ail.errNeedMem", &[("name", &sv(&m, "name")), ("level", &lvl)]));
    }
    s.pick.set(Some(id.to_string()));
    s.lerr.set(String::new());
}

fn cancel_dl() {
    spawn_local(async {
        let _ = bridge::call("ai.local", "cancel", None).await;
    });
}

fn install(t: Tutor) {
    let s = t.setup;
    let Some(m) = chosen(t) else { return };
    if !s.busy.get_untracked().is_empty() || m.get("fits") == Some(&json!(false)) {
        return;
    }
    s.busy.set("install");
    s.lerr.set(String::new());
    s.progress.set(None);
    let (id, size, level, lang) = (sv(&m, "id"), fv(&m, "sizeBytes"), cur_level(t), t.lang.get_untracked());
    spawn_local(async move {
        let blocked = limit_check(&lang, size).await;
        let r = if blocked.is_empty() { bridge::call("ai.local", "install", Some(&json!({ "modelId": id, "level": level }))).await.map(|_| ()) } else { Err(bridge::BridgeError { kind: "bad".into(), message: blocked, suggestion: None }) };
        if let Err(e) = r {
            s.lerr.set(if e.kind == "cancelled" { t.tr("ail.paused") } else { err_text(t, e) });
        }
        refresh_status(t).await;
        s.busy.set("");
        s.progress.set(None);
    });
}

fn start(t: Tutor) {
    let s = t.setup;
    let Some(m) = chosen(t) else { return };
    let id = sv(&m, "id");
    if !s.busy.get_untracked().is_empty() || m.get("fits") == Some(&json!(false)) || !installed(t, &id) {
        return;
    }
    let lvl = cur_level(t);
    s.busy.set("start");
    s.lerr.set(String::new());
    spawn_local(async move {
        match bridge::call("ai.local", "start", Some(&json!({ "modelId": id, "level": lvl }))).await {
            Ok(_) => {
                let mut st = t.settings.get_untracked();
                (st.source, st.local_model, st.level) = ("local".into(), id, lvl);
                t.save_settings(st);
                s.level.set(String::new());
                s.busy.set("");
                s.progress.set(None);
                t.tab.set(None);
                t.err.set(String::new());
                t.screen.set(Screen::New);
            }
            Err(e) => {
                s.busy.set("");
                s.lerr.set(err_text(t, e));
                refresh_status(t).await;
            }
        }
    });
}

fn remove(t: Tutor) {
    let s = t.setup;
    let Some(m) = chosen(t) else { return };
    if !s.busy.get_untracked().is_empty() {
        return;
    }
    let id = sv(&m, "id");
    s.busy.set("remove");
    spawn_local(async move {
        match bridge::call("ai.local", "remove", Some(&json!({ "modelId": id }))).await {
            Ok(_) => {
                let mut st = t.settings.get_untracked();
                if st.local_model == id {
                    st.local_model.clear();
                    t.save_settings(st);
                }
            }
            Err(e) => s.lerr.set(err_text(t, e)),
        }
        refresh_status(t).await;
        s.busy.set("");
    });
}

fn stop(t: Tutor) {
    let s = t.setup;
    if !s.busy.get_untracked().is_empty() {
        return;
    }
    spawn_local(async move {
        if let Err(e) = bridge::call("ai.local", "stop", None).await {
            s.lerr.set(err_text(t, e));
        }
        refresh_status(t).await;
    });
}

// ---------- command-line tools ----------

fn load_cli(t: Tutor, force: bool) {
    let s = t.setup;
    if (s.cli_loading.get_untracked() || s.tools.get_untracked().is_some()) && !force {
        return;
    }
    if !bridge::has("ai.cli", &["detect"]) {
        return;
    }
    s.cli_loading.set(true);
    s.cli_err.set(String::new());
    spawn_local(async move {
        match bridge::call("ai.cli", "detect", None).await {
            Ok(v) => s.tools.set(Some(v.as_array().cloned().unwrap_or_default())),
            Err(e) => {
                s.tools.set(Some(vec![]));
                s.cli_err.set(err_text(t, e));
            }
        }
        s.cli_loading.set(false);
    });
}

fn cli_panel(t: Tutor) -> impl IntoView {
    let s = t.setup;
    view! {
        <div class="panel ai-panel">
            <div class="panel-b ai-form">
                <h3>{move || t.tr("aic.title")}</h3>
                <p class="ai-note">{move || t.tr("aic.intro")}</p>
                <div class="err" role="alert">{move || s.cli_err.get()}</div>
                {move || match s.tools.get() {
                    None => view! { <p class="ai-note" role="status">{t.tr("aic.looking")}</p> }.into_any(),
                    Some(list) => {
                        view! {
                            <ul class="ai-tools">
                                {list
                                    .into_iter()
                                    .map(|x| {
                                        let (id, ok) = (sv(&x, "id"), x.get("found") == Some(&json!(true)));
                                        let name = { let n = sv(&x, "name"); if n.is_empty() { id.clone() } else { n } };
                                        let ver = sv(&x, "version");
                                        let badge = if ok { format!("{}{}", t.tr("aic.found"), if ver.is_empty() { String::new() } else { format!(" · {ver}") }) } else { t.tr("aic.notFound") };
                                        let data = t.tr(match sv(&x, "dataGoes").as_str() { "local" => "aic.dataLocal", "cloud" => "aic.dataCloud", _ => "aic.dataDepends" });
                                        let tip = if ok { sv(&x, "login") } else { sv(&x, "install") };
                                        let (pid, use_name) = (id.clone(), name.clone());
                                        view! {
                                            <li class="ai-tool">
                                                <div class="ai-tool-h"><strong>{name}</strong>" "<span class=if ok { "ai-badge ok" } else { "ai-badge" }>{badge}</span></div>
                                                <p class="ai-note">{data}</p>
                                                <p class="ai-note">{tip}</p>
                                                <button type="button" class=if ok { "btn primary" } else { "btn" } disabled=!ok on:click=move |_| pick_cli(t, &pid)>{t.trv("aic.use", &[("name", &use_name)])}</button>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                        }
                        .into_any()
                    }
                }}
                <div class="actions"><button type="button" class="btn" disabled=move || s.cli_loading.get() on:click=move |_| load_cli(t, true)>{move || t.tr("aic.again")}</button></div>
            </div>
        </div>
    }
}

fn pick_cli(t: Tutor, id: &str) {
    let found = t.setup.tools.get_untracked().unwrap_or_default().iter().any(|x| sv(x, "id") == id && x.get("found") == Some(&json!(true)));
    if !found {
        return;
    }
    let mut st = t.settings.get_untracked();
    (st.source, st.cli_id) = ("cli".into(), id.to_string());
    t.save_settings(st);
    t.tab.set(None);
    t.err.set(String::new());
    t.screen.set(Screen::New);
}
