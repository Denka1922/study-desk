//! The one doorway from the page to sync. Port of the checks in desktop/sync/ipc.js: every call is checked, both which
//! command and exactly what was sent. The window shell only forwards (name, arg) here.

use super::page::PageBridge;
use super::service::{StartArgs, SyncService, MODES};
use serde_json::{json, Value};
use std::sync::Arc;

pub const NAMES: [&str; 6] = ["start", "stop", "forget", "publish", "status", "reply"];
const MAX_DOC: usize = 8 * 1024 * 1024;
const NOT_VALID: &str = "The request was not valid.";

fn need(ok: bool, msg: &str) -> Result<(), String> {
    ok.then_some(()).ok_or_else(|| msg.to_string())
}

fn obj(v: &Value) -> Result<&serde_json::Map<String, Value>, String> {
    v.as_object().ok_or_else(|| NOT_VALID.to_string())
}

fn check_doc(doc: &Value) -> Result<(), String> {
    need(doc.is_object(), "The data is not valid.")?;
    need(serde_json::to_string(doc).is_ok_and(|s| s.len() <= MAX_DOC), "The data is too big to sync.")
}

fn short_text<'a>(o: &'a serde_json::Map<String, Value>, key: &str, max: usize) -> Result<Option<&'a str>, String> {
    match o.get(key) {
        None => Ok(None),
        Some(Value::String(s)) if s.chars().count() <= max => Ok(Some(s)),
        Some(_) => Err(NOT_VALID.to_string()),
    }
}

fn parse_start(a: &Value) -> Result<StartArgs, String> {
    let o = obj(a)?;
    let mode = o.get("mode").and_then(Value::as_str).filter(|m| MODES.contains(m)).ok_or(NOT_VALID)?;
    let secret = o.get("secretB64").and_then(Value::as_str).filter(|s| s.len() == 43 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).ok_or(NOT_VALID)?;
    let device = o.get("deviceId").and_then(Value::as_str).ok_or(NOT_VALID)?;
    need(device.len() == 16 && device.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), NOT_VALID)?;
    let name = short_text(o, "name", 40)?.filter(|n| !n.is_empty()).unwrap_or("This PC");
    let relay_url = short_text(o, "relayUrl", 200)?.unwrap_or("");
    Ok(StartArgs { secret_b64: secret.into(), mode: mode.into(), name: name.into(), relay_url: relay_url.into() })
}

fn parse_publish(a: &Value) -> Result<(String, Value), String> {
    let o = obj(a)?;
    let rev = o.get("rev").and_then(Value::as_str).filter(|r| r.chars().count() <= 128).ok_or(NOT_VALID)?;
    let doc = o.get("doc").unwrap_or(&Value::Null);
    check_doc(doc)?;
    Ok((rev.into(), doc.clone()))
}

fn parse_reply(a: &Value) -> Result<(u64, Option<Value>), String> {
    let o = obj(a)?;
    let id = o.get("id").and_then(Value::as_u64).filter(|i| *i > 0).ok_or(NOT_VALID)?;
    match o.get("ok").and_then(Value::as_bool).ok_or(NOT_VALID)? {
        false => Ok((id, None)),
        true => {
            let v = o.get("value").and_then(Value::as_object).ok_or(NOT_VALID)?;
            let rev = v.get("rev").and_then(Value::as_str).filter(|r| r.chars().count() <= 128).ok_or(NOT_VALID)?;
            let doc = v.get("doc").unwrap_or(&Value::Null);
            check_doc(doc)?;
            Ok((id, Some(json!({ "rev": rev, "doc": doc }))))
        }
    }
}

pub struct SyncApi {
    pub service: SyncService,
    pub page: Arc<PageBridge>,
}

impl SyncApi {
    /// `Ok(value)` is the answer; `Err({message})` is the page's rejection (a short plain text, never a system error).
    pub fn call(&self, name: &str, arg: &Value) -> Result<Value, Value> {
        self.run(name, arg).map_err(|m| json!({ "message": m.chars().take(200).collect::<String>() }))
    }

    fn run(&self, name: &str, arg: &Value) -> Result<Value, String> {
        match name {
            "start" => self.service.start(&parse_start(arg)?),
            "stop" => {
                self.service.stop();
                Ok(json!({}))
            }
            "forget" => {
                self.service.forget();
                Ok(json!({}))
            }
            "publish" => {
                let (rev, doc) = parse_publish(arg)?;
                self.service.publish(&rev, &doc);
                Ok(json!({}))
            }
            "status" => Ok(self.service.status()),
            "reply" => {
                let (id, value) = parse_reply(arg)?;
                self.page.reply(id, value);
                Ok(json!({}))
            }
            _ => Err(NOT_VALID.into()),
        }
    }

    /// The program is closing.
    pub fn shutdown(&self) {
        self.page.shutdown();
        self.service.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::super::page::Page;
    use super::super::relay::{Relay, RelayError, Remote};
    use super::super::service::{Deps, Timing};
    use super::*;
    use crate::sync_crypto::b64url;
    use std::time::Duration;

    struct NullRelay;
    impl Relay for NullRelay {
        fn get(&self) -> Result<Option<Remote>, RelayError> {
            Ok(None)
        }
        fn put(&self, _: &str, _: Option<&str>) -> Result<String, RelayError> {
            Ok("1".into())
        }
        fn del(&self) -> Result<(), RelayError> {
            Ok(())
        }
    }

    fn api() -> SyncApi {
        let page = Arc::new(PageBridge::new(Box::new(|_| true)));
        let p: Arc<dyn Page> = page.clone();
        let deps = Deps {
            page: p,
            emit: Arc::new(|_| {}),
            make_lan: Arc::new(|_, _| Err("no lan in this test".into())),
            make_relay: Arc::new(|_, _| Ok(Arc::new(NullRelay) as Arc<dyn Relay>)),
            addresses: Arc::new(Vec::new),
            now_ms: Arc::new(|| 0),
            hhmm: Arc::new(|_| "00:00".into()),
            timing: Timing { cycle: Duration::from_secs(3600), quick: Duration::from_secs(3600) },
        };
        SyncApi { service: SyncService::new(deps), page }
    }

    fn good_start() -> Value {
        json!({ "secretB64": b64url(&[3u8; 32]), "mode": "net", "deviceId": "0123456789abcdef", "name": "Desk", "relayUrl": "https://relay.example" })
    }

    fn msg(m: &str) -> Value {
        json!({ "message": m })
    }

    #[test]
    fn a_good_start_works_and_defaults_are_filled() {
        let a = api();
        assert_eq!(a.call("start", &good_start()).unwrap()["ok"], true);
        assert_eq!(a.call("status", &Value::Null).unwrap()["state"], "waiting");
        assert_eq!(parse_start(&json!({ "secretB64": b64url(&[3u8; 32]), "mode": "wifi", "deviceId": "0123456789abcdef" })).unwrap(), StartArgs { secret_b64: b64url(&[3u8; 32]), mode: "wifi".into(), name: "This PC".into(), relay_url: String::new() });
        assert_eq!(parse_start(&{ let mut g = good_start(); g["name"] = json!(""); g }).unwrap().name, "This PC");
        assert_eq!(a.call("stop", &Value::Null).unwrap(), json!({}));
        assert_eq!(a.call("status", &Value::Null).unwrap()["state"], "off");
    }

    #[test]
    fn start_refuses_anything_malformed() {
        let a = api();
        let mut cases: Vec<Value> = vec![Value::Null, json!("x"), json!([]), json!({})];
        for (k, v) in [("mode", json!("carrier")), ("mode", json!(1)), ("secretB64", json!("short")), ("secretB64", json!("!".repeat(43))), ("secretB64", json!("a".repeat(44))), ("deviceId", json!("XYZ")), ("deviceId", json!("0123456789ABCDEF")), ("deviceId", json!(5)), ("name", json!(5)), ("name", json!(null)), ("name", json!("n".repeat(41))), ("relayUrl", json!("u".repeat(201))), ("relayUrl", json!(7))] {
            let mut g = good_start();
            g[k] = v;
            cases.push(g);
        }
        for c in cases {
            assert_eq!(a.call("start", &c).unwrap_err(), msg(NOT_VALID), "{c}");
        }
        assert!(!a.service.is_running());
        // an address that is syntactically fine but not https is refused by the service with its own text
        let mut g = good_start();
        g["relayUrl"] = json!("http://evil.example");
        assert_eq!(a.call("start", &g).unwrap_err(), msg("The relay address must start with https://"));
    }

    #[test]
    fn publish_checks_revision_and_data() {
        let a = api();
        assert_eq!(a.call("publish", &json!({"rev": "r", "doc": {"items": {}}})).unwrap(), json!({}));
        for bad in [Value::Null, json!({"doc": {}}), json!({"rev": 1, "doc": {}}), json!({"rev": "r"}), json!({"rev": "r", "doc": []}), json!({"rev": "r".repeat(129), "doc": {}})] {
            assert!(!a.call("publish", &bad).unwrap_err()["message"].as_str().unwrap().is_empty(), "{bad}");
        }
        assert_eq!(a.call("publish", &json!({"rev": "r", "doc": []})).unwrap_err(), msg("The data is not valid."));
        let big = json!({"rev": "r", "doc": {"x": "a".repeat(MAX_DOC + 1)}});
        assert_eq!(a.call("publish", &big).unwrap_err(), msg("The data is too big to sync."));
    }

    #[test]
    fn reply_is_checked_and_reaches_the_waiting_question() {
        let a = api();
        for bad in [json!({"id": 0, "ok": false}), json!({"id": -1, "ok": false}), json!({"id": 1.5, "ok": false}), json!({"id": 1}), json!({"id": 1, "ok": true}), json!({"id": 1, "ok": true, "value": {"rev": 1, "doc": {}}}), json!({"id": 1, "ok": true, "value": {"rev": "r", "doc": 3}}), Value::Null] {
            assert!(a.call("reply", &bad).unwrap_err()["message"].as_str().is_some(), "{bad}");
        }
        assert_eq!(parse_reply(&json!({"id": 4, "ok": false})).unwrap(), (4, None));
        assert_eq!(parse_reply(&json!({"id": 4, "ok": true, "value": {"rev": "r", "doc": {"a": 1}, "extra": 1}})).unwrap(), (4, Some(json!({"rev": "r", "doc": {"a": 1}}))));
        // a reply for a question nobody asked is harmless
        assert_eq!(a.call("reply", &json!({"id": 99, "ok": false})).unwrap(), json!({}));
    }

    #[test]
    fn unknown_commands_are_refused_and_every_name_is_handled() {
        let a = api();
        assert_eq!(a.call("rm -rf", &Value::Null).unwrap_err(), msg(NOT_VALID));
        assert_eq!(a.call("", &Value::Null).unwrap_err(), msg(NOT_VALID));
        for n in NAMES {
            let r = a.call(n, &Value::Null);
            assert!(!matches!(&r, Err(e) if e["message"] == NOT_VALID && !["start", "publish", "reply"].contains(&n)), "{n} is wired");
        }
        assert_eq!(a.call("forget", &Value::Null).unwrap(), json!({}));
    }

    #[test]
    fn error_texts_are_cut_to_200_characters() {
        let a = api();
        let mut g = good_start();
        g["relayUrl"] = json!("x".repeat(150));
        let e = a.call("start", &g).unwrap_err();
        assert!(e["message"].as_str().unwrap().chars().count() <= 200);
    }
}
