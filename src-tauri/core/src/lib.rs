//! Study Desk core: the parts of the program that need no window, so they can be tested anywhere.
//! The Tauri shell (src-tauri/src) only wires these to the page.

pub mod ai;
pub mod catalog;
pub mod links;
pub mod settings;
pub mod sync;
pub mod sync_crypto;
pub mod updates;
pub mod voice;
