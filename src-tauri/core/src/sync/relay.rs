//! Talks to the user's own relay (relay/worker.js). Everything it sends is already sealed; see SYNC.md.
//! Port of desktop/sync/relay-client.js. The HTTP call itself sits behind `Http`, so the logic is tested without a network.

use crate::sync_crypto::Keys;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bad,
    Network,
    Auth,
    TooBig,
    Conflict,
    Server,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct RelayError {
    pub kind: Kind,
    pub message: String,
    /// for a conflict: the revision someone else wrote
    pub rev: Option<String>,
}

impl RelayError {
    fn new(kind: Kind, message: &str) -> Self {
        RelayError { kind, message: message.to_string(), rev: None }
    }
}

pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Option<String>,
}

pub struct HttpResponse {
    pub status: u16,
    pub text: String,
}

/// The relay could not be reached at all (no answer, not even an error answer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkError;

/// One request, one answer.
pub trait Http: Send + Sync {
    fn send(&self, req: HttpRequest) -> Result<HttpResponse, NetworkError>;
}

/// The real network, with rustls. Redirects are not followed (a relay never redirects), and a 4xx/5xx is an answer, not an error.
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn new(timeout: Duration) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).tls_config(crate::ai::download::platform_tls()).max_redirects(0).timeout_global(Some(timeout)).build().into();
        UreqHttp { agent }
    }
}

impl Http for UreqHttp {
    fn send(&self, req: HttpRequest) -> Result<HttpResponse, NetworkError> {
        let mut b = ureq::http::Request::builder().method(req.method).uri(&req.url);
        for (k, v) in &req.headers {
            b = b.header(*k, v);
        }
        let request = b.body(req.body.unwrap_or_default()).map_err(|_| NetworkError)?;
        let mut res = self.agent.run(request).map_err(|_| NetworkError)?;
        let status = res.status().as_u16();
        let text = res.body_mut().read_to_string().map_err(|_| NetworkError)?;
        Ok(HttpResponse { status, text })
    }
}

/// https only (plain http only for this computer, to try things out), no login in the address, no query, at most 200 characters.
pub fn clean_relay_url(v: &str) -> Option<String> {
    let u = Url::parse(v.trim()).ok()?;
    let local = matches!(u.host_str(), Some("127.0.0.1" | "localhost"));
    if !(u.scheme() == "https" || (u.scheme() == "http" && local)) {
        return None;
    }
    if u.host_str().is_none_or(str::is_empty) || !u.username().is_empty() || u.password().is_some() || u.query().is_some_and(|q| !q.is_empty()) || u.fragment().is_some_and(|f| !f.is_empty()) || u.as_str().len() > 200 {
        return None;
    }
    let base = format!("{}{}", u.origin().ascii_serialization(), u.path());
    Some(base.trim_end_matches('/').to_string())
}

fn json_obj(t: &str) -> Option<Value> {
    serde_json::from_str::<Value>(t).ok().filter(Value::is_object)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub rev: String,
    pub body: String,
}

/// What the sync service needs from a relay. `RelayClient` is the real one; tests use a fake.
pub trait Relay: Send + Sync {
    fn get(&self) -> Result<Option<Remote>, RelayError>;
    fn put(&self, body: &str, prev: Option<&str>) -> Result<String, RelayError>;
    fn del(&self) -> Result<(), RelayError>;
}

pub struct RelayClient {
    base: String,
    room: String,
    auth: String,
    http: Arc<dyn Http>,
}

impl RelayClient {
    pub fn new(base_url: &str, keys: &Keys, http: Arc<dyn Http>) -> Result<Self, RelayError> {
        let base = clean_relay_url(base_url).ok_or_else(|| RelayError::new(Kind::Bad, "The relay address must start with https://"))?;
        let room = format!("{base}/v1/room/{}", keys.room);
        Ok(RelayClient { base, room, auth: format!("Bearer {}", keys.token), http })
    }

    fn call(&self, method: &'static str, url: &str, headers: Vec<(&'static str, String)>, body: Option<String>) -> Result<HttpResponse, RelayError> {
        self.http.send(HttpRequest { method, url: url.to_string(), headers, body }).map_err(|_| RelayError::new(Kind::Network, "Cannot reach the relay."))
    }

    fn fail_for(r: &HttpResponse) -> RelayError {
        match r.status {
            401 => RelayError::new(Kind::Auth, "The relay says this connection is not recognised."),
            413 => RelayError::new(Kind::TooBig, "Your data is too big for the relay (2 MB)."),
            409 => RelayError { kind: Kind::Conflict, message: "Another device wrote first.".into(), rev: Some(json_obj(&r.text).and_then(|o| o["rev"].as_str().map(String::from)).unwrap_or_default()) },
            s => RelayError::new(Kind::Server, &format!("The relay had a problem ({s}).")),
        }
    }

    pub fn health(&self) -> Result<bool, RelayError> {
        let r = self.call("GET", &format!("{}/v1/health", self.base), vec![], None)?;
        Ok(r.status == 200 && json_obj(&r.text).is_some_and(|o| o["ok"] == json!(true) && o["app"] == json!("study-desk-relay")))
    }
}

impl Relay for RelayClient {
    fn get(&self) -> Result<Option<Remote>, RelayError> {
        let r = self.call("GET", &self.room, vec![("authorization", self.auth.clone())], None)?;
        if r.status == 404 {
            return Ok(None);
        }
        if r.status != 200 {
            return Err(Self::fail_for(&r));
        }
        let o = json_obj(&r.text).ok_or_else(|| RelayError::new(Kind::Bad, "The relay answered something unexpected."))?;
        match (o["rev"].as_str(), o["body"].as_str()) {
            (Some(rev), Some(body)) => Ok(Some(Remote { rev: rev.to_string(), body: body.to_string() })),
            _ => Err(RelayError::new(Kind::Bad, "The relay answered something unexpected.")),
        }
    }

    fn put(&self, body: &str, prev: Option<&str>) -> Result<String, RelayError> {
        let payload = match prev {
            Some(p) => json!({ "body": body, "prev": p }),
            None => json!({ "body": body }),
        };
        let r = self.call("PUT", &self.room, vec![("authorization", self.auth.clone()), ("content-type", "application/json".into())], Some(payload.to_string()))?;
        if r.status != 200 {
            return Err(Self::fail_for(&r));
        }
        json_obj(&r.text).and_then(|o| o["rev"].as_str().map(String::from)).ok_or_else(|| RelayError::new(Kind::Bad, "The relay answered something unexpected."))
    }

    fn del(&self) -> Result<(), RelayError> {
        let r = self.call("DELETE", &self.room, vec![("authorization", self.auth.clone())], None)?;
        if r.status != 204 && r.status != 200 {
            return Err(Self::fail_for(&r));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_crypto::derive_keys;
    use std::sync::Mutex;

    /// Plays the relay: a script of answers, and a log of what was asked.
    type Seen = (String, String, Vec<(String, String)>, Option<String>);
    type Answer = Result<(u16, &'static str), ()>;
    struct Fake {
        answers: Mutex<Vec<Answer>>,
        seen: Mutex<Vec<Seen>>,
    }
    impl Fake {
        fn new(a: Vec<Answer>) -> Arc<Fake> {
            Arc::new(Fake { answers: Mutex::new(a), seen: Mutex::new(vec![]) })
        }
    }
    impl Http for Fake {
        fn send(&self, r: HttpRequest) -> Result<HttpResponse, NetworkError> {
            self.seen.lock().unwrap().push((r.method.into(), r.url, r.headers.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), r.body));
            self.answers.lock().unwrap().remove(0).map(|(status, t)| HttpResponse { status, text: t.into() }).map_err(|_| NetworkError)
        }
    }

    fn client(f: &Arc<Fake>) -> RelayClient {
        RelayClient::new("https://sd-relay.example.workers.dev/", &derive_keys(&[0u8; 32]).unwrap(), f.clone()).unwrap()
    }

    #[test]
    fn address_rules() {
        assert_eq!(clean_relay_url("https://a.example.workers.dev").as_deref(), Some("https://a.example.workers.dev"));
        assert_eq!(clean_relay_url("  https://a.example/relay//  ").as_deref(), Some("https://a.example/relay"));
        assert_eq!(clean_relay_url("https://a.example:8443/x/").as_deref(), Some("https://a.example:8443/x"));
        assert_eq!(clean_relay_url("http://localhost:8787").as_deref(), Some("http://localhost:8787"));
        assert_eq!(clean_relay_url("http://127.0.0.1:8787/").as_deref(), Some("http://127.0.0.1:8787"));
        for bad in ["http://a.example", "ftp://a.example", "https://u:p@a.example", "https://u@a.example", "https://a.example/?x=1", "https://a.example/#h", "javascript:1", "", "not a url", &format!("https://a.example/{}", "p".repeat(200))] {
            assert_eq!(clean_relay_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_bad_address_is_refused_with_the_plain_message() {
        let f = Fake::new(vec![]);
        let e = RelayClient::new("http://evil.example", &derive_keys(&[0u8; 32]).unwrap(), f).err().unwrap();
        assert_eq!((e.kind, e.message.as_str()), (Kind::Bad, "The relay address must start with https://"));
    }

    #[test]
    fn get_sends_the_room_and_token_and_reads_the_answer() {
        let f = Fake::new(vec![Ok((200, r#"{"rev":"3","body":"sealed"}"#)), Ok((404, ""))]);
        let c = client(&f);
        assert_eq!(c.get().unwrap(), Some(Remote { rev: "3".into(), body: "sealed".into() }));
        assert_eq!(c.get().unwrap(), None);
        let keys = derive_keys(&[0u8; 32]).unwrap();
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "GET");
        assert_eq!(seen[0].1, format!("https://sd-relay.example.workers.dev/v1/room/{}", keys.room));
        assert_eq!(seen[0].2, vec![("authorization".to_string(), format!("Bearer {}", keys.token))]);
    }

    #[test]
    fn put_sends_prev_only_when_given() {
        let f = Fake::new(vec![Ok((200, r#"{"rev":"1"}"#)), Ok((200, r#"{"rev":"2"}"#))]);
        let c = client(&f);
        assert_eq!(c.put("b", None).unwrap(), "1");
        assert_eq!(c.put("b", Some("1")).unwrap(), "2");
        let seen = f.seen.lock().unwrap();
        assert_eq!(serde_json::from_str::<Value>(seen[0].3.as_ref().unwrap()).unwrap(), json!({"body": "b"}));
        assert_eq!(serde_json::from_str::<Value>(seen[1].3.as_ref().unwrap()).unwrap(), json!({"body": "b", "prev": "1"}));
        assert!(seen[0].2.contains(&("content-type".to_string(), "application/json".to_string())));
    }

    #[test]
    fn errors_map_like_the_node_client() {
        let f = Fake::new(vec![Ok((401, "")), Ok((413, "")), Ok((409, r#"{"rev":"7"}"#)), Ok((409, "garbage")), Ok((500, "")), Err(()), Ok((200, "[]")), Ok((200, r#"{"rev":1,"body":"x"}"#))]);
        let c = client(&f);
        assert_eq!(c.get().unwrap_err().kind, Kind::Auth);
        assert_eq!(c.get().unwrap_err().kind, Kind::TooBig);
        let conflict = c.put("b", Some("1")).unwrap_err();
        assert_eq!((conflict.kind, conflict.rev.as_deref()), (Kind::Conflict, Some("7")));
        assert_eq!(c.put("b", Some("1")).unwrap_err().rev.as_deref(), Some(""));
        let server = c.get().unwrap_err();
        assert_eq!((server.kind, server.message.as_str()), (Kind::Server, "The relay had a problem (500)."));
        assert_eq!(c.get().unwrap_err(), RelayError::new(Kind::Network, "Cannot reach the relay."));
        assert_eq!(c.get().unwrap_err().kind, Kind::Bad);
        assert_eq!(c.get().unwrap_err().kind, Kind::Bad); // rev must be a string
    }

    #[test]
    fn delete_and_health() {
        let f = Fake::new(vec![Ok((204, "")), Ok((200, "")), Ok((401, "")), Ok((200, r#"{"ok":true,"app":"study-desk-relay"}"#)), Ok((200, r#"{"ok":true,"app":"other"}"#)), Ok((500, ""))]);
        let c = client(&f);
        assert!(c.del().is_ok() && c.del().is_ok());
        assert_eq!(c.del().unwrap_err().kind, Kind::Auth);
        assert!(c.health().unwrap());
        assert!(!c.health().unwrap());
        assert!(!c.health().unwrap());
        assert_eq!(f.seen.lock().unwrap()[3].1, "https://sd-relay.example.workers.dev/v1/health");
    }
}
