//! One error type for the AI service: a kind the page understands and a plain message.

use super::download::{Code, DownloadError};
use super::localchat::ChatError;
use serde_json::Value;

pub const KINDS: [&str; 12] = ["auth", "quota", "rate", "network", "timeout", "cancelled", "bad", "disk", "checksum", "ram", "engine", "nocli"];

#[derive(Debug, Clone, PartialEq)]
pub struct AiError {
    pub kind: &'static str,
    pub message: String,
    pub suggestion: Option<Value>,
}

impl AiError {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        AiError { kind, message: message.into(), suggestion: None }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new("bad", message)
    }
    pub fn engine(message: impl Into<String>) -> Self {
        Self::new("engine", message)
    }
    pub fn with_suggestion(mut self, s: Value) -> Self {
        self.suggestion = Some(s);
        self
    }
}

impl From<DownloadError> for AiError {
    fn from(e: DownloadError) -> Self {
        let kind = match e.code {
            Code::Host => "bad",
            Code::Http | Code::Network => "network",
            Code::Disk => "disk",
            Code::Checksum => "checksum",
            Code::Cancelled => "cancelled",
        };
        AiError::new(kind, e.message)
    }
}

impl From<ChatError> for AiError {
    fn from(e: ChatError) -> Self {
        AiError::new(e.kind, e.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_failures_get_page_kinds() {
        let e: AiError = DownloadError { code: Code::Checksum, message: "m".into() }.into();
        assert_eq!(e.kind, "checksum");
        let e: AiError = DownloadError { code: Code::Http, message: "m".into() }.into();
        assert_eq!(e.kind, "network");
        let e: AiError = DownloadError { code: Code::Host, message: "m".into() }.into();
        assert_eq!(e.kind, "bad");
    }
}
