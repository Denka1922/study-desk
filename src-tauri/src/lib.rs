//! Study Desk window shell (Tauri). It shows app/index.html and nothing else, and forwards the page's calls to the
//! tested logic in `studydesk-core`. Anything that can be decided without a window lives in the core crate.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use studydesk_core::links::{external_target, link_action, LinkAction};
use studydesk_core::settings::files::Facts;
use studydesk_core::settings::service::{build, Service};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

/// The page's own address: `tauri://localhost/` on Mac and Linux, `http://tauri.localhost/` on Windows and Android.
const APP_URLS: [&str; 2] = ["tauri://localhost/", "http://tauri.localhost/"];

fn is_app_page(url: &str) -> bool {
    APP_URLS.iter().any(|a| link_action(url, a) == LinkAction::Allow)
}

/// Settings calls from the page. Disk and system reads can take a moment, so they run off the main thread.
#[tauri::command]
async fn settings_call(state: tauri::State<'_, Arc<Service>>, name: String, arg: Option<Value>) -> Result<Value, Value> {
    let service = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || service.call(&name, &arg.unwrap_or(Value::Null)))
        .await
        .unwrap_or_else(|_| Err(serde_json::json!({ "kind": "bad", "message": "Settings could not read that. Try again." })))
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
        .invoke_handler(tauri::generate_handler![settings_call, open_external])
        .setup(|app| {
            let program_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
            let opener = app.handle().clone();
            let service = build(data_dir(app), program_dir, facts(app), String::new, move |p| opener.opener().open_path(p.to_string_lossy(), None::<&str>).map_err(|e| e.to_string()));
            app.manage(Arc::new(service));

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
        .run(tauri::generate_context!())
        .expect("Study Desk could not start");
}
