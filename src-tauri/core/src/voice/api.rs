//! The only doorway from the page to the voice service. Same rules as ai/api.rs: every argument is checked before the
//! service sees it. Port of desktop/voice/ipc.js. Speaking and listening carry sound, so they have their own entry points
//! (the shell sends the sound as raw bytes, not as JSON text).

use super::error::{VoiceError, KINDS};
use super::service::{Sound, SpeakArgs, VoiceService};
use serde_json::Value;
use std::sync::Arc;

pub const JSON_NAMES: [&str; 10] = ["status", "install", "cancel", "remove", "removeAll", "refreshStudio", "cancelSpeak", "listenInstall", "listenRemove", "cancelHear"];
pub const MAX_SAMPLES: usize = 16_000 * 120; // two minutes of 16 kHz sound

const INVALID: &str = "The request was not valid.";

fn bad() -> VoiceError {
    VoiceError::bad(INVALID)
}

fn need(c: bool) -> Result<(), VoiceError> {
    if c {
        Ok(())
    } else {
        Err(bad())
    }
}

fn id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 60 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

fn voice_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b' ' | b'.' | b':' | b'@' | b'-'))
}

fn lang_ok(s: &str) -> bool {
    (2..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase())
}

fn pack_id(a: &Value) -> Result<&str, VoiceError> {
    let s = a.as_object().and_then(|o| o.get("packId")).and_then(Value::as_str).ok_or_else(bad)?;
    need(id_ok(s))?;
    Ok(s)
}

/// What the page sees when a call fails: the kind and message when they are known, a plain sentence otherwise.
pub fn failure(e: &VoiceError) -> Value {
    if KINDS.contains(&e.kind) && !e.message.is_empty() {
        e.to_value()
    } else {
        VoiceError::bad("The voice did not work. Try again.").to_value()
    }
}

pub struct VoiceApi {
    pub service: Arc<VoiceService>,
}

impl VoiceApi {
    pub fn new(service: Arc<VoiceService>) -> Self {
        VoiceApi { service }
    }

    pub fn call(&self, name: &str, arg: &Value) -> Result<Value, Value> {
        self.json(name, arg).map_err(|e| failure(&e))
    }

    fn json(&self, name: &str, arg: &Value) -> Result<Value, VoiceError> {
        let s = &self.service;
        match name {
            "status" => Ok(s.status()),
            "refreshStudio" => Ok(s.refresh_studio()),
            "cancel" => Ok(s.cancel_install()),
            "removeAll" => Ok(s.remove_all()),
            "cancelSpeak" => Ok(s.cancel_speak()),
            "cancelHear" => Ok(s.cancel_hear()),
            "install" => s.install(pack_id(arg)?),
            "remove" => s.remove(pack_id(arg)?),
            "listenInstall" => s.listen_install(pack_id(arg)?),
            "listenRemove" => s.listen_remove(pack_id(arg)?),
            _ => Err(bad()),
        }
    }

    /// `{source, voiceId, text, speed, packId?, lang?}`
    pub fn speak(&self, arg: &Value) -> Result<Sound, Value> {
        let a = check_speak(arg).map_err(|e| failure(&e))?;
        self.service.speak(&a).map_err(|e| failure(&e))
    }

    /// `samples` are mono 16 kHz 32-bit floats, little endian.
    pub fn hear(&self, pack_id: &str, lang: &str, samples: &[u8]) -> Result<Value, Value> {
        let x = check_hear(pack_id, lang, samples).map_err(|e| failure(&e))?;
        self.service.hear(pack_id, lang, x).map_err(|e| failure(&e))
    }

    pub fn shutdown(&self) {
        self.service.shutdown();
    }
}

fn check_speak(a: &Value) -> Result<SpeakArgs, VoiceError> {
    let o = a.as_object().ok_or_else(bad)?;
    let source = o.get("source").and_then(Value::as_str).filter(|s| *s == "pack" || *s == "studio").ok_or_else(bad)?;
    let voice_id = o.get("voiceId").and_then(Value::as_str).filter(|s| voice_ok(s)).ok_or_else(bad)?;
    let text = o.get("text").and_then(Value::as_str).filter(|t| (1..=1000).contains(&t.chars().count())).ok_or_else(bad)?;
    let speed = o.get("speed").and_then(Value::as_f64).filter(|s| (0.5..=2.0).contains(s)).ok_or_else(bad)?;
    let (mut pack, mut lang) = (String::new(), String::new());
    if source == "pack" {
        pack = o.get("packId").and_then(Value::as_str).filter(|s| id_ok(s)).ok_or_else(bad)?.to_string();
        lang = o.get("lang").and_then(Value::as_str).filter(|s| lang_ok(s)).ok_or_else(bad)?.to_string();
    }
    Ok(SpeakArgs { source: source.into(), voice_id: voice_id.into(), text: text.into(), speed, pack_id: pack, lang })
}

fn check_hear(pack_id: &str, lang: &str, samples: &[u8]) -> Result<Vec<f32>, VoiceError> {
    need(id_ok(pack_id) && lang_ok(lang))?;
    need(!samples.is_empty() && samples.len() % 4 == 0 && samples.len() / 4 <= MAX_SAMPLES)?;
    Ok(samples.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn speak_arguments_are_checked() {
        let ok = json!({"source": "pack", "voiceId": "af_heart", "text": "Hi", "speed": 1.0, "packId": "kokoro-en", "lang": "en"});
        let a = check_speak(&ok).unwrap();
        assert_eq!((a.pack_id.as_str(), a.lang.as_str(), a.speed), ("kokoro-en", "en", 1.0));
        let studio = json!({"source": "studio", "voiceId": "My Voice:2", "text": "Hi", "speed": 2});
        assert_eq!(check_speak(&studio).unwrap().source, "studio");
        let mut cases = vec![];
        for (k, v) in [("source", json!("other")), ("voiceId", json!("a/b")), ("voiceId", json!("")), ("text", json!("")), ("text", json!("x".repeat(1001))), ("text", json!(5)), ("speed", json!(0.4)), ("speed", json!(2.1)), ("speed", json!("1")), ("packId", json!("Bad Id")), ("lang", json!("EN")), ("lang", json!("english"))] {
            let mut x = ok.clone();
            x[k] = v.clone();
            cases.push((k, v, x));
        }
        for (k, v, x) in cases {
            assert!(check_speak(&x).is_err(), "{k}={v}");
        }
        assert!(check_speak(&json!("text")).is_err() && check_speak(&json!(null)).is_err() && check_speak(&json!([])).is_err());
        let mut no_pack = ok.clone();
        no_pack.as_object_mut().unwrap().remove("packId");
        assert!(check_speak(&no_pack).is_err(), "a pack voice needs its pack");
        let mut counted = ok.clone();
        counted["text"] = json!("é".repeat(1000));
        assert!(check_speak(&counted).is_ok(), "1000 letters, not 1000 bytes");
    }

    #[test]
    fn recordings_are_checked() {
        let x = [0.5f32, -0.25].iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
        assert_eq!(check_hear("moonshine-en", "en", &x).unwrap(), [0.5, -0.25]);
        assert!(check_hear("moonshine-en", "en", &[]).is_err());
        assert!(check_hear("moonshine-en", "en", &[1, 2, 3]).is_err());
        assert!(check_hear("Moon", "en", &x).is_err());
        assert!(check_hear("moonshine-en", "e", &x).is_err());
        assert!(check_hear("moonshine-en", "en", &vec![0u8; (MAX_SAMPLES + 1) * 4]).is_err());
        assert!(check_hear("moonshine-en", "en", &vec![0u8; MAX_SAMPLES * 4]).is_ok());
    }

    #[test]
    fn failures_keep_known_kinds_and_hide_everything_else() {
        assert_eq!(failure(&VoiceError::new("timeout", "Too slow.")), json!({"kind": "timeout", "message": "Too slow."}));
        let odd = VoiceError { kind: "weird", message: "secret path /home/x".into() };
        assert_eq!(failure(&odd), json!({"kind": "bad", "message": "The voice did not work. Try again."}));
        let empty = VoiceError { kind: "engine", message: String::new() };
        assert_eq!(failure(&empty)["kind"], "bad");
    }

    #[test]
    fn ids_and_voice_names() {
        assert!(id_ok("kokoro-en") && id_ok("a.b_c-1") && !id_ok("A") && !id_ok("") && !id_ok(&"a".repeat(61)) && !id_ok("a b"));
        assert!(voice_ok("af_heart") && voice_ok("Voice 1:x@y.z-2") && !voice_ok("a/b") && !voice_ok("a;b") && !voice_ok(&"a".repeat(81)));
    }
}
