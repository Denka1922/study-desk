//! The voice service with a stand-in helper process (real engine not needed) and a stand-in downloader.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studydesk_core::ai::hardware::{Gpu, Hardware};
use studydesk_core::voice::catalog::{Asset, Catalog};
use studydesk_core::voice::error::VoiceError;
use studydesk_core::voice::host::{Host, HostConfig};
use studydesk_core::voice::install::Backend;
use studydesk_core::voice::service::{SpeakArgs, VoiceService};
use studydesk_core::voice::studio::Studio;

struct FakeBackend {
    downloads: Mutex<Vec<String>>,
    /// how long each download takes (it checks the cancel flag while waiting)
    delay_ms: u64,
}

impl Backend for FakeBackend {
    fn download(&self, a: &Asset, dest: &Path, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), VoiceError> {
        self.downloads.lock().unwrap().push(a.file.clone());
        let steps = (self.delay_ms / 10).max(1);
        for i in 1..=steps {
            if cancel.load(Ordering::SeqCst) {
                return Err(VoiceError::cancelled("The download was cancelled."));
            }
            std::thread::sleep(Duration::from_millis(10));
            progress(a.size_bytes * i / steps);
        }
        fs::write(dest, a.file.as_bytes()).unwrap();
        Ok(())
    }
    fn extract(&self, archive: &Path, dest: &Path) -> Result<(), VoiceError> {
        let name = archive.file_name().unwrap().to_string_lossy().to_string();
        let files: Vec<String> = if name.starts_with("sherpa-onnx-win") {
            vec!["package/sherpa-onnx-c-api.dll".into(), "package/onnxruntime.dll".into()]
        } else {
            let c = Catalog::shipped();
            let inner = c.packs.iter().find(|p| p.file == name).map(|p| p.dir.clone()).or_else(|| c.ears.as_ref().unwrap().packs.iter().find(|p| p.file.as_deref() == Some(&name)).map(|p| p.dir.clone())).unwrap();
            ["model.int8.onnx", "tokens.txt", "encoder_model.ort", "decoder_model_merged.ort", "voices.bin"].iter().map(|f| format!("{inner}/{f}")).collect()
        };
        for f in files {
            let p = dest.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
        Ok(())
    }
    fn sign(&self, _: &Path) -> Result<(), VoiceError> {
        Ok(())
    }
}

fn hw() -> Hardware {
    Hardware { platform: "win32".into(), arch: "x64".into(), total_ram_bytes: 16 << 30, free_ram_bytes: 8 << 30, cores: 8, gpu: Gpu { present: false, vendor: String::new(), name: String::new() }, apple_silicon: false }
}

struct Rig {
    dir: tempfile::TempDir,
    svc: Arc<VoiceService>,
    events: Arc<Mutex<Vec<Value>>>,
    backend: Arc<FakeBackend>,
}

fn host(request_ms: u64) -> Host {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_fake_voice_worker"));
    let mut c = HostConfig::voice(Box::new(move || Command::new(&exe)));
    c.request_timeout = Duration::from_millis(request_ms);
    Host::new(c)
}

fn rig_with(catalog: Catalog, delay_ms: u64) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let ev = events.clone();
    let backend = Arc::new(FakeBackend { downloads: Mutex::new(vec![]), delay_ms });
    let free_port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let svc = VoiceService::new(dir.path().to_path_buf(), catalog, hw(), backend.clone(), host(20_000), host(20_000), Studio::on_port(free_port), Arc::new(move |v| ev.lock().unwrap().push(v))).with_progress_gap(Duration::from_millis(0));
    Rig { dir, svc: Arc::new(svc), events, backend }
}

fn rig() -> Rig {
    rig_with(Catalog::shipped(), 20)
}

fn say(pack: &str, voice: &str, text: &str, lang: &str) -> SpeakArgs {
    SpeakArgs { source: "pack".into(), voice_id: voice.into(), text: text.into(), speed: 1.0, pack_id: pack.into(), lang: lang.into() }
}

fn installed(r: &Rig) {
    r.svc.install("kokoro-en").unwrap();
}

#[test]
fn status_of_a_fresh_device() {
    let r = rig();
    let s = r.svc.status();
    assert_eq!(s["available"], true);
    assert_eq!(s["engine"]["installed"], false);
    assert_eq!(s["engine"]["sizeBytes"], Catalog::shipped().engine.platforms["win-x64"].size_bytes);
    assert_eq!(s["packs"].as_array().unwrap().len(), 2);
    assert_eq!(s["packs"][0]["id"], "kokoro-en");
    assert_eq!(s["packs"][0]["installed"], false);
    assert!(s["packs"][0]["voices"][0]["id"].is_string() && s["packs"][0]["voices"][0].get("note").is_some());
    assert_eq!(s["listen"]["ready"], false);
    assert!(s["listen"]["packs"][0]["credit"].is_string());
    assert_eq!(s["studio"], json!({"found": false, "voices": []}));
    assert_eq!(s["installing"], "");
}

#[test]
fn install_reports_progress_and_the_voice_then_speaks_and_is_remembered() {
    let r = rig();
    let out = r.svc.install("kokoro-en").unwrap();
    assert_eq!(out["packs"][0]["installed"], true);
    let ev = r.events.lock().unwrap().clone();
    let last = ev.last().unwrap();
    assert_eq!((last["packId"].as_str(), last["done"] == last["total"]), (Some("kokoro-en"), true));
    let c = Catalog::shipped();
    assert_eq!(last["total"], c.engine.platforms["win-x64"].size_bytes + c.pack("kokoro-en").unwrap().size_bytes);
    let dones: Vec<u64> = ev.iter().map(|e| e["done"].as_u64().unwrap()).collect();
    assert!(dones.windows(2).all(|w| w[0] <= w[1]), "progress never goes back: {dones:?}");
    assert_eq!(r.backend.downloads.lock().unwrap().len(), 2, "the engine and the voice");
    assert_eq!(r.svc.status()["engine"]["installed"], true);

    let s1 = r.svc.speak(&say("kokoro-en", "af_heart", "Hello   world ", "en")).unwrap();
    assert!(!s1.cached && s1.wav.starts_with(b"RIFF"));
    let s2 = r.svc.speak(&say("kokoro-en", "af_heart", "Hello world", "en")).unwrap();
    assert!(s2.cached, "the same line, whitespace aside, comes from the cache");
    assert_eq!(s1.wav, s2.wav);
    let other = r.svc.speak(&say("kokoro-en", "af_bella", "Hello world", "en")).unwrap();
    assert!(!other.cached);
    // the cache folder is the same place the settings page clears
    assert!(r.dir.path().join("voice/cache").is_dir());
    r.svc.clear_cache();
    assert!(!r.svc.speak(&say("kokoro-en", "af_heart", "Hello world", "en")).unwrap().cached);
}

#[test]
fn a_second_install_waits_its_turn_and_cancel_stops_the_running_one() {
    let r = rig_with(Catalog::shipped(), 1500);
    let svc = r.svc.clone();
    let t = std::thread::spawn(move || svc.install("kokoro-en"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(r.svc.status()["installing"], "kokoro-en");
    let e = r.svc.install("supertonic-3").unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), ("bad", "A voice is already being installed. Wait for it to finish."));
    r.svc.cancel_install();
    let e = t.join().unwrap().unwrap_err();
    assert_eq!(e.kind, "cancelled");
    assert_eq!(r.svc.status()["installing"], "");
    assert_eq!(r.svc.status()["packs"][0]["installed"], false);
}

#[test]
fn speaking_checks_everything_before_it_starts_the_engine() {
    let r = rig();
    let kind = |a: SpeakArgs| r.svc.speak(&a).err().map(|e| (e.kind, e.message));
    assert_eq!(kind(say("kokoro-en", "af_heart", "  \n ", "en")).unwrap().1, "There is nothing to say.");
    assert_eq!(kind(say("kokoro-en", "af_heart", &"a".repeat(1001), "en")).unwrap().1, "That text is too long to say in one piece.");
    assert_eq!(kind(say("nope", "x", "hi", "en")).unwrap().1, "That voice is not in the list.");
    assert_eq!(kind(say("kokoro-en", "nope", "hi", "en")).unwrap().1, "That voice is not in the list.");
    assert_eq!(kind(say("kokoro-en", "af_heart", "hi", "tr")).unwrap().1, "This voice does not speak that language. Choose another voice.");
    assert_eq!(kind(say("kokoro-en", "af_heart", "hi", "en")).unwrap(), ("engine", "This voice is not installed yet.".to_string()));
    let mut studio = say("", "default", "hi", "en");
    studio.source = "studio".into();
    assert_eq!(kind(studio).unwrap(), ("engine", "VoiceStudio is not running or does not have that voice.".to_string()));
}

#[test]
fn a_stopped_line_ends_quickly_and_leaves_no_half_file() {
    let mut c = Catalog::shipped();
    c.packs[0].kind = "slow".into(); // the stand-in helper takes 100 ms per character
    let r = rig_with(c, 20);
    installed(&r);
    let svc = r.svc.clone();
    let t = std::thread::spawn(move || svc.speak(&say("kokoro-en", "af_heart", &"x".repeat(80), "en")));
    std::thread::sleep(Duration::from_millis(700));
    let at = Instant::now();
    r.svc.cancel_speak();
    let e = t.join().unwrap().err().unwrap();
    assert_eq!((e.kind, e.message.as_str()), ("cancelled", "The voice was stopped."));
    assert!(at.elapsed() < Duration::from_secs(3));
    let left: Vec<_> = fs::read_dir(r.dir.path().join("voice/cache")).map(|d| d.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn removing_a_voice_deletes_it_and_the_engine_stays() {
    let r = rig();
    installed(&r);
    r.svc.speak(&say("kokoro-en", "af_heart", "hi", "en")).unwrap();
    let out = r.svc.remove("kokoro-en").unwrap();
    assert_eq!(out["packs"][0]["installed"], false);
    assert!(!r.dir.path().join("voice/packs/kokoro-en").exists());
    assert_eq!(r.svc.status()["engine"]["installed"], true);
    assert_eq!(r.svc.remove("nope").unwrap_err().kind, "bad");
    let all = r.svc.remove_all();
    assert_eq!(all["packs"][0]["installed"], false);
    assert!(!r.dir.path().join("voice").exists());
}

#[test]
fn listening_needs_its_model_and_the_silence_finder_and_hears_a_recording() {
    let r = rig();
    let e = r.svc.hear("moonshine-en", "en", vec![0.1; 16000]).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), ("engine", "This listening model is not installed yet."));
    let out = r.svc.listen_install("moonshine-en").unwrap();
    assert_eq!(out["listen"]["ready"], true);
    assert_eq!(out["listen"]["packs"].as_array().unwrap().iter().find(|p| p["id"] == "moonshine-en").unwrap()["installed"], true);
    assert!(r.dir.path().join("voice/vad/silero_vad.onnx").exists());
    let ev = r.events.lock().unwrap().clone();
    let c = Catalog::shipped();
    assert_eq!(ev.last().unwrap()["total"], c.engine.platforms["win-x64"].size_bytes + c.ears.as_ref().unwrap().vad.size_bytes + c.ears_pack("moonshine-en").unwrap().size_bytes);
    let heard = r.svc.hear("moonshine-en", "en", vec![0.1; 16000]).unwrap();
    assert_eq!(heard, json!({"text": "heard 16000 samples"}));
    // refusals
    let bad = |pack: &str, lang: &str, x: Vec<f32>| r.svc.hear(pack, lang, x).unwrap_err().message;
    assert_eq!(bad("nope", "en", vec![0.0; 16000]), "That listening model is not in the list.");
    assert_eq!(bad("moonshine-en", "tr", vec![0.0; 16000]), "This listening model does not understand that language. Choose another one.");
    assert_eq!(bad("moonshine-en", "en", vec![0.0; 3999]), "That recording is too short to understand.");
    assert_eq!(bad("moonshine-en", "en", vec![0.0; 16000 * 120 + 1]), "That recording is too long. Keep each answer under two minutes.");
    assert_eq!(bad("moonshine-en", "en", vec![f32::NAN; 16000]), "The recording is not valid.");
    // removing the model makes listening unavailable again
    r.svc.listen_remove("moonshine-en").unwrap();
    assert_eq!(r.svc.status()["listen"]["ready"], false);
}

#[test]
fn unsupported_devices_are_told_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = hw();
    h.platform = "linux".into();
    let svc = VoiceService::new(dir.path().to_path_buf(), Catalog::shipped(), h, Arc::new(FakeBackend { downloads: Mutex::new(vec![]), delay_ms: 10 }), host(1000), host(1000), Studio::on_port(9), Arc::new(|_| {}));
    let s = svc.status();
    assert_eq!((s["available"].clone(), s["engine"]["sizeBytes"].clone()), (json!(false), json!(0)));
    let e = svc.install("kokoro-en").unwrap_err();
    assert_eq!(e.kind, "engine");
    assert!(e.message.contains("not available on this device"));
}

#[test]
fn settings_removals_end_the_voice_helpers_first_and_then_delegate() {
    use studydesk_core::settings::storage::Handlers;
    use studydesk_core::voice::service::VoiceHandlers;
    struct Inner(Arc<Mutex<Vec<String>>>);
    impl Handlers for Inner {
        fn remove_ai_model(&self, id: &str) -> Result<(), String> {
            self.0.lock().unwrap().push(format!("model {id}"));
            Ok(())
        }
        fn remove_ai_engine(&self) -> Result<(), String> {
            self.0.lock().unwrap().push("engine".into());
            Ok(())
        }
        fn remove_voice_pack(&self, id: &str) -> Result<(), String> {
            self.0.lock().unwrap().push(format!("voice {id}"));
            Ok(())
        }
        fn remove_listen_pack(&self, id: &str) -> Result<(), String> {
            self.0.lock().unwrap().push(format!("listen {id}"));
            Err("nope".into())
        }
        fn clear_voice_cache(&self) -> Result<(), String> {
            self.0.lock().unwrap().push("cache".into());
            Ok(())
        }
    }
    let r = rig();
    installed(&r);
    r.svc.speak(&say("kokoro-en", "af_heart", "hi", "en")).unwrap();
    assert_eq!(r.svc.running(), (true, false));
    let log = Arc::new(Mutex::new(vec![]));
    let h = VoiceHandlers { inner: Inner(log.clone()), voice: r.svc.clone() };
    h.remove_voice_pack("kokoro-en").unwrap();
    assert_eq!(r.svc.running(), (false, false));
    assert_eq!(h.remove_listen_pack("m").unwrap_err(), "nope", "the inner result is passed on");
    h.clear_voice_cache().unwrap();
    h.remove_ai_model("a").unwrap();
    h.remove_ai_engine().unwrap();
    assert_eq!(*log.lock().unwrap(), ["voice kokoro-en", "listen m", "cache", "model a", "engine"]);
}
