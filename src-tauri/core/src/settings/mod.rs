//! The Settings page: what is stored on the disk and Study Desk's own folders.
//! Port of desktop/settings/{storage,files}.js. The page only ever names things by id, never by path.

pub mod files;
pub mod handlers;
pub mod meters;
pub mod service;
pub mod storage;

/// Only short, fixed messages go back to the page: never a system error text, which can hold a user name or a path.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BadRequest(pub String);

impl BadRequest {
    pub fn new(m: &str) -> Self {
        BadRequest(m.to_string())
    }
}

/// Same shape the page already reads: `{kind: "bad", message}`.
pub fn failure(e: &BadRequest) -> serde_json::Value {
    let msg = if e.0.chars().count() <= 120 { e.0.as_str() } else { "Settings could not read that. Try again." };
    serde_json::json!({ "kind": "bad", "message": msg })
}

/// Allowed ids for storage:remove, as in settings/ipc.js: `word(-word)*` with an optional `:name` part.
pub fn valid_storage_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 80 {
        return false;
    }
    let (head, tail) = match id.split_once(':') {
        Some((h, t)) => (h, Some(t)),
        None => (id, None),
    };
    let word_ok = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    if !head.split('-').all(word_ok) {
        return false;
    }
    match tail {
        None => true,
        Some(t) => (1..=60).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_ids_match_the_js_rule() {
        for ok in ["ai-engine", "voice-cache", "ai-model:nemotron-nano-4b", "voice-pack:kokoro.v1_en", "listen-pack:a"] {
            assert!(valid_storage_id(ok), "{ok}");
        }
        for bad in ["", "AI-engine", "ai--engine", "-ai", "ai-", "ai-model:", "ai-model:../x", "ai model", "ai-model:Upper"] {
            assert!(!valid_storage_id(bad), "{bad}");
        }
        assert!(!valid_storage_id(&"a".repeat(81)));
        assert!(!valid_storage_id(&format!("a:{}", "b".repeat(61))));
    }

    #[test]
    fn failure_shape() {
        let v = failure(&BadRequest::new("That item is not known."));
        assert_eq!(v["kind"], "bad");
        assert_eq!(v["message"], "That item is not known.");
        assert_eq!(failure(&BadRequest("x".repeat(200)))["message"], "Settings could not read that. Try again.");
    }
}
