//! Backup and restore: everything the planner holds in one file. AI keys are never put in it. The first part is plain
//! logic, tested natively; the card in Settings and the saving are below it.

use crate::ai_core::{self, Course};
use crate::aitutor::Tutor;
use crate::app::Theme;
use crate::bridge;
use crate::i18n;
use crate::model::{self, State};
use crate::prefs::Prefs;
use crate::screens::{new_id, today, Ctx};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// A planner file is small; anything bigger than this is not one.
const MAX_BYTES: usize = 20_000_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Restored {
    pub state: State,
    pub courses: Vec<Course>,
    pub prefs: Prefs,
    pub theme: String,
    pub lang: String,
}

pub fn pack(state: &State, courses: &[Course], prefs: &Prefs, theme: &str, lang: &str) -> String {
    json!({ "app": "study-desk", "v": 1, "planner": state, "courses": courses, "prefs": prefs, "theme": theme, "lang": lang }).to_string()
}

/// Reads a backup file. Everything in it goes through the same checks as saved data. The error is a translation key.
pub fn unpack(text: &str, id: &mut dyn FnMut() -> String) -> Result<Restored, &'static str> {
    let bad = "bk.errFile";
    if text.len() > MAX_BYTES {
        return Err(bad);
    }
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| bad)?;
    if v.get("app") != Some(&json!("study-desk")) || v.get("v") != Some(&json!(1)) || !v.get("planner").is_some_and(Value::is_object) {
        return Err(bad);
    }
    let text_of = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    Ok(Restored {
        state: model::normalize(v.get("planner"), id),
        courses: ai_core::courses_from(v.get("courses"), id),
        prefs: Prefs::cleaned(v.get("prefs")),
        theme: text_of("theme"),
        lang: text_of("lang"),
    })
}

// ---------- browser part ----------

/// Saves the file: the phone asks where (and says whether it did), elsewhere it is downloaded.
async fn save_file(name: String, text: String) -> Option<&'static str> {
    if bridge::has_plugin("Backup", &["save"]) {
        let r = bridge::call_plugin("Backup", "save", Some(&json!({ "name": name, "text": text }))).await;
        return match r {
            Ok(v) if v.get("saved") == Some(&json!(true)) => Some("bk.saved"),
            Ok(_) => None,
            Err(_) => Some("bk.errSave"),
        };
    }
    let done = (|| {
        let parts = js_sys::Array::of1(&text.as_str().into());
        let options = web_sys::BlobPropertyBag::new();
        options.set_type("application/json");
        let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &options).ok()?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).ok()?;
        let a: web_sys::HtmlAnchorElement = web_sys::window()?.document()?.create_element("a").ok()?.dyn_into().ok()?;
        a.set_href(&url);
        a.set_download(&name);
        a.click();
        set_timeout(move || drop(web_sys::Url::revoke_object_url(&url)), std::time::Duration::from_secs(60));
        Some(())
    })();
    done.is_none().then_some("bk.errSave")
}

/// The Settings card: save a backup, or bring one back (after asking, because it replaces what is there).
pub(crate) fn card(c: Ctx, theme: RwSignal<Theme>, ai: Tutor) -> impl IntoView {
    let msg: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let pending: RwSignal<Option<Restored>> = RwSignal::new(None);
    let save = move |_| {
        msg.set(None);
        let text = pack(&c.state.get_untracked(), &ai.courses.get_untracked(), &c.prefs.get_untracked(), theme.get_untracked().stored(), &c.lang.get_untracked());
        let name = format!("study-desk-backup-{}.json", today());
        spawn_local(async move { msg.set(save_file(name, text).await) });
    };
    let pick = move |e: leptos::ev::Event| {
        let Some(input) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) else { return };
        let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
        input.set_value(""); // picking the same file again must work
        msg.set(None);
        spawn_local(async move {
            let text = if file.size() > MAX_BYTES as f64 { None } else { JsFuture::from(file.text()).await.ok().and_then(|v| v.as_string()) };
            match unpack(&text.unwrap_or_default(), &mut new_id) {
                Ok(r) => pending.set(Some(r)),
                Err(k) => msg.set(Some(k)),
            }
        });
    };
    let restore = move |_| {
        let Some(r) = pending.get_untracked() else { return };
        pending.set(None);
        if !ai.save_courses(r.courses) {
            msg.set(Some("bk.errSpace"));
            return;
        }
        c.state.set(r.state);
        c.prefs.set(r.prefs);
        theme.set(Theme::parse(&r.theme));
        msg.set(Some("bk.restored"));
        // last, because a new language draws this screen again
        if i18n::is_known(&r.lang) && r.lang != c.lang.get_untracked() {
            c.lang.set(r.lang);
        }
    };
    // a phone's file picker greys out .json files it does not know the type of
    let accept = (!bridge::native_phone()).then_some(".json,application/json");
    view! {
        <section class="card">
            <h2>{c.t("bk.title")}</h2>
            <p class="muted">{c.t("bk.sub")}</p>
            <button type="button" class="btn primary" on:click=save>{c.t("bk.save")}</button>
            <label class="field file-pick">
                <span>{c.t("bk.restore")}</span>
                <input type="file" accept=accept on:change=pick />
            </label>
            {move || pending.get().map(|r| {
                let n = (r.state.events.len() + r.state.tasks.len()).to_string();
                view! {
                    <div class="note-bar" role="alertdialog">
                        <p>{c.tv("bk.confirm", &[("n", &n)])}</p>
                        <button type="button" class="btn small danger" on:click=restore>{c.t("bk.yes")}</button>
                        " "
                        <button type="button" class="btn small" on:click=move |_| pending.set(None)>{c.t("common.cancel")}</button>
                    </div>
                }
            })}
            <p class="muted" role="status">{move || msg.get().map(|k| c.t(k))}</p>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> String {
        "gen".into()
    }

    #[test]
    fn a_backup_comes_back_as_it_was() {
        let mut state = model::normalize(
            Some(&json!({
                "events":[{"id":"e1","type":"exam","title":"Mid","course":"Math","date":"2027-01-01","score":70,"max":100,"weight":40,"subs":[{"t":"read","done":true}]}],
                "classes":[{"id":"c1","course":"Math","day":0,"start":"09:00"}],
                "sessions":[{"id":"s1","date":"2027-01-02","course":"Math","minutes":25}]
            })),
            &mut id,
        );
        state.add_link("l1".into(), "Site", "https://example.com").unwrap();
        let prefs = Prefs { pass: 60, ..Prefs::default() };
        let back = unpack(&pack(&state, &[], &prefs, "dark", "tr"), &mut id).unwrap();
        assert_eq!(back, Restored { state, courses: vec![], prefs, theme: "dark".into(), lang: "tr".into() });
    }

    #[test]
    fn other_files_are_refused() {
        for text in ["", "[]", "{}", r#"{"app":"study-desk","v":2,"planner":{}}"#, r#"{"app":"study-desk","v":1,"planner":[]}"#] {
            assert_eq!(unpack(text, &mut id), Err("bk.errFile"), "{text}");
        }
        assert!(unpack("\u{feff}{\"app\":\"study-desk\",\"v\":1,\"planner\":{}}", &mut id).is_ok());
    }
}
