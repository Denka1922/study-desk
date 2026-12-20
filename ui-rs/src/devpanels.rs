//! Settings cards that need the computer program: disk use, the program's folders and live meters.
//! They only appear when `window.studyDesk.settings` exists (see `bridge.rs`); otherwise Settings shows the same note the classic page does.

use crate::bridge;
use crate::device::{self, Info, Meters, Usage, GROUPS};
use crate::i18n;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;
use std::time::Duration;

/// True in the Windows and Mac program (and the Tauri build), false in a plain browser or on the phone.
pub fn available() -> bool {
    bridge::has("settings", &["storage", "meters", "filesInfo"])
}

fn tr(lang: RwSignal<String>, key: &str, vars: &[(&str, &str)]) -> String {
    i18n::t(&lang.get(), key, vars)
}

fn note(lang: RwSignal<String>, key: &'static str) -> impl IntoView {
    view! { <section class="card"><p class="muted" role="status">{move || tr(lang, key, &[])}</p></section> }
}

fn head(lang: RwSignal<String>, title: &'static str, sub: &'static str) -> impl IntoView {
    view! {
        <h2>{move || tr(lang, title, &[])}</h2>
        <p class="muted">{move || tr(lang, sub, &[])}</p>
    }
}

// ---------- Storage ----------

pub fn storage(lang: RwSignal<String>) -> impl IntoView {
    let usage: RwSignal<Option<Result<Usage, ()>>> = RwSignal::new(None);
    let confirm: RwSignal<Option<String>> = RwSignal::new(None);
    let removing = RwSignal::new(String::new());
    let load = move || {
        spawn_local(async move {
            let r = bridge::call("settings", "storage", None).await.ok().and_then(|v| serde_json::from_value::<Usage>(v).ok()).ok_or(());
            usage.set(Some(r));
            removing.set(String::new());
        })
    };
    load();
    let remove = move |id: String| {
        if !removing.get_untracked().is_empty() {
            return;
        }
        removing.set(id.clone());
        confirm.set(None);
        spawn_local(async move {
            let _ = bridge::call("settings", "removeStorage", Some(&json!({ "id": id }))).await;
            load();
        });
    };

    let row = move |i: device::Item| {
        let (id, title, size) = (i.id.clone(), i.title.clone(), device::size(i.bytes));
        let removable = i.removable;
        let action = {
            let (id, title, size) = (id.clone(), title.clone(), size.clone());
            move || {
                if !removable {
                    return view! { <span class="muted">{tr(lang, "st.shared", &[])}</span> }.into_any();
                }
                if removing.get() == id {
                    return view! { <span class="muted">{tr(lang, "st.removing", &[])}</span> }.into_any();
                }
                if confirm.get().as_deref() == Some(id.as_str()) {
                    let go = id.clone();
                    return view! {
                        <span class="ask">
                            {tr(lang, "st.confirm", &[("name", &title), ("size", &size)])}
                            <button type="button" class="btn small danger" on:click=move |_| remove(go.clone())>{tr(lang, "st.confirmYes", &[])}</button>
                            <button type="button" class="btn small" on:click=move |_| confirm.set(None)>{tr(lang, "common.cancel", &[])}</button>
                        </span>
                    }
                    .into_any();
                }
                let ask = id.clone();
                view! {
                    <button type="button" class="btn small quiet" aria-label=tr(lang, "st.removeAria", &[("name", &title)]) on:click=move |_| confirm.set(Some(ask.clone()))>
                        {tr(lang, "st.remove", &[])}
                    </button>
                }
                .into_any()
            }
        };
        view! { <li class="st-item"><span class="t"><strong>{title}</strong><span class="course">{size}</span></span>{action}</li> }
    };

    let body = move || match usage.get() {
        None => view! { <section class="card"><p class="muted">{tr(lang, "pf.reading", &[])}</p></section> }.into_any(),
        Some(Err(())) => note(lang, "st.error").into_any(),
        Some(Ok(u)) => {
            let used = u.used_bytes;
            let summary = match u.free_bytes {
                Some(f) => tr(lang, "st.summary", &[("used", &device::size(used)), ("free", &device::size(f))]),
                None => tr(lang, "st.summaryNoDisk", &[("used", &device::size(used))]),
            };
            let present: Vec<&str> = GROUPS.iter().copied().filter(|g| u.group_bytes(g) > 0.0).collect();
            let bar = (used > 0.0).then(|| {
                let parts = present.iter().map(|g| view! { <i class=format!("g-{g}") style=format!("width:{}%", u.group_bytes(g) / used * 100.0)></i> }).collect_view();
                let legend = present
                    .iter()
                    .map(|g| view! { <span><b class=format!("g-{g}")></b>{tr(lang, &format!("st.group.{g}"), &[])}" "<span class="mono">{device::size(u.group_bytes(g))}</span></span> })
                    .collect_view();
                view! { <div class="st-seg" role="img" aria-label=summary.clone()>{parts}</div><div class="st-legend">{legend}</div> }
            });
            let groups = present
                .iter()
                .map(|g| {
                    let rows = u.items.iter().filter(|i| i.group == *g).cloned().map(row).collect_view();
                    view! { <section class="card"><h3>{tr(lang, &format!("st.group.{g}"), &[])}</h3><ul class="agenda">{rows}</ul></section> }
                })
                .collect_view();
            let empty = u.items.is_empty().then(|| view! { <section class="card"><p class="muted">{tr(lang, "st.empty", &[])}</p></section> });
            view! {
                <section class="card">
                    {head(lang, "st.title", "st.sub")}
                    <p class="st-sum">{summary.clone()}</p>
                    {bar}
                </section>
                {empty}
                {groups}
            }
            .into_any()
        }
    };

    view! { {body} {limit_card(lang, usage)} }
}

/// "Do not start a download past this size". The classic page checks it before every model or voice download.
fn limit_card(lang: RwSignal<String>, usage: RwSignal<Option<Result<Usage, ()>>>) -> impl IntoView {
    let shown = |g: f64| if g > 0.0 { g.to_string() } else { String::new() };
    let text = RwSignal::new(shown(bridge::limit_gb()));
    let msg = RwSignal::new(None::<&'static str>);
    let save = move |_| match device::parse_limit(&text.get_untracked()) {
        Ok(None) => {
            bridge::set_limit_gb(0.0);
            msg.set(Some("st.limit.cleared"));
        }
        Ok(Some(g)) => {
            bridge::set_limit_gb(g);
            msg.set(Some("st.limit.saved"));
        }
        Err(_) => msg.set(Some("st.limit.bad")),
    };
    let status = move || {
        if let Some(k) = msg.get() {
            return tr(lang, k, &[]);
        }
        let lim = bridge::limit_gb();
        match usage.get() {
            Some(Ok(u)) if lim > 0.0 => tr(lang, "st.limit.status", &[("limit", &device::size(lim * 1_073_741_824.0)), ("used", &device::size(u.used_bytes))]),
            _ => String::new(),
        }
    };
    view! {
        <section class="card">
            <h3>{move || tr(lang, "st.limit.title", &[])}</h3>
            <p class="muted">{move || tr(lang, "st.limit.desc", &[])}</p>
            <div class="form-grid">
                <label class="field">
                    <span>{move || tr(lang, "st.limit.label", &[])}</span>
                    <input type="text" inputmode="decimal" maxlength="7" autocomplete="off" prop:value=move || text.get() on:input=move |e| text.set(event_target_value(&e)) />
                </label>
            </div>
            <button type="button" class="btn" on:click=save>{move || tr(lang, "st.limit.save", &[])}</button>
            <p class="muted" role="status">{status}</p>
        </section>
    }
}

// ---------- Study Desk's own folders ----------

pub fn files(lang: RwSignal<String>) -> impl IntoView {
    let info: RwSignal<Option<Result<Info, ()>>> = RwSignal::new(None);
    let problem = RwSignal::new(false);
    spawn_local(async move {
        let r = bridge::call("settings", "filesInfo", None).await.ok().and_then(|v| serde_json::from_value::<Info>(v).ok()).filter(|i| !i.folders.is_empty()).ok_or(());
        info.set(Some(r));
    });
    let open = move |id: String| {
        problem.set(false);
        spawn_local(async move {
            if bridge::call("settings", "openFolder", Some(&json!({ "id": id }))).await.is_err() {
                problem.set(true);
            }
        });
    };
    move || match info.get() {
        None => view! { <section class="card"><p class="muted">{tr(lang, "pf.reading", &[])}</p></section> }.into_any(),
        Some(Err(())) => note(lang, "fl.error").into_any(),
        Some(Ok(i)) => {
            let rows = i
                .folders
                .iter()
                .map(|f| {
                    let (id, name) = (f.id.clone(), tr(lang, &format!("fl.folder.{}", f.id), &[]));
                    view! {
                        <li class="st-item">
                            <span class="t"><strong>{name.clone()}</strong><span class="course">{device::size(f.bytes)}</span><code class="st-path">{f.path.clone()}</code></span>
                            <button type="button" class="btn small" aria-label=tr(lang, "fl.openAria", &[("name", &name)]) on:click=move |_| open(id.clone())>{tr(lang, "fl.open", &[])}</button>
                        </li>
                    }
                })
                .collect_view();
            view! {
                <section class="card">
                    {head(lang, "fl.title", "fl.sub")}
                    <dl class="st-kv">
                        <div><dt>{tr(lang, "fl.version", &[])}</dt><dd>{i.version.clone()}</dd></div>
                        <div><dt>{tr(lang, "fl.system", &[])}</dt><dd>{i.system_line()}</dd></div>
                    </dl>
                    <ul class="agenda">{rows}</ul>
                    <p class="muted">{tr(lang, "fl.note", &[])}</p>
                    {move || problem.get().then(|| view! { <p class="err" role="status">{tr(lang, "fl.openError", &[])}</p> })}
                </section>
            }
            .into_any()
        }
    }
}

// ---------- Live meters ----------

fn meter(lang: RwSignal<String>, label: String, pct: Option<u32>, detail: String) -> impl IntoView {
    let aria = pct.map(|p| tr(lang, "pf.aria", &[("name", &label), ("pct", &p.to_string())]));
    view! {
        <div class="meter">
            <div class="m-top"><h3>{label}</h3><span class="mono">{pct.map_or("–".to_string(), |p| format!("{p}%"))}</span></div>
            {pct.map(|p| view! { <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow=p aria-label=aria><i style=format!("width:{}%", p.min(100))></i></div> })}
            <p class="muted">{detail}</p>
        </div>
    }
}

pub fn performance(lang: RwSignal<String>) -> impl IntoView {
    let meters: RwSignal<Option<Meters>> = RwSignal::new(None);
    let failed = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let tick = move || {
        let hidden = web_sys::window().and_then(|w| w.document()).is_some_and(|d| d.hidden());
        if busy.get_untracked() || hidden {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match bridge::call("settings", "meters", None).await.ok().and_then(|v| serde_json::from_value::<Meters>(v).ok()) {
                Some(m) => {
                    meters.set(Some(m));
                    failed.set(false);
                }
                None if meters.get_untracked().is_none() => failed.set(true),
                None => {}
            }
            busy.set(false);
        });
    };
    tick();
    // a reading every 1.5 seconds while this tab is open
    if let Ok(h) = set_interval_with_handle(tick, Duration::from_millis(1500)) {
        on_cleanup(move || h.clear());
    }
    move || match meters.get() {
        None if failed.get() => note(lang, "pf.error").into_any(),
        None => view! { <section class="card"><p class="muted">{tr(lang, "pf.reading", &[])}</p></section> }.into_any(),
        Some(m) => {
            let g = &m.gpu;
            let gpu_detail = if g.available {
                let vram = match (g.vram_used_bytes, g.vram_total_bytes) {
                    (u, Some(t)) if t > 0.0 => tr(lang, "pf.vram", &[("used", &device::size(u.unwrap_or(0.0))), ("total", &device::size(t))]),
                    _ => String::new(),
                };
                [g.name.clone(), vram].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
            } else {
                let why = tr(lang, if g.reason == "mac" { "pf.gpuMac" } else { "pf.gpuUnreadable" }, &[]);
                if g.name.is_empty() { why } else { format!("{} · {why}", g.name) }
            };
            let ram_detail = tr(lang, "pf.ramDetail", &[("used", &device::size(m.ram.used_bytes)), ("total", &device::size(m.ram.total_bytes))]);
            let cpu_detail = tr(lang, "pf.cpuDetail", &[("cores", &m.cpu.cores.to_string())]);
            let app_line = tr(lang, "pf.appDetail", &[("ram", &device::size(m.app.ram_bytes)), ("cpu", &m.app.cpu_pct.to_string())]);
            view! {
                <section class="card">
                    {head(lang, "pf.title", "pf.sub")}
                    {meter(lang, tr(lang, "pf.ram", &[]), m.ram.pct, ram_detail)}
                    {meter(lang, tr(lang, "pf.cpu", &[]), m.cpu.pct, cpu_detail)}
                    {meter(lang, tr(lang, "pf.gpu", &[]), if g.available { g.pct } else { None }, gpu_detail)}
                    <div class="meter"><div class="m-top"><h3>{tr(lang, "pf.app", &[])}</h3></div><p class="muted">{app_line}</p></div>
                    <p class="muted">{tr(lang, "pf.tip", &[])}</p>
                </section>
            }
            .into_any()
        }
    }
}
