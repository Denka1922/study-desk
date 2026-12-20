//! The Sync button in the side bar and its dialog (port of the classic page's dialog).
//! PC: choose how to connect, show the pairing QR code. Phone: scan the QR code with the camera, or paste the code.

use crate::i18n;
use crate::syncdoc::Conn;
use crate::syncrt::{self, Link};
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::cell::RefCell;
use std::time::Duration;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Camera scan in progress; lives outside the reactive graph because browser handles are not `Send`.
#[derive(Default)]
struct Scan {
    stream: Option<web_sys::MediaStream>,
    timer: Option<IntervalHandle>,
}

thread_local! { static SCAN: RefCell<Scan> = RefCell::new(Scan::default()); }

fn stop_scan() {
    SCAN.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(t) = s.timer.take() {
            t.clear();
        }
        if let Some(st) = s.stream.take() {
            let tracks = st.get_tracks();
            for i in 0..tracks.length() {
                if let Ok(t) = tracks.get(i).dyn_into::<web_sys::MediaStreamTrack>() {
                    t.stop();
                }
            }
        }
    });
}

/// Draws the QR code as an SVG string (empty when the text does not fit).
fn qr_svg(text: &str) -> String {
    qrcode::QrCode::new(text.as_bytes()).map(|q| q.render::<qrcode::render::svg::Color>().min_dimensions(220, 220).build()).unwrap_or_default()
}

/// Looks for a QR code in one video frame.
fn read_frame(video: &web_sys::HtmlVideoElement, canvas: &web_sys::HtmlCanvasElement) -> Option<String> {
    let (vw, vh) = (video.video_width() as f64, video.video_height() as f64);
    if vw < 2.0 || vh < 2.0 {
        return None;
    }
    let k = (640.0 / vw.max(vh)).min(1.0);
    let (w, h) = ((vw * k) as u32, (vh * k) as u32);
    canvas.set_width(w);
    canvas.set_height(h);
    let cx = canvas.get_context("2d").ok()??.dyn_into::<web_sys::CanvasRenderingContext2d>().ok()?;
    cx.draw_image_with_html_video_element_and_dw_and_dh(video, 0.0, 0.0, w as f64, h as f64).ok()?;
    let data = cx.get_image_data(0.0, 0.0, w as f64, h as f64).ok()?.data().0;
    let grey = |x: usize, y: usize| {
        let i = (y * w as usize + x) * 4;
        ((data[i] as u32 * 77 + data[i + 1] as u32 * 150 + data[i + 2] as u32 * 29) >> 8) as u8
    };
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(w as usize, h as usize, grey);
    img.detect_grids().into_iter().find_map(|g| g.decode().ok().map(|(_, text)| text))
}

fn say(lang: RwSignal<String>, key: &str) -> String {
    i18n::t(&lang.get_untracked(), key, &[])
}

/// What the person sees for a failed or accepted pairing code.
fn accept(s: Link, text: String, msg: RwSignal<String>, busy: RwSignal<bool>, on_done: impl Fn() + 'static) {
    let Some(mut c) = Conn::from_code(&text) else {
        msg.set("That is not a Study Desk pairing code. Open the Sync window on your PC and scan or copy the code shown there.".into());
        return;
    };
    c.role = "phone".into();
    c.dev = crate::sync_crypto::random_id();
    busy.set(true);
    msg.set(String::new());
    let s2 = s;
    spawn_local(async move {
        match syncrt::start(s2, c).await {
            Ok(()) => on_done(),
            Err(m) => msg.set(m),
        }
        busy.set(false);
    });
}

fn phone_pair(s: Link, msg: RwSignal<String>, close: impl Fn() + Clone + Send + std::marker::Sync + 'static) -> impl IntoView {
    let paste = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let scanning = RwSignal::new(false);
    let video: NodeRef<leptos::html::Video> = NodeRef::new();
    let canvas: NodeRef<leptos::html::Canvas> = NodeRef::new();
    on_cleanup(stop_scan);

    let c1 = close.clone();
    let start_scan = move |_| {
        msg.set(String::new());
        scanning.set(true);
        let c = c1.clone();
        spawn_local(async move {
            let Some(md) = web_sys::window().and_then(|w| w.navigator().media_devices().ok()) else {
                scanning.set(false);
                msg.set("This device cannot use the camera here. Paste the code instead.".into());
                return;
            };
            let cons = web_sys::MediaStreamConstraints::new();
            let v = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&v, &"facingMode".into(), &"environment".into());
            cons.set_video(&v.into());
            let got = match md.get_user_media_with_constraints(&cons) {
                Ok(p) => JsFuture::from(p).await.ok().and_then(|s| s.dyn_into::<web_sys::MediaStream>().ok()),
                Err(_) => None,
            };
            let (Some(stream), Some(v), Some(cv)) = (got, video.get_untracked(), canvas.get_untracked()) else {
                scanning.set(false);
                msg.set("Could not open the camera. Allow camera access, or paste the code instead.".into());
                return;
            };
            v.set_src_object(Some(&stream));
            let _ = v.play();
            let done_close = c.clone();
            let timer = set_interval_with_handle(
                move || {
                    if let Some(text) = read_frame(&v, &cv) {
                        stop_scan();
                        scanning.set(false);
                        let dc = done_close.clone();
                        accept(s, text, msg, RwSignal::new(false), dc);
                    }
                },
                Duration::from_millis(250),
            )
            .ok();
            SCAN.with(|sc| {
                let mut sc = sc.borrow_mut();
                sc.stream = Some(stream);
                sc.timer = timer;
            });
        });
    };
    let stop = move |_| {
        stop_scan();
        scanning.set(false);
    };
    let c2 = close;
    view! {
        <p>"On your PC open Study Desk, press Sync and show the QR code. Then scan it here."</p>
        <div class="scan" class:on=move || scanning.get()>
            <video node_ref=video playsinline=true muted=true></video>
            <canvas node_ref=canvas hidden></canvas>
        </div>
        <div class="row-btns">
            <Show when=move || !scanning.get() fallback=move || view! { <button type="button" class="btn" on:click=stop>"Stop camera"</button> }>
                <button type="button" class="btn primary" on:click=start_scan.clone()>"Scan QR code"</button>
            </Show>
        </div>
        <label class="field">
            <span>"Or paste the code"</span>
            <textarea rows="3" aria-label="Pairing code" prop:value=move || paste.get() on:input=move |e| paste.set(event_target_value(&e))></textarea>
        </label>
        <button
            type="button"
            class="btn"
            disabled=move || busy.get() || paste.get().trim().is_empty()
            on:click=move |_| {
                let c3 = c2.clone();
                accept(s, paste.get_untracked(), msg, busy, c3)
            }
        >
            "Connect"
        </button>
    }
}

fn pc_pair(s: Link, msg: RwSignal<String>) -> impl IntoView {
    let mode = RwSignal::new("wifi".to_string());
    let relay = RwSignal::new(syncrt_relay());
    let busy = RwSignal::new(false);
    view! {
        <p>"Keep your plan in step with the phone. Pairing needs the phone app next to this PC once."</p>
        <fieldset class="field">
            <legend>"How should they connect?"</legend>
            {[("wifi", "Over Wi-Fi at home"), ("net", "Over the internet"), ("both", "Both")]
                .into_iter()
                .map(|(v, text)| {
                    view! {
                        <label class="radio">
                            <input type="radio" name="sync-mode" prop:checked=move || mode.get() == v on:change=move |_| mode.set(v.to_string()) />
                            {text}
                        </label>
                    }
                })
                .collect_view()}
        </fieldset>
        <Show when=move || mode.get() != "wifi">
            <label class="field">
                <span>"Relay address"</span>
                <input type="url" placeholder="https://relay.example.com" prop:value=move || relay.get() on:input=move |e| relay.set(event_target_value(&e)) />
            </label>
        </Show>
        <button
            type="button"
            class="btn primary"
            disabled=move || busy.get()
            on:click=move |_| {
                let (m, r) = (mode.get_untracked(), relay.get_untracked().trim().trim_end_matches('/').to_string());
                if m != "wifi" && !crate::syncdoc::relay_ok(&r) {
                    msg.set("Type the relay address, starting with https://".into());
                    return;
                }
                if m != "wifi" {
                    syncrt::ls_set(syncrt::RELAY_KEY, &r);
                }
                msg.set(String::new());
                busy.set(true);
                spawn_local(async move {
                    if let Err(e) = syncrt::start(s, syncrt::new_pc_connection(&m, if m == "wifi" { "" } else { &r })).await {
                        msg.set(e);
                    }
                    busy.set(false);
                });
            }
        >
            "Show QR code"
        </button>
    }
}

fn syncrt_relay() -> String {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten()).and_then(|s| s.get_item(syncrt::RELAY_KEY).ok().flatten()).unwrap_or_default()
}

fn connected(s: Link, role: &'static str, msg: RwSignal<String>) -> impl IntoView {
    let confirm = RwSignal::new(false);
    let copied = RwSignal::new(false);
    let code = move || s.conn.get().map(|c| c.code()).unwrap_or_default();
    view! {
        <p class=move || format!("sy-status {}", s.status.get().state) role="status">
            <span class="dot"></span>
            {move || s.status.get().text}
        </p>
        <Show when=move || role == "pc">
            <div class="qr" inner_html=move || qr_svg(&code())></div>
            <p class="mono code">{code}</p>
            <button
                type="button"
                class="btn"
                on:click=move |_| {
                    if let Some(cb) = web_sys::window().map(|w| w.navigator().clipboard()) {
                        let _ = cb.write_text(&code());
                        copied.set(true);
                    }
                }
            >
                {move || if copied.get() { "Copied" } else { "Copy code" }}
            </button>
        </Show>
        <Show when=move || role == "phone">
            <button type="button" class="btn primary" on:click=move |_| syncrt::phone_tick(s)>"Sync now"</button>
        </Show>
        <Show when=move || confirm.get() fallback=move || view! { <button type="button" class="btn quiet" on:click=move |_| confirm.set(true)>"Stop syncing"</button> }>
            <p class="err">"Stop syncing with the other device? Your plan stays on both. To sync again, pair again."</p>
            <div class="row-btns">
                <button
                    type="button"
                    class="btn danger"
                    on:click=move |_| {
                        syncrt::forget(s);
                        msg.set(String::new());
                        confirm.set(false);
                    }
                >
                    "Stop syncing"
                </button>
                <button type="button" class="btn" on:click=move |_| confirm.set(false)>"Cancel"</button>
            </div>
        </Show>
    }
}

/// The Sync button (with a status dot) for the side bar. Nothing is drawn in a plain browser.
pub fn button(lang: RwSignal<String>, s: Link) -> impl IntoView {
    syncrt::role().map(|_| {
        view! {
            <button type="button" class="nav-btn sync-btn" aria-haspopup="dialog" on:click=move |_| s.open.set(true)>
                <span class=move || format!("dot sy-{}", s.status.get().state)></span>
                {move || say(lang, "sy.button")}
            </button>
        }
    })
}

/// The dialog. It sits outside the side bar on purpose: the bar's blur makes a fixed child position itself inside the bar.
pub fn dialog(lang: RwSignal<String>, s: Link) -> impl IntoView {
    let role = syncrt::role();
    let msg = RwSignal::new(String::new());
    let close = move || {
        stop_scan();
        s.open.set(false);
    };
    role.map(|role| {
        view! {
            <Show when=move || s.open.get()>
                <div class="overlay" on:click=move |_| close()>
                    <div class="modal" role="dialog" aria-modal="true" aria-label="Sync" on:click=|e| e.stop_propagation()>
                        <h2>{move || say(lang, "sy.button")}</h2>
                        {move || {
                            if s.conn.get().is_some() {
                                connected(s, role, msg).into_any()
                            } else if role == "pc" {
                                pc_pair(s, msg).into_any()
                            } else {
                                phone_pair(s, msg, close).into_any()
                            }
                        }}
                        <Show when=move || !msg.get().is_empty()>
                            <p class="err" role="alert">{move || msg.get()}</p>
                        </Show>
                        <button type="button" class="btn quiet" on:click=move |_| close()>"Close"</button>
                    </div>
                </div>
            </Show>
        }
    })
}
