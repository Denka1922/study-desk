//! The "a new version is ready" notice (only the program offers `window.studyDesk.updates`).

use crate::{bridge, i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use std::time::Duration;

const SKIP: &str = "sd-update-skip";

#[derive(Clone, PartialEq)]
struct Found {
    current: String,
    latest: String,
    url: String,
}

fn store() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

pub fn notice(lang: RwSignal<String>) -> impl IntoView {
    let found: RwSignal<Option<Found>> = RwSignal::new(None);
    if bridge::has("updates", &["check"]) {
        set_timeout(
            move || {
                spawn_local(async move {
                    let Ok(r) = bridge::call("updates", "check", None).await else { return };
                    let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                    let f = Found { current: s("current"), latest: s("latest"), url: s("url") };
                    let skipped = store().and_then(|st| st.get_item(SKIP).ok().flatten()).unwrap_or_default();
                    if r.get("available") == Some(&Value::Bool(true)) && !f.latest.is_empty() && f.url.starts_with("https://") && skipped != f.latest {
                        found.set(Some(f));
                    }
                });
            },
            Duration::from_millis(2500),
        );
    }
    move || {
        found.get().map(|f| {
            let t = move |key: &'static str, f: &Found| i18n::t(&lang.get(), key, &[("version", &f.latest), ("latest", &f.latest), ("current", &f.current)]);
            let (a, b, c) = (f.clone(), f.clone(), f.clone());
            let version = f.latest.clone();
            view! {
                <div class="overlay">
                    <div class="modal" role="dialog" aria-modal="true" aria-labelledby="up-title">
                        <h2 id="up-title">{move || t("upd.title", &a)}</h2>
                        <p class="muted">{move || t("upd.body", &b)}</p>
                        <div class="actions">
                            <a class="btn primary" href=f.url.clone() target="_blank" rel="noopener" on:click=move |_| found.set(None)>{move || i18n::t(&lang.get(), "upd.now", &[])}</a>
                            <button
                                class="btn"
                                type="button"
                                on:click=move |_| {
                                    if let Some(st) = store() {
                                        let _ = st.set_item(SKIP, &version);
                                    }
                                    found.set(None);
                                }
                            >
                                {move || t("upd.stay", &c)}
                            </button>
                        </div>
                    </div>
                </div>
            }
        })
    }
}
