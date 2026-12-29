//! Phone app only: while focus work time runs, social media and AI apps are covered by
//! `FocusBlockService.java`. Browsers stay open.

use crate::bridge;
use crate::focus::Timer;
use crate::screens::Ctx;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::time::Duration;

/// Android package names: ten social apps and ten AI apps, with their lite versions.
pub const APPS: &[&str] = &[
    // Facebook, Instagram, TikTok, YouTube, Snapchat
    "com.facebook.katana", "com.facebook.lite", "com.instagram.android", "com.instagram.lite",
    "com.zhiliaoapp.musically", "com.zhiliaoapp.musically.go", "com.ss.android.ugc.trill",
    "com.google.android.youtube", "com.snapchat.android",
    // X, Reddit, Pinterest, Threads, Discord
    "com.twitter.android", "com.twitter.android.lite", "com.reddit.frontpage", "com.pinterest",
    "com.instagram.barcelona", "com.discord",
    // ChatGPT, Gemini, Copilot, Claude, Perplexity
    "com.openai.chatgpt", "com.google.android.apps.bard", "com.microsoft.copilot", "com.anthropic.claude",
    "ai.perplexity.app.android",
    // DeepSeek, Grok, Meta AI, Character.AI, Poe
    "com.deepseek.chat", "ai.x.grok", "com.facebook.stella", "ai.character.app", "com.poe.android",
];

fn available() -> bool {
    bridge::has_plugin("FocusBlock", &["status", "allow", "start", "stop"])
}

/// Starts or lifts the block to match the timer. The service also stops by itself when the time is up.
pub fn apply(c: Ctx, t: &Timer) {
    if !available() {
        return;
    }
    let order = t.blocks_until().filter(|&until| until > js_sys::Date::now()).map(|until| {
        json!({ "until": until, "apps": APPS, "title": c.t_now("ab.coverTitle"), "text": c.t_now("ab.coverText"), "button": c.t_now("ab.back") })
    });
    spawn_local(async move {
        let _ = match order {
            Some(order) => bridge::call_plugin("FocusBlock", "start", Some(&order)).await,
            None => bridge::call_plugin("FocusBlock", "stop", None).await,
        };
    });
}

fn allow(what: &'static str) {
    spawn_local(async move {
        let _ = bridge::call_plugin("FocusBlock", "allow", Some(&json!({ "what": what }))).await;
    });
}

/// The card on the Focus screen: the two permissions Android needs, or that all is ready.
pub fn card(c: Ctx) -> Option<impl IntoView> {
    available().then(|| {
        // (usage access, draw over other apps)
        let granted: RwSignal<Option<(bool, bool)>> = RwSignal::new(None);
        let check = move || {
            spawn_local(async move {
                let Ok(v) = bridge::call_plugin("FocusBlock", "status", None).await else { return };
                let is = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
                let now = Some((is("usage"), is("overlay")));
                if granted.try_get_untracked().is_some_and(|old| old != now) {
                    granted.set(now);
                    apply(c, &c.timer.get_untracked());
                }
            });
        };
        check();
        // the permissions are given in the phone's settings, so look again until both are there
        let again = move || {
            if granted.try_get_untracked().flatten() != Some((true, true)) {
                check();
            }
        };
        if let Ok(h) = set_interval_with_handle(again, Duration::from_secs(1)) {
            on_cleanup(move || h.clear());
        }
        let body = move || match granted.get() {
            None => ().into_any(),
            Some((true, true)) => view! { <p><strong>{move || c.t("ab.ready")}</strong></p> }.into_any(),
            Some((usage, overlay)) => view! {
                <div class="focus-btns">
                    {(!usage).then(|| view! { <button type="button" class="btn" on:click=move |_| allow("usage")>{move || c.t("ab.usage")}</button> })}
                    {(!overlay).then(|| view! { <button type="button" class="btn" on:click=move |_| allow("overlay")>{move || c.t("ab.overlay")}</button> })}
                </div>
                <p class="muted">{move || c.t("ab.restricted")}</p>
            }
            .into_any(),
        };
        view! {
            <section class="card">
                <h2>{move || c.t("ab.title")}</h2>
                <p class="muted">{move || c.t("ab.sub")}</p>
                <p class="muted">{move || c.t("ab.privacy")}</p>
                {body}
            </section>
        }
    })
}
