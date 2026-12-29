//! Study Desk interface in Rust. The logic (colours, settings, translations) is plain Rust and tested on any computer;
//! `app` is the Leptos page that is compiled to WebAssembly.

pub mod app;
pub mod ai_core;
pub mod aisetup;
pub mod aitutor;
pub mod backup;
pub mod blocker;
pub mod voice;
pub mod update;
pub mod voice_core;
pub mod bridge;
pub mod color;
pub mod device;
pub mod devpanels;
pub mod extras;
pub mod focus;
pub mod i18n;
pub mod lens;
pub mod model;
pub mod prefs;
pub mod reminders;
pub mod screens;
pub mod syncdoc;
pub mod syncrt;
pub mod syncui;
#[path = "../../src-tauri/core/src/sync_crypto.rs"]
pub mod sync_crypto;
