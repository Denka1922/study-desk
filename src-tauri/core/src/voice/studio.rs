//! Optional link to VoiceStudio (https://github.com/debpalash/VoiceStudio), a separate program the student installs
//! themselves. Study Desk never bundles or downloads it; it only talks to it on this device, over localhost.

use super::error::VoiceError;
use crate::ai::local_http::{request, request_with_connect, Fail};
use serde_json::Value;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub const PORT: u16 = 3900;
const FIND_TIMEOUT: Duration = Duration::from_millis(1500);
/// Long enough for a program on this device to accept, short enough that "nobody is there" is quick even on Windows.
const FIND_CONNECT: Duration = Duration::from_millis(300);
const SPEAK_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const MAX_WAV: usize = 60 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioVoice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StudioState {
    pub found: bool,
    pub voices: Vec<StudioVoice>,
}

impl StudioState {
    pub fn to_value(&self) -> Value {
        serde_json::json!({ "found": self.found, "voices": self.voices.iter().map(|v| serde_json::json!({ "id": v.id, "name": v.name })).collect::<Vec<_>>() })
    }
}

fn voice_id_ok(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= 80 && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | ' ' | '.' | ':' | '@' | '-'))
}

/// The voices out of VoiceStudio's answer: a list of strings or of objects with an id, name or voice_id.
pub fn read_voices(json: &Value) -> Vec<StudioVoice> {
    let list = match json {
        Value::Array(a) => a.clone(),
        Value::Object(o) => o.get("voices").or_else(|| o.get("data")).and_then(|v| v.as_array()).cloned().unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for v in list {
        let id = match &v {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => ["id", "name", "voice_id"].iter().find_map(|k| o.get(*k).and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(str::to_string)),
            _ => None,
        };
        let Some(id) = id.filter(|s| voice_id_ok(s)) else { continue };
        let name = match &v {
            Value::Object(o) => o.get("name").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).unwrap_or(&id).to_string(),
            _ => id.clone(),
        };
        out.push(StudioVoice { name: name.chars().take(60).collect(), id });
        if out.len() >= 60 {
            break;
        }
    }
    out
}

pub struct Studio {
    port: u16,
}

impl Default for Studio {
    fn default() -> Self {
        Studio { port: PORT }
    }
}

impl Studio {
    pub fn on_port(port: u16) -> Self {
        Studio { port }
    }

    fn get_json(&self, path: &str) -> Option<Value> {
        let never = AtomicBool::new(false);
        let (status, body) = request_with_connect(self.port, "GET", path, &[], None, &never, FIND_TIMEOUT, FIND_CONNECT).ok()?;
        if status != 200 {
            return None;
        }
        serde_json::from_slice(&body).ok()
    }

    /// Not found is normal: most computers do not have it.
    pub fn detect(&self) -> StudioState {
        if self.get_json("/health").is_none() {
            return StudioState::default();
        }
        let mut voices = self.get_json("/v1/audio/voices").map(|j| read_voices(&j)).unwrap_or_default();
        if voices.is_empty() {
            voices.push(StudioVoice { id: "default".into(), name: "Default voice".into() });
        }
        StudioState { found: true, voices }
    }

    pub fn speak(&self, text: &str, voice: &str, speed: f64, cancel: &AtomicBool) -> Result<Vec<u8>, VoiceError> {
        self.speak_with(text, voice, speed, cancel, SPEAK_TIMEOUT)
    }

    fn speak_with(&self, text: &str, voice: &str, speed: f64, cancel: &AtomicBool, timeout: Duration) -> Result<Vec<u8>, VoiceError> {
        let body = serde_json::json!({ "input": text, "voice": voice, "speed": speed, "response_format": "wav" }).to_string();
        let headers = [("Content-Type", "application/json".to_string())];
        let (status, wav) = request(self.port, "POST", "/v1/audio/speech", &headers, Some(body.as_bytes()), cancel, timeout).map_err(|f| match f {
            Fail::Cancelled => VoiceError::cancelled("The voice was stopped."),
            Fail::Timeout => VoiceError::new("timeout", "VoiceStudio took too long. A lighter voice may be faster."),
            Fail::Network => VoiceError::new("network", "Could not reach VoiceStudio on this device. Is it still running?"),
        })?;
        if status != 200 {
            return Err(VoiceError::engine(format!("VoiceStudio could not read this text (it answered {status}).")));
        }
        if wav.len() > MAX_WAV {
            return Err(VoiceError::engine("VoiceStudio sent too much audio."));
        }
        if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
            return Err(VoiceError::engine("VoiceStudio did not send a WAV file."));
        }
        Ok(wav)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::local_http::testing::serve_once;
    use serde_json::json;

    fn http(status: &str, ctype: &str, body: &[u8]) -> Vec<u8> {
        let mut v = format!("HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
        v.extend_from_slice(body);
        v
    }

    fn wav() -> Vec<u8> {
        super::super::wav::wav_bytes(&[0.0, 0.5], 16000)
    }

    #[test]
    fn voices_are_read_from_several_shapes() {
        assert_eq!(read_voices(&json!(["a", "b c"])).len(), 2);
        let v = read_voices(&json!({"voices": [{"id": "x", "name": "Ex"}, {"name": "n"}, {"voice_id": "v1"}, 7, {"id": "bad/path"}, {"id": "bad;id"}]}));
        assert_eq!(v, [StudioVoice { id: "x".into(), name: "Ex".into() }, StudioVoice { id: "n".into(), name: "n".into() }, StudioVoice { id: "v1".into(), name: "v1".into() }]);
        assert_eq!(read_voices(&json!({"data": ["d"]})).len(), 1);
        assert!(read_voices(&json!("nothing")).is_empty());
        let many: Vec<String> = (0..100).map(|i| format!("v{i}")).collect();
        assert_eq!(read_voices(&json!(many)).len(), 60);
    }

    #[test]
    fn not_found_is_normal() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        assert_eq!(Studio::on_port(port).detect(), StudioState::default());
    }

    #[test]
    fn detect_finds_it_and_falls_back_to_a_default_voice() {
        let (port, h) = serve_once(http("200 OK", "application/json", b"{}"), 0);
        // the second request (voices) finds nobody listening any more, which still counts as found with the default voice
        let s = Studio::on_port(port).detect();
        h.join().unwrap();
        assert!(s.found);
        assert_eq!(s.voices, [StudioVoice { id: "default".into(), name: "Default voice".into() }]);
    }

    #[test]
    fn speak_returns_a_real_wav() {
        let (port, h) = serve_once(http("200 OK", "audio/wav", &wav()), 0);
        let out = Studio::on_port(port).speak("hello", "v1", 1.0, &AtomicBool::new(false)).unwrap();
        assert_eq!(out, wav());
        let seen = h.join().unwrap();
        assert!(seen.contains("POST /v1/audio/speech"), "{seen}");
        assert!(seen.contains(r#""response_format":"wav""#) && seen.contains(r#""voice":"v1""#), "{seen}");
    }

    #[test]
    fn bad_answers_are_refused() {
        let (p1, h1) = serve_once(http("200 OK", "audio/wav", b"this is not a wav file at all, just text........"), 0);
        let e = Studio::on_port(p1).speak("x", "v", 1.0, &AtomicBool::new(false)).unwrap_err();
        h1.join().unwrap();
        assert_eq!((e.kind, e.message.as_str()), ("engine", "VoiceStudio did not send a WAV file."));
        let (p2, h2) = serve_once(http("500 Oops", "text/plain", b"no"), 0);
        let e = Studio::on_port(p2).speak("x", "v", 1.0, &AtomicBool::new(false)).unwrap_err();
        h2.join().unwrap();
        assert_eq!(e.kind, "engine");
        assert!(e.message.contains("500"));
    }

    #[test]
    fn slow_and_stopped_requests_report_their_kind() {
        let (p1, h1) = serve_once(http("200 OK", "audio/wav", &wav()), 1500);
        let e = Studio::on_port(p1).speak_with("x", "v", 1.0, &AtomicBool::new(false), Duration::from_millis(300)).unwrap_err();
        assert_eq!(e.kind, "timeout");
        let _ = h1.join();
        let (p2, h2) = serve_once(http("200 OK", "audio/wav", &wav()), 1500);
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            s2.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let e = Studio::on_port(p2).speak("x", "v", 1.0, &stop).unwrap_err();
        assert_eq!(e.kind, "cancelled");
        let _ = h2.join();
    }
}
