//! The error the page sees: a kind it can switch on and a message it can show.

use crate::ai::download::{Code, DownloadError};
use serde_json::{json, Value};

pub const KINDS: [&str; 7] = ["cancelled", "bad", "disk", "checksum", "network", "timeout", "engine"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceError {
    pub kind: &'static str,
    pub message: String,
}

impl VoiceError {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        debug_assert!(KINDS.contains(&kind));
        VoiceError { kind, message: message.into() }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new("bad", message)
    }
    pub fn engine(message: impl Into<String>) -> Self {
        Self::new("engine", message)
    }
    pub fn cancelled(message: impl Into<String>) -> Self {
        Self::new("cancelled", message)
    }
    /// The `{kind, message}` shape the page receives.
    pub fn to_value(&self) -> Value {
        json!({ "kind": self.kind, "message": self.message })
    }
}

impl std::fmt::Display for VoiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<DownloadError> for VoiceError {
    fn from(e: DownloadError) -> Self {
        let kind = match e.code {
            Code::Cancelled => "cancelled",
            Code::Checksum => "checksum",
            Code::Disk => "disk",
            Code::Host => "bad",
            Code::Http | Code::Network => "network",
        };
        VoiceError::new(kind, e.message)
    }
}
