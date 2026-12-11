//! Talks to the local llama-server (OpenAI-style chat endpoint on 127.0.0.1). Port of desktop/ai/localchat.js.

use super::local_http::{request, Fail};
use super::usage::estimate_tokens;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatError {
    pub kind: &'static str,
    pub message: String,
}

impl ChatError {
    pub fn new(kind: &'static str, message: &str) -> Self {
        ChatError { kind, message: message.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub estimated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reply {
    pub text: String,
    pub cut: bool,
    pub usage: Usage,
}

#[derive(Debug, Clone)]
pub struct Message {
    pub role: String,
    pub text: String,
}

pub struct Chat<'a> {
    pub port: u16,
    pub token: &'a str,
    pub system: &'a str,
    pub messages: &'a [Message],
    pub max_tokens: u32,
    pub json: bool,
    pub timeout: Duration,
}

const OPEN: &str = "<think>";
const CLOSE: &str = "</think>";

/// Reasoning models (Nemotron, GLM) think before they answer; only the answer may reach the tutor.
pub fn strip_thinking(text: &str) -> String {
    let mut s = text.to_string();
    // whole <think>...</think> blocks (the lowercase copy has the same byte positions, so indexes carry over)
    loop {
        let lower = s.to_ascii_lowercase();
        let Some(a) = lower.find(OPEN) else { break };
        let Some(b) = lower[a + OPEN.len()..].find(CLOSE) else { break };
        s.replace_range(a..a + OPEN.len() + b + CLOSE.len(), "");
    }
    // the chat template opened the tag in the prompt: all before a lone closing tag is thinking
    if let Some(c) = s.to_ascii_lowercase().find(CLOSE) {
        s = s[c + CLOSE.len()..].to_string();
    }
    // never closed: the rest is thinking
    if let Some(o) = s.to_ascii_lowercase().find(OPEN) {
        s.truncate(o);
    }
    s.trim().to_string()
}

/// A JSON answer wrapped in a ``` code fence is unwrapped.
pub fn unfence(s: &str) -> String {
    let t = s.trim();
    let unwrapped = (|| {
        let inner = t.strip_prefix("```")?.strip_suffix("```")?;
        let rest = inner.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let lead = rest.len() - rest.trim_start().len();
        let nl = rest[..lead].rfind('\n')?;
        let body = &rest[nl + 1..];
        Some(body.strip_suffix('\n').unwrap_or(body).trim().to_string())
    })();
    unwrapped.unwrap_or_else(|| s.to_string())
}

pub fn chat_local(c: &Chat, cancel: &AtomicBool) -> Result<Reply, ChatError> {
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(ChatError::new("cancelled", "Cancelled."));
    }
    let mut messages = vec![json!({ "role": "system", "content": c.system })];
    messages.extend(c.messages.iter().map(|m| json!({ "role": m.role, "content": m.text })));
    let mut body = json!({
        "model": "local", "messages": messages, "max_tokens": c.max_tokens, "stream": false,
        // answer at once: thinking first can eat the whole answer budget and uses far more tokens
        "chat_template_kwargs": { "enable_thinking": false },
    });
    if c.json {
        body["response_format"] = json!({ "type": "json_object" });
    }
    let payload = serde_json::to_vec(&body).map_err(|_| ChatError::new("bad", "The question could not be sent."))?;
    let headers = [("content-type", "application/json".to_string()), ("authorization", format!("Bearer {}", c.token))];
    let (status, bytes) = request(c.port, "POST", "/v1/chat/completions", &headers, Some(&payload), cancel, c.timeout).map_err(|f| match f {
        Fail::Cancelled => ChatError::new("cancelled", "Cancelled."),
        Fail::Timeout => ChatError::new("timeout", "The local AI took too long to answer. A smaller model or a higher power level may help."),
        Fail::Network => ChatError::new("network", "Could not reach the local AI. It may have stopped; restart it from the setup screen."),
    })?;
    if !(200..300).contains(&status) {
        return Err(ChatError { kind: "bad", message: format!("The local AI answered with an error ({status}). Try again, or restart the AI from the setup screen.") });
    }
    let data: Value = serde_json::from_slice(&bytes).map_err(|_| ChatError::new("bad", "The local AI sent a reply the app could not read."))?;
    let choice = &data["choices"][0];
    let mut text = strip_thinking(choice["message"]["content"].as_str().unwrap_or(""));
    if c.json {
        text = unfence(&text);
    }
    if text.is_empty() {
        return Err(ChatError::new("bad", "The AI sent an empty reply. Try again, or choose a higher power level so it has room to answer."));
    }
    let usage = match (data["usage"]["prompt_tokens"].as_u64(), data["usage"]["completion_tokens"].as_u64()) {
        (Some(input), Some(output)) => Usage { input, output, estimated: false },
        _ => Usage { input: estimate_tokens(c.system) + c.messages.iter().map(|m| estimate_tokens(&m.text)).sum::<u64>(), output: estimate_tokens(&text), estimated: true },
    };
    Ok(Reply { text, cut: choice["finish_reason"] == "length", usage })
}

#[cfg(test)]
mod tests {
    use super::super::local_http::testing::serve_once;
    use super::*;

    #[test]
    fn thinking_is_removed_in_every_shape() {
        assert_eq!(strip_thinking("<think>plan</think>Answer"), "Answer");
        assert_eq!(strip_thinking("A <THINK>x</THINK>B<think>y</think> C"), "A B C");
        assert_eq!(strip_thinking("hidden thoughts</think>The answer"), "The answer");
        assert_eq!(strip_thinking("Visible<think>never closed"), "Visible");
        assert_eq!(strip_thinking("  plain  "), "plain");
        assert_eq!(strip_thinking("<think>only</think>"), "");
    }

    #[test]
    fn a_code_fence_around_json_is_unwrapped() {
        assert_eq!(unfence("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(unfence("```\n{\"a\":1}```"), "{\"a\":1}");
        assert_eq!(unfence("{\"a\":1}"), "{\"a\":1}");
        assert_eq!(unfence("``` {\"a\":1} ```"), "``` {\"a\":1} ```", "a one-line fence has no newline and is left alone");
    }

    fn reply_json(body: &str) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).into_bytes()
    }

    fn msgs() -> Vec<Message> {
        vec![Message { role: "user".into(), text: "What is 2+2?".into() }]
    }

    fn ask(port: u16, json: bool, cancel: &AtomicBool, timeout: Duration) -> Result<Reply, ChatError> {
        let m = msgs();
        chat_local(&Chat { port, token: "tok", system: "Be brief.", messages: &m, max_tokens: 100, json, timeout }, cancel)
    }

    #[test]
    fn a_good_answer_carries_text_usage_and_the_cut_flag() {
        let body = r#"{"choices":[{"message":{"content":"<think>hm</think>Four."},"finish_reason":"length"}],"usage":{"prompt_tokens":11,"completion_tokens":3}}"#;
        let (port, h) = serve_once(reply_json(body), 0);
        let r = ask(port, false, &AtomicBool::new(false), Duration::from_secs(5)).unwrap();
        assert_eq!(r, Reply { text: "Four.".into(), cut: true, usage: Usage { input: 11, output: 3, estimated: false } });
        let seen = h.join().unwrap();
        assert!(seen.contains("POST /v1/chat/completions") && seen.contains("authorization: Bearer tok"));
        let sent: Value = serde_json::from_str(seen.split('\n').next_back().unwrap()).unwrap();
        assert_eq!(sent["model"], "local");
        assert_eq!(sent["max_tokens"], 100);
        assert_eq!(sent["stream"], false);
        assert_eq!(sent["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(sent["messages"][0], json!({"role":"system","content":"Be brief."}));
        assert_eq!(sent["messages"][1], json!({"role":"user","content":"What is 2+2?"}));
        assert!(sent.get("response_format").is_none());
    }

    #[test]
    fn json_mode_asks_for_json_and_unwraps_a_fence_and_estimates_missing_usage() {
        let body = r#"{"choices":[{"message":{"content":"```json\n{\"ok\":true}\n```"},"finish_reason":"stop"}]}"#;
        let (port, h) = serve_once(reply_json(body), 0);
        let r = ask(port, true, &AtomicBool::new(false), Duration::from_secs(5)).unwrap();
        assert_eq!(r.text, "{\"ok\":true}");
        assert!(!r.cut && r.usage.estimated);
        assert_eq!(r.usage.output, estimate_tokens("{\"ok\":true}"));
        let seen = h.join().unwrap();
        assert!(seen.contains("\"response_format\":{\"type\":\"json_object\"}"));
    }

    #[test]
    fn failures_have_the_kinds_the_page_expects() {
        let (p, _h) = serve_once(b"HTTP/1.1 500 Oops\r\nContent-Length: 0\r\n\r\n".to_vec(), 0);
        let e = ask(p, false, &AtomicBool::new(false), Duration::from_secs(5)).unwrap_err();
        assert_eq!(e.kind, "bad");
        assert!(e.message.contains("(500)"));

        let (p, _h) = serve_once(reply_json("not json"), 0);
        assert_eq!(ask(p, false, &AtomicBool::new(false), Duration::from_secs(5)).unwrap_err().kind, "bad");

        let (p, _h) = serve_once(reply_json(r#"{"choices":[{"message":{"content":"<think>only thoughts"}}]}"#), 0);
        let e = ask(p, false, &AtomicBool::new(false), Duration::from_secs(5)).unwrap_err();
        assert_eq!(e.kind, "bad");
        assert!(e.message.contains("empty reply"));

        let (p, _h) = serve_once(reply_json("{}"), 1500);
        assert_eq!(ask(p, false, &AtomicBool::new(false), Duration::from_millis(300)).unwrap_err().kind, "timeout");

        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dead = l.local_addr().unwrap().port();
        drop(l);
        assert_eq!(ask(dead, false, &AtomicBool::new(false), Duration::from_secs(2)).unwrap_err().kind, "network");

        assert_eq!(ask(dead, false, &AtomicBool::new(true), Duration::from_secs(2)).unwrap_err().kind, "cancelled");
    }
}
