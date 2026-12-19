//! Study Desk interface in Rust. The logic (colours, settings, translations) is plain Rust and tested on any computer;
//! `app` is the Leptos page that is compiled to WebAssembly.

pub mod app;
pub mod color;
pub mod i18n;
pub mod model;
pub mod prefs;
pub mod screens;
