//! The only doorway from the page to the AI service. Every call is checked: what exactly was sent.
//! Port of desktop/ai/ipc.js. The Tauri shell calls `AiApi::call` for each page call and sends progress as an event.

use super::error::AiError;
use super::levels::is_level;
use super::localchat::Message;
use super::service::{AiService, ChatRequest};
use serde_json::{json, Value};

pub const NAMES: [&str; 12] = ["getHardware", "recommend", "local:status", "local:install", "local:cancel", "local:remove", "local:removeAll", "local:start", "local:stop", "cli:detect", "chat", "cancelChat"];

fn bad(m: &str) -> AiError {
    AiError::bad(m)
}

const INVALID: &str = "The request was not valid.";

fn need(c: bool) -> Result<(), AiError> {
    if c {
        Ok(())
    } else {
        Err(bad(INVALID))
    }
}

fn obj(v: &Value) -> Result<&serde_json::Map<String, Value>, AiError> {
    v.as_object().ok_or_else(|| bad(INVALID))
}

fn id<'a>(v: &'a Value, key: &str) -> Result<&'a str, AiError> {
    let s = obj(v)?.get(key).and_then(Value::as_str).ok_or_else(|| bad(INVALID))?;
    need(!s.is_empty() && s.len() <= 60 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')))?;
    Ok(s)
}

fn level(v: &Value) -> Result<&str, AiError> {
    let s = obj(v)?.get("level").and_then(Value::as_str).ok_or_else(|| bad(INVALID))?;
    need(is_level(s))?;
    Ok(s)
}

fn chat_request(a: &Value) -> Result<ChatRequest, AiError> {
    let o = obj(a)?;
    let mode = o.get("mode").and_then(Value::as_str).filter(|m| *m == "local" || *m == "cli").ok_or_else(|| bad(INVALID))?;
    let cli_id = if mode == "cli" { Some(id(a, "cliId")?.to_string()) } else { None };
    let system = o.get("system").and_then(Value::as_str).ok_or_else(|| bad(INVALID))?;
    need(system.chars().count() <= 100_000)?;
    let list = o.get("messages").and_then(Value::as_array).ok_or_else(|| bad(INVALID))?;
    need(list.len() <= 60)?;
    let mut messages = Vec::new();
    for m in list {
        let mo = obj(m)?;
        let role = mo.get("role").and_then(Value::as_str).filter(|r| *r == "user" || *r == "assistant").ok_or_else(|| bad(INVALID))?;
        let text = mo.get("text").and_then(Value::as_str).ok_or_else(|| bad(INVALID))?;
        need(text.chars().count() <= 200_000)?;
        messages.push(Message { role: role.into(), text: text.into() });
    }
    let max_tokens = o.get("maxTokens").and_then(Value::as_i64).filter(|n| (1..=32768).contains(n)).ok_or_else(|| bad(INVALID))?;
    let json = o.get("json").and_then(Value::as_bool).ok_or_else(|| bad(INVALID))?;
    Ok(ChatRequest { mode: mode.into(), cli_id, system: system.into(), messages, max_tokens: max_tokens as u32, json })
}

/// The error the page receives: a kind it knows and a plain message.
pub fn failure(e: &AiError) -> Value {
    let mut v = json!({ "kind": e.kind, "message": e.message });
    if let Some(s) = e.suggestion.as_ref().filter(|s| s.is_object()) {
        v["suggestion"] = s.clone();
    }
    v
}

pub struct AiApi {
    pub service: AiService,
}

impl AiApi {
    /// Ok = the value for the page; Err = the error object for the page.
    pub fn call(&self, name: &str, arg: &Value) -> Result<Value, Value> {
        self.run(name, arg).map_err(|e| failure(&e))
    }

    fn run(&self, name: &str, arg: &Value) -> Result<Value, AiError> {
        let s = &self.service;
        Ok(match name {
            "getHardware" => s.get_hardware(),
            "recommend" => {
                let o = obj(arg)?;
                let lang = match o.get("language") {
                    None => None,
                    Some(Value::String(l)) if l.chars().count() <= 40 => Some(l.as_str()),
                    Some(_) => return Err(bad(INVALID)),
                };
                s.recommend(level(arg)?, lang)?
            }
            "local:status" => s.local_status(),
            "local:install" => s.install(id(arg, "modelId")?, level(arg)?)?,
            "local:start" => s.start(id(arg, "modelId")?, level(arg)?)?,
            "local:remove" => s.remove(id(arg, "modelId")?)?,
            "local:cancel" => {
                s.cancel_install();
                Value::Null
            }
            "local:removeAll" => s.remove_all(),
            "local:stop" => {
                s.stop();
                Value::Null
            }
            "cli:detect" => s.cli_detect(),
            "chat" => serde_json::to_value(s.chat(&chat_request(arg)?)?).map_err(|_| bad("Something went wrong with the AI. Try again."))?,
            "cancelChat" => {
                s.cancel_chat();
                Value::Null
            }
            _ => return Err(bad(INVALID)),
        })
    }

    pub fn shutdown(&self) {
        self.service.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bad_arg(a: Value) {
        let e = chat_request(&a).unwrap_err();
        assert_eq!((e.kind, e.message.as_str()), ("bad", INVALID), "{a}");
    }

    fn good() -> Value {
        json!({ "mode": "local", "system": "s", "messages": [{ "role": "user", "text": "hi" }], "maxTokens": 100, "json": false })
    }

    #[test]
    fn a_good_chat_request_is_accepted_and_extra_fields_are_dropped() {
        let mut a = good();
        a["evil"] = json!("x");
        a["messages"][0]["extra"] = json!(1);
        let r = chat_request(&a).unwrap();
        assert_eq!((r.mode.as_str(), r.max_tokens, r.json, r.messages.len(), r.cli_id), ("local", 100, false, 1, None));
        let cli = chat_request(&json!({ "mode": "cli", "cliId": "goose", "system": "", "messages": [], "maxTokens": 32768, "json": true })).unwrap();
        assert_eq!(cli.cli_id.as_deref(), Some("goose"));
    }

    #[test]
    fn every_wrong_shape_is_refused() {
        bad_arg(json!(null));
        bad_arg(json!([]));
        bad_arg(json!("x"));
        for (k, v) in [
            ("mode", json!("remote")),
            ("system", json!(5)),
            ("messages", json!("x")),
            ("messages", json!([{ "role": "system", "text": "x" }])),
            ("messages", json!([{ "role": "user", "text": 5 }])),
            ("messages", json!([5])),
            ("maxTokens", json!(0)),
            ("maxTokens", json!(32769)),
            ("maxTokens", json!(1.5)),
            ("maxTokens", json!("100")),
            ("json", json!("no")),
        ] {
            let mut a = good();
            a[k] = v;
            bad_arg(a);
        }
        let mut cli = good();
        cli["mode"] = json!("cli");
        bad_arg(cli.clone()); // a CLI call needs a tool id
        cli["cliId"] = json!("Bad Id");
        bad_arg(cli);
        let mut many = good();
        many["messages"] = Value::Array(vec![json!({ "role": "user", "text": "x" }); 61]);
        bad_arg(many);
        let mut long = good();
        long["system"] = json!("x".repeat(100_001));
        bad_arg(long);
        let mut longer = good();
        longer["messages"][0]["text"] = json!("x".repeat(200_001));
        bad_arg(longer);
        let mut missing = good();
        missing.as_object_mut().unwrap().remove("json");
        bad_arg(missing);
    }

    #[test]
    fn ids_and_levels_are_checked() {
        assert_eq!(id(&json!({ "modelId": "qwen3-4b" }), "modelId").unwrap(), "qwen3-4b");
        for v in [json!({ "modelId": "../x" }), json!({ "modelId": "A" }), json!({ "modelId": "" }), json!({ "modelId": "x".repeat(61) }), json!({ "modelId": 5 }), json!({}), json!(null)] {
            assert!(id(&v, "modelId").is_err(), "{v}");
        }
        assert_eq!(level(&json!({ "level": "xhigh" })).unwrap(), "xhigh");
        assert!(level(&json!({ "level": "turbo" })).is_err() && level(&json!({})).is_err());
    }

    #[test]
    fn errors_reach_the_page_as_kind_message_and_an_optional_suggestion() {
        let plain = failure(&AiError::new("disk", "No room."));
        assert_eq!(plain, json!({ "kind": "disk", "message": "No room." }));
        let with = failure(&AiError::new("ram", "Too big.").with_suggestion(json!({ "modelId": "a", "level": "high" })));
        assert_eq!(with["suggestion"]["modelId"], "a");
        let junk = failure(&AiError::new("ram", "x").with_suggestion(json!("not an object")));
        assert!(junk.get("suggestion").is_none());
    }
}
