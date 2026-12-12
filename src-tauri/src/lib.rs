//! Study Desk window shell (Tauri). It shows app/index.html and nothing else, and forwards the page's calls to the
//! tested logic in `studydesk-core`. Anything that can be decided without a window lives in the core crate.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use studydesk_core::ai::api::AiApi;
use studydesk_core::ai::catalog::Catalog;
use studydesk_core::ai::service::{AiHandlers, AiService, RealBackend};
use studydesk_core::links::{external_target, link_action, LinkAction};
use studydesk_core::settings::files::Facts;
use studydesk_core::settings::handlers::DirHandlers;
use studydesk_core::settings::service::{build_with_handlers, Service};
use studydesk_core::sync::api::SyncApi;
use studydesk_core::sync::lan::{LanConfig, LanServer};
use studydesk_core::sync::page::PageBridge;
use studydesk_core::sync::private_addr::rank_addresses;
use studydesk_core::sync::relay::{Relay, RelayClient, UreqHttp};
use studydesk_core::sync::service::{Deps, SyncService, Timing};
use studydesk_core::voice::api::VoiceApi;
use studydesk_core::voice::catalog::Catalog as VoiceCatalog;
use studydesk_core::voice::host::{current_exe_worker, Host, HostConfig};
use studydesk_core::voice::install::RealBackend as VoiceBackend;
use studydesk_core::voice::service::{VoiceHandlers, VoiceService};
use studydesk_core::voice::studio::Studio;
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

/// The page's own address: `tauri://localhost/` on Mac and Linux, `http://tauri.localhost/` on Windows and Android.
const APP_URLS: [&str; 2] = ["tauri://localhost/", "http://tauri.localhost/"];
const SYNC_REQUEST_EVENT: &str = "study-desk:sync:request";
const SYNC_STATUS_EVENT: &str = "study-desk:sync:status:event";
const AI_PROGRESS_EVENT: &str = "study-desk:ai:progress";
const VOICE_PROGRESS_EVENT: &str = "study-desk:voice:progress";

fn is_app_page(url: &str) -> bool {
    APP_URLS.iter().any(|a| link_action(url, a) == LinkAction::Allow)
}

/// Settings calls from the page. Disk and system reads can take a moment, so they run off the main thread.
#[tauri::command]
async fn settings_call(state: tauri::State<'_, Arc<Service>>, name: String, arg: Option<Value>) -> Result<Value, Value> {
    let service = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || service.call(&name, &arg.unwrap_or(Value::Null)))
        .await
        .unwrap_or_else(|_| Err(json!({ "kind": "bad", "message": "Settings could not read that. Try again." })))
}

/// AI calls from the page. A chat or a download can take minutes, so they run off the main thread; the errors are
/// `{kind, message, suggestion?}` objects the page already understands.
#[tauri::command]
async fn ai_call(state: tauri::State<'_, Arc<AiApi>>, name: String, arg: Option<Value>) -> Result<Value, Value> {
    let api = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || api.call(&name, &arg.unwrap_or(Value::Null)))
        .await
        .unwrap_or_else(|_| Err(json!({ "kind": "bad", "message": "Something went wrong with the AI. Try again." })))
}

/// Voice calls from the page (install, status, stop ...). Same error shape as the AI: `{kind, message}`.
#[tauri::command]
async fn voice_call(state: tauri::State<'_, Arc<VoiceApi>>, name: String, arg: Option<Value>) -> Result<Value, Value> {
    let api = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || api.call(&name, &arg.unwrap_or(Value::Null)))
        .await
        .unwrap_or_else(|_| Err(json!({ "kind": "bad", "message": "The voice did not work. Try again." })))
}

/// One line of text spoken. The sound travels as raw bytes, not as JSON text: the first byte says whether it came from the
/// cache (1) or was just made (0), the rest is the WAV file.
#[tauri::command]
async fn voice_speak(state: tauri::State<'_, Arc<VoiceApi>>, arg: Value) -> Result<tauri::ipc::Response, Value> {
    let api = Arc::clone(state.inner());
    let sound = tauri::async_runtime::spawn_blocking(move || api.speak(&arg))
        .await
        .unwrap_or_else(|_| Err(json!({ "kind": "bad", "message": "The voice did not work. Try again." })))?;
    let mut bytes = Vec::with_capacity(sound.wav.len() + 1);
    bytes.push(u8::from(sound.cached));
    bytes.extend_from_slice(&sound.wav);
    Ok(tauri::ipc::Response::new(bytes))
}

/// A recording heard. The body is the recording as raw 32-bit floats (mono, 16 kHz); the model and language come as headers.
#[tauri::command]
async fn voice_hear(state: tauri::State<'_, Arc<VoiceApi>>, request: tauri::ipc::Request<'_>) -> Result<Value, Value> {
    let invalid = || json!({ "kind": "bad", "message": "The request was not valid." });
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let (Some(pack), Some(lang)) = (header("x-pack-id"), header("x-lang")) else { return Err(invalid()) };
    let tauri::ipc::InvokeBody::Raw(samples) = request.body() else { return Err(invalid()) };
    let samples = samples.clone();
    let api = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || api.hear(&pack, &lang, &samples))
        .await
        .unwrap_or_else(|_| Err(json!({ "kind": "bad", "message": "The voice did not work. Try again." })))
}

/// Sync calls from the page. Starting, stopping and forgetting touch the network and sockets, so they run off the main thread.
#[tauri::command]
async fn sync_call(state: tauri::State<'_, Arc<SyncApi>>, name: String, arg: Option<Value>) -> Result<Value, Value> {
    let api = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || api.call(&name, &arg.unwrap_or(Value::Null)))
        .await
        .unwrap_or_else(|_| Err(json!({ "message": "Sync did not work." })))
}

/// Asks GitHub whether a newer release exists. Never fails loudly: no answer simply means "nothing to offer".
#[tauri::command]
async fn update_check(app: tauri::AppHandle) -> Value {
    let current = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || studydesk_core::updates::check(&current))
        .await
        .unwrap_or_else(|_| json!({ "available": false, "failed": true }))
}

/// https links from the page open in the user's browser. Anything else is refused.
#[tauri::command]
fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let target = external_target(&url).ok_or("That link is not allowed.")?;
    app.opener().open_url(target, None::<&str>).map_err(|_| "The link could not be opened.".to_string())
}

/// Where the Electron version kept downloads, so models a student already has are found again: `<config dir>/Study Desk`.
/// A new install uses the app's own data folder.
fn data_dir(app: &tauri::App) -> PathBuf {
    let legacy = app.path().config_dir().ok().map(|d| d.join("Study Desk")).filter(|d| d.join("ai").is_dir() || d.join("voice-data").is_dir());
    legacy.or_else(|| app.path().app_data_dir().ok()).unwrap_or_else(|| std::env::temp_dir().join("Study Desk"))
}

fn facts(app: &tauri::App) -> Facts {
    let mut versions = BTreeMap::new();
    versions.insert("tauri".to_string(), tauri::VERSION.to_string());
    if let Ok(v) = tauri::webview_version() {
        versions.insert("webview".to_string(), v);
    }
    Facts {
        version: app.package_info().version.to_string(),
        platform: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        os_release: String::new(),
        total_ram_bytes: 0,
        cores: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        gpu_name: String::new(),
        versions,
    }
}

fn local_addresses() -> Vec<String> {
    let ips = if_addrs::get_if_addrs().unwrap_or_default().into_iter().filter(|i| !i.is_loopback()).filter_map(|i| match i.ip() {
        IpAddr::V4(v4) => Some(v4),
        IpAddr::V6(_) => None,
    });
    rank_addresses(ips.collect::<Vec<Ipv4Addr>>())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn hhmm(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64).map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string()).unwrap_or_default()
}

/// The AI Tutor. Models and the engine live in the `ai` folder of the data folder, as in the Electron version.
fn build_ai(app: &tauri::AppHandle, data_dir: &std::path::Path) -> AiService {
    let to_page = app.clone();
    let ai_dir = data_dir.join("ai");
    AiService::new(ai_dir.clone(), Catalog::shipped(), Arc::new(RealBackend::new(&ai_dir)), Arc::new(move |v| {
        let _ = to_page.emit_to("main", AI_PROGRESS_EVENT, v);
    }))
}

/// Spoken lessons and speech input. Downloads live in `voice-data` of the data folder, as in the Electron version. The
/// engine runs in helper processes (this same program started with `--voice-worker`, see main.rs).
fn build_voice(app: &tauri::AppHandle, data_dir: &std::path::Path) -> Arc<VoiceService> {
    let to_page = app.clone();
    let hw = studydesk_core::ai::hardware::read_hardware_with(studydesk_core::ai::hardware::platform_word(), studydesk_core::ai::hardware::arch_word(), |_| studydesk_core::ai::hardware::Gpu::none());
    Arc::new(VoiceService::new(
        data_dir.join("voice-data"),
        VoiceCatalog::shipped(),
        hw,
        Arc::new(VoiceBackend),
        Host::new(HostConfig::voice(current_exe_worker())),
        Host::new(HostConfig::listener(current_exe_worker())),
        Studio::default(),
        Arc::new(move |v| {
            let _ = to_page.emit_to("main", VOICE_PROGRESS_EVENT, v);
        }),
    ))
}

/// Sync with the phone: the door stays closed until the user pairs a device in the app.
fn build_sync(app: &tauri::AppHandle) -> Arc<SyncApi> {
    let (to_page, to_status) = (app.clone(), app.clone());
    let page = Arc::new(PageBridge::new(Box::new(move |v| to_page.emit_to("main", SYNC_REQUEST_EVENT, v).is_ok())));
    let deps = Deps {
        page: page.clone(),
        emit: Arc::new(move |v| {
            let _ = to_status.emit_to("main", SYNC_STATUS_EVENT, v);
        }),
        make_lan: Arc::new(|get_keys, on_message| LanServer::start(LanConfig::default(), get_keys, on_message)),
        make_relay: Arc::new(|url, keys| Ok(Arc::new(RelayClient::new(url, keys, Arc::new(UreqHttp::new(Duration::from_secs(15))))?) as Arc<dyn Relay>)),
        addresses: Arc::new(local_addresses),
        now_ms: Arc::new(now_ms),
        hhmm: Arc::new(hhmm),
        timing: Timing::default(),
    };
    Arc::new(SyncApi { service: SyncService::new(deps), page })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        // A second start brings the first window forward instead of opening another copy.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![settings_call, sync_call, ai_call, voice_call, voice_speak, voice_hear, open_external, update_check])
        .setup(|app| {
            let program_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
            let opener = app.handle().clone();
            let data = data_dir(app);
            let ai = build_ai(app.handle(), &data);
            app.manage(Arc::new(AiApi { service: ai.clone() }));
            let voice = build_voice(app.handle(), &data);
            app.manage(Arc::new(VoiceApi::new(voice.clone())));
            let service = build_with_handlers(
                data,
                program_dir,
                facts(app),
                String::new,
                move |p| opener.opener().open_path(p.to_string_lossy(), None::<&str>).map_err(|e| e.to_string()),
                move |files: DirHandlers| Box::new(VoiceHandlers { inner: AiHandlers { files, ai }, voice }),
            );
            app.manage(Arc::new(service));
            app.manage(build_sync(app.handle()));

            let handle = app.handle().clone();
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Study Desk")
                .inner_size(1200.0, 800.0)
                .min_inner_size(360.0, 600.0)
                .initialization_script(include_str!("bridge.js"))
                .on_navigation(move |url| {
                    let u = url.as_str();
                    if is_app_page(u) {
                        return true;
                    }
                    if let Some(target) = external_target(u) {
                        let _ = handle.opener().open_url(target, None::<&str>);
                    }
                    false
                })
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Study Desk could not start")
        .run(|app, event| {
            // closing the program closes the Wi-Fi door, ends any waiting and ends the AI engine
            if let tauri::RunEvent::Exit = event {
                if let Some(sync) = app.try_state::<Arc<SyncApi>>() {
                    sync.shutdown();
                }
                if let Some(ai) = app.try_state::<Arc<AiApi>>() {
                    ai.shutdown();
                }
                if let Some(voice) = app.try_state::<Arc<VoiceApi>>() {
                    voice.shutdown();
                }
            }
        });
}
