//! The AI Tutor: hardware, power levels, model picker, download, engine, local chat and command-line tools.
//! Port of desktop/ai/*. Everything here is blocking code that the shell runs off the main thread.

pub mod api;
pub mod catalog;
pub mod cli;
pub mod download;
pub mod hardware;
pub mod levels;
pub mod local_http;
pub mod localchat;
pub mod picker;
pub mod service;
pub mod usage;
pub mod engine;
pub mod error;
