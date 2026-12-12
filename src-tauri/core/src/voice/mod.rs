//! Voice for the AI Tutor: spoken lessons (text to speech) and speaking answers (speech to text), all on this device.
//! Port of desktop/voice. The engine is sherpa-onnx; instead of a Node addon it is driven through its C library
//! (`sherpa`), inside a small helper process (`worker`) so a crash in native code never takes the app down.

pub mod api;
pub mod cache;
pub mod catalog;
pub mod ears;
pub mod error;
pub mod host;
pub mod install;
pub mod service;
pub mod proto;
pub mod sherpa;
pub mod studio;
pub mod wav;
pub mod worker;
