//! "A new version is ready": asks for the newest release, and has the program around the page fetch and open it.
//! The desktop program answers through `window.studyDesk.updates`, the phone app through Capacitor; a plain browser does neither.
//! The program checks the download against the release's SHA-256 before anything is installed.

use crate::{bridge, i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::time::Duration;

const API: &str = "https://api.github.com/repos/Denka1922/study-desk/releases/latest";
const PAGE: &str = "https://github.com/Denka1922/study-desk/releases/latest";
/// When "Later" was pressed, in milliseconds. The notice stays away for a day.
const LATER: &str = "sd-update-later";
const DAY: f64 = 86_400_000.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub latest: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// `1.1.0`, `v1.1.0` and `1.1.0-beta.1` all read as (1, 1, 0). Anything else is not a version.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let t = text.trim().trim_start_matches(['v', 'V']);
    let mut parts = t.split(['-', '+']).next()?.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    parts.next().is_none().then_some((major, minor, patch))
}

/// What the installer for this system is called: its start and its end.
pub fn installer(platform: &str, arch: &str) -> Option<(&'static str, String)> {
    match platform {
        "android" => Some(("", ".apk".into())),
        "win32" => Some(("Study-Desk-Setup-", ".exe".into())),
        "darwin" => Some(("Study-Desk-", format!("-mac-{arch}.dmg"))),
        _ => None,
    }
}

/// The newest release, if it is newer than `current` and already carries the installer for this system.
pub fn find(release: &str, current: &str, (start, end): &(&str, String)) -> Option<Found> {
    let v: Value = serde_json::from_str(release).ok()?;
    if v["draft"] == true || v["prerelease"] == true {
        return None;
    }
    let tag = v["tag_name"].as_str()?;
    if parse_version(tag)? <= parse_version(current)? {
        return None;
    }
    let file = v["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.starts_with(start) && n.ends_with(end.as_str())))?;
    Some(Found {
        latest: tag.trim_start_matches(['v', 'V']).to_string(),
        url: file["browser_download_url"].as_str()?.to_string(),
        sha256: file["digest"].as_str()?.strip_prefix("sha256:")?.to_string(),
        size: file["size"].as_u64()?,
    })
}

/// True for a day after "Later". A stamp from the future (the clock was set back) does not count.
pub fn snoozed(stamp: Option<&str>, now: f64) -> bool {
    stamp.and_then(|s| s.parse::<f64>().ok()).is_some_and(|t| now >= t && now - t < DAY)
}

// ---------- browser part ----------

fn store() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// `Some(true)` in the phone app, `Some(false)` in the desktop program, `None` where nothing can install.
fn program() -> Option<bool> {
    if bridge::has("updates", &["latest", "install"]) {
        Some(false)
    } else {
        (bridge::native_phone() && bridge::has_plugin("AppUpdate", &["install"])).then_some(true)
    }
}

async fn look(phone: bool) -> Option<Found> {
    let current = env!("CARGO_PKG_VERSION");
    if phone {
        let opts = json!({ "method": "GET", "url": API, "headers": { "Accept": "application/vnd.github+json" }, "connectTimeout": 6000, "readTimeout": 12000 });
        let r = bridge::call_plugin("CapacitorHttp", "request", Some(&opts)).await.ok()?;
        if r["status"] != 200 {
            return None;
        }
        let body = match &r["data"] {
            Value::String(s) => s.clone(),
            data => data.to_string(),
        };
        find(&body, current, &installer("android", "")?)
    } else {
        let r = bridge::call("updates", "latest", None).await.ok()?;
        let name = installer(r["platform"].as_str()?, r["arch"].as_str()?)?;
        find(r["body"].as_str()?, current, &name)
    }
}

/// Fetches and opens the installer. The error is the text key to show.
async fn install(phone: bool, f: &Found) -> Result<(), &'static str> {
    let arg = json!({ "url": f.url, "sha256": f.sha256, "size": f.size });
    let done = if phone { bridge::call_plugin("AppUpdate", "install", Some(&arg)).await } else { bridge::call("updates", "install", Some(&arg)).await };
    done.map(|_| ()).map_err(|e| if e.message == "allow" { "upd.allow" } else { "upd.failed" })
}

pub fn notice(lang: RwSignal<String>) -> impl IntoView {
    let found: RwSignal<Option<Found>> = RwSignal::new(None);
    let busy = RwSignal::new(false);
    let trouble: RwSignal<Option<&'static str>> = RwSignal::new(None);
    let phone = program();
    if let Some(phone) = phone {
        set_timeout(
            move || {
                let later = store().and_then(|s| s.get_item(LATER).ok().flatten());
                if !snoozed(later.as_deref(), js_sys::Date::now()) {
                    spawn_local(async move { found.set(look(phone).await) });
                }
            },
            Duration::from_millis(2500),
        );
    }
    let text = move |key: &'static str| i18n::t(&lang.get(), key, &[]);
    move || {
        let (Some(f), Some(phone)) = (found.get(), phone) else { return None };
        let latest = f.latest.clone();
        Some(view! {
            <div class="overlay">
                <div class="modal" role="dialog" aria-modal="true" aria-labelledby="up-title">
                    <h2 id="up-title">{move || i18n::t(&lang.get(), "upd.title", &[("version", &latest)])}</h2>
                    <p class="muted">{move || i18n::t(&lang.get(), "upd.body", &[("current", env!("CARGO_PKG_VERSION"))])}</p>
                    {move || trouble.get().map(|key| view! {
                        <p role="alert">{move || text(key)}</p>
                        {(key == "upd.failed").then(|| view! { <p><a href=PAGE target="_blank" rel="noopener">{move || text("upd.page")}</a></p> })}
                    })}
                    <div class="actions">
                        <button
                            class="btn primary"
                            type="button"
                            disabled=move || busy.get()
                            on:click=move |_| {
                                let f = f.clone();
                                busy.set(true);
                                trouble.set(None);
                                spawn_local(async move {
                                    if let Err(key) = install(phone, &f).await {
                                        trouble.set(Some(key));
                                    }
                                    busy.set(false);
                                });
                            }
                        >
                            {move || text(if busy.get() { "upd.busy" } else { "upd.now" })}
                        </button>
                        <button
                            class="btn"
                            type="button"
                            disabled=move || busy.get()
                            on:click=move |_| {
                                if let Some(s) = store() {
                                    let _ = s.set_item(LATER, &js_sys::Date::now().to_string());
                                }
                                found.set(None);
                            }
                        >
                            {move || text("upd.later")}
                        </button>
                    </div>
                </div>
            </div>
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, extra: &str) -> String {
        let file = |name: &str| format!(r#"{{"name":"{name}","browser_download_url":"https://x/{name}","digest":"sha256:{name}hash","size":7}}"#);
        let files = ["Study-Desk-1.9.0-portable.exe", "Study-Desk-Setup-1.9.0.exe", "Study-Desk-1.9.0-mac-arm64.dmg", "Study-Desk-1.9.0-mac-x64.dmg", "v1.9.0.study.desk.apk"].map(file).join(",");
        format!(r#"{{"tag_name":"{tag}","assets":[{files}]{extra}}}"#)
    }

    fn file(platform: &str, arch: &str) -> Option<String> {
        find(&release("v1.9.0", ""), "1.3.1", &installer(platform, arch)?).map(|f| f.url.trim_start_matches("https://x/").to_string())
    }

    #[test]
    fn each_system_gets_its_own_installer() {
        assert_eq!(file("win32", "x64").as_deref(), Some("Study-Desk-Setup-1.9.0.exe"));
        assert_eq!(file("darwin", "arm64").as_deref(), Some("Study-Desk-1.9.0-mac-arm64.dmg"));
        assert_eq!(file("darwin", "x64").as_deref(), Some("Study-Desk-1.9.0-mac-x64.dmg"));
        assert_eq!(file("android", "").as_deref(), Some("v1.9.0.study.desk.apk"));
        assert_eq!(file("linux", "x64"), None);
    }

    #[test]
    fn only_a_newer_published_release_with_its_file_is_offered() {
        let apk = installer("android", "").unwrap();
        let f = find(&release("v1.10.0", ""), "1.9.0", &apk).unwrap();
        assert_eq!((f.latest.as_str(), f.sha256.as_str(), f.size), ("1.10.0", "v1.9.0.study.desk.apkhash", 7));
        for body in [release("v1.3.1", ""), release("v1.3.0", ""), release("nightly", ""), release("v2.0.0", r#","prerelease":true"#), release("v2.0.0", r#","draft":true"#), "<html>".into()] {
            assert_eq!(find(&body, "1.3.1", &apk), None, "{body}");
        }
        assert_eq!(find(r#"{"tag_name":"v2.0.0","assets":[]}"#, "1.3.1", &apk), None);
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(parse_version("v1.0.4"), Some((1, 0, 4)));
        assert_eq!(parse_version("1.2.0-beta.1"), Some((1, 2, 0)));
        assert_eq!(parse_version("1.2.3.4"), None);
        assert!(parse_version("1.10.0") > parse_version("1.9.0"));
    }

    #[test]
    fn later_lasts_one_day() {
        assert!(snoozed(Some("1000"), 1000.0 + DAY - 1.0));
        assert!(!snoozed(Some("1000"), 1000.0 + DAY));
        assert!(!snoozed(Some("5000"), 1000.0));
        assert!(!snoozed(Some("junk"), 1000.0));
        assert!(!snoozed(None, 1000.0));
    }
}
