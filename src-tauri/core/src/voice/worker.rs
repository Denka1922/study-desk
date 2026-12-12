//! The voice helper process. It loads the engine and one voice (or listening) model, and answers requests from the app one
//! at a time. It is the app's own program started with `--voice-worker <port> <token>`: running the engine apart from the
//! app means a crash in native code only ends this process, and the memory is returned when the helper is stopped.

use super::ears::Tune;
use super::proto::{bytes_to_f32s, read_frame, write_frame};
use super::wav::wav_bytes;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Instant;

/// What the helper must load. `mode` is "tts" or "ears".
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Init {
    pub mode: String,
    pub lib_dir: PathBuf,
    pub kind: String,
    pub pack_dir: PathBuf,
    pub threads: i32,
    #[serde(default)]
    pub vad_model: Option<PathBuf>,
    #[serde(default)]
    pub gain: Option<f32>,
    #[serde(default)]
    pub context: Option<f32>,
}

pub struct Said {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

/// One loaded model.
pub trait Voice {
    fn speak(&mut self, text: &str, sid: i32, speed: f32, lang: &str) -> Result<Said, String>;
    fn hear(&mut self, samples: &[f32]) -> Result<String, String>;
}

pub type Loader<'a> = &'a dyn Fn(&Init) -> Result<Box<dyn Voice>, String>;

fn short(s: &str) -> String {
    s.chars().take(300).collect()
}

fn send(s: &mut TcpStream, head: Value) -> bool {
    write_frame(s, &head, &[]).is_ok()
}

fn panic_text(e: Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_else(|| "The voice engine failed.".into())
}

/// Runs until the app closes the connection. `args` are what follows `--voice-worker`: the port and the token.
pub fn serve(args: &[String], load: Loader) -> i32 {
    let (Some(port), Some(token)) = (args.first().and_then(|p| p.parse::<u16>().ok()), args.get(1)) else { return 2 };
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else { return 3 };
    let _ = s.set_nodelay(true);
    if !send(&mut s, json!({"type": "hello", "token": token})) {
        return 3;
    }
    let mut voice: Option<Box<dyn Voice>> = None;
    loop {
        let Ok(frame) = read_frame(&mut s) else { return 0 }; // the app went away
        let id = frame.head.get("id").cloned();
        let reply = |s: &mut TcpStream, mut v: Value| {
            if let (Some(id), Some(o)) = (&id, v.as_object_mut()) {
                o.insert("id".into(), id.clone());
            }
            send(s, v)
        };
        let ok = match frame.head.get("type").and_then(|t| t.as_str()) {
            Some("init") => match serde_json::from_value::<Init>(frame.head.clone()) {
                Err(_) => send(&mut s, json!({"type": "error", "message": "The voice engine could not start."})),
                Ok(init) => match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load(&init))) {
                    Ok(Ok(v)) => {
                        voice = Some(v);
                        send(&mut s, json!({"type": "ready"}))
                    }
                    Ok(Err(m)) => send(&mut s, json!({"type": "error", "message": short(&m)})),
                    Err(p) => send(&mut s, json!({"type": "error", "message": short(&panic_text(p))})),
                },
            },
            Some("speak") => {
                let t0 = Instant::now();
                let h = &frame.head;
                let (text, out) = (h.get("text").and_then(|v| v.as_str()), h.get("out").and_then(|v| v.as_str()));
                let (sid, speed) = (h.get("sid").and_then(|v| v.as_i64()).unwrap_or(0) as i32, h.get("speed").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32);
                let lang = h.get("lang").and_then(|v| v.as_str()).unwrap_or("en");
                let res = match (voice.as_mut(), text, out) {
                    (Some(v), Some(text), Some(out)) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let said = v.speak(text, sid, speed, lang)?;
                        std::fs::write(out, wav_bytes(&said.samples, said.sample_rate)).map_err(|_| "The sound could not be saved. Check the free disk space.".to_string())?;
                        Ok::<_, String>(said.samples.len() as f64 / said.sample_rate.max(1) as f64)
                    }))
                    .unwrap_or_else(|p| Err(panic_text(p))),
                    _ => Err("The voice engine is not ready.".into()),
                };
                match res {
                    Ok(seconds) => reply(&mut s, json!({"type": "done", "ms": t0.elapsed().as_millis() as u64, "seconds": seconds})),
                    Err(m) => reply(&mut s, json!({"type": "error", "message": short(&m)})),
                }
            }
            Some("hear") => {
                let t0 = Instant::now();
                let res = match (voice.as_mut(), bytes_to_f32s(&frame.bin)) {
                    (Some(v), Some(x)) if !x.is_empty() => {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| v.hear(&x).map(|t| (t, x.len() as f64 / super::ears::RATE as f64)))).unwrap_or_else(|p| Err(panic_text(p)))
                    }
                    (Some(_), _) => Err("There was no sound to listen to.".into()),
                    _ => Err("The voice engine is not ready.".into()),
                };
                match res {
                    Ok((text, seconds)) => reply(&mut s, json!({"type": "done", "text": text, "ms": t0.elapsed().as_millis() as u64, "seconds": seconds})),
                    Err(m) => reply(&mut s, json!({"type": "error", "message": short(&m)})),
                }
            }
            _ => true, // unknown messages are ignored
        };
        if !ok {
            return 0;
        }
    }
}

// ---- the real engine ----------------------------------------------------------------------------------------------

struct Speaker(super::sherpa::Tts);

impl Voice for Speaker {
    fn speak(&mut self, text: &str, sid: i32, speed: f32, lang: &str) -> Result<Said, String> {
        let r = self.0.generate(text, sid, speed, lang)?;
        Ok(Said { samples: r.samples, sample_rate: r.sample_rate })
    }
    fn hear(&mut self, _: &[f32]) -> Result<String, String> {
        Err("This model only speaks.".into())
    }
}

struct Listener {
    lib: std::sync::Arc<super::sherpa::Lib>,
    rec: super::sherpa::Recognizer,
    vad: PathBuf,
    tune: Tune,
}

impl Voice for Listener {
    fn speak(&mut self, _: &str, _: i32, _: f32, _: &str) -> Result<Said, String> {
        Err("This model only listens.".into())
    }
    fn hear(&mut self, samples: &[f32]) -> Result<String, String> {
        super::sherpa::hear_all(&self.lib, &self.rec, &self.vad, samples, self.tune)
    }
}

/// Loads the real engine and model.
pub fn sherpa_loader(init: &Init) -> Result<Box<dyn Voice>, String> {
    let lib = std::sync::Arc::new(super::sherpa::Lib::load(&init.lib_dir)?);
    match init.mode.as_str() {
        "tts" => Ok(Box::new(Speaker(super::sherpa::Tts::new(lib, &init.kind, &init.pack_dir, init.threads)?))),
        "ears" => {
            let vad = init.vad_model.clone().ok_or("The speech finder is missing.")?;
            let rec = super::sherpa::Recognizer::new(lib.clone(), &init.kind, &init.pack_dir, init.threads)?;
            Ok(Box::new(Listener { lib, rec, vad, tune: Tune { gain: init.gain, context: init.context } }))
        }
        _ => Err("unknown voice mode".into()),
    }
}

/// For the app's `main`: when started as the helper, serve and return the exit code; otherwise None.
pub fn run_if_worker(args: &[String]) -> Option<i32> {
    if args.get(1).map(String::as_str) != Some("--voice-worker") {
        return None;
    }
    Some(serve(&args[2..], &sherpa_loader))
}
