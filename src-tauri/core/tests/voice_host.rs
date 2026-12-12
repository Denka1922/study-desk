//! The voice host against a stand-in helper process (the real engine is not needed to test starting, stopping, timeouts
//! and crashes).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};
use studydesk_core::voice::host::{Host, HostConfig, Request};
use studydesk_core::voice::worker::Init;

fn config(idle_ms: u64, start_ms: u64, request_ms: u64) -> HostConfig {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_fake_voice_worker"));
    let mut c = HostConfig::voice(Box::new(move || Command::new(&exe)));
    c.idle = Duration::from_millis(idle_ms);
    c.start_timeout = Duration::from_millis(start_ms);
    c.request_timeout = Duration::from_millis(request_ms);
    c
}

fn init(dir: &Path, kind: &str, mode: &str) -> Init {
    Init { mode: mode.into(), lib_dir: dir.to_path_buf(), kind: kind.into(), pack_dir: dir.to_path_buf(), threads: 2, vad_model: None, gain: None, context: None }
}

fn speak(dir: &Path, name: &str, text: &str, lang: &str) -> Request {
    Request::Speak { text: text.into(), sid: 1, speed: 1.0, lang: lang.into(), out: dir.join(name) }
}

fn loads(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("loads.log")).unwrap_or_default().lines().map(str::to_string).collect()
}

#[test]
fn speaks_into_a_wav_file_and_keeps_the_model_loaded() {
    let d = tempfile::tempdir().unwrap();
    let h = Host::new(config(60_000, 10_000, 10_000));
    assert!(!h.running() && h.loaded().is_empty());
    let r = h.request("pack-a", &init(d.path(), "ok", "tts"), &speak(d.path(), "a.wav", "hello", "en")).unwrap();
    assert!((r.seconds - 0.25).abs() < 0.01, "{}", r.seconds);
    let wav = std::fs::read(d.path().join("a.wav")).unwrap();
    assert_eq!((&wav[0..4], &wav[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 22050);
    assert!(h.running());
    assert_eq!(h.loaded(), "pack-a");
    // the same model again: no second load, and the lang reaches the engine
    h.request("pack-a", &init(d.path(), "ok", "tts"), &speak(d.path(), "b.wav", "again", "tr")).unwrap();
    let wav2 = std::fs::read(d.path().join("b.wav")).unwrap();
    assert_eq!(u32::from_le_bytes(wav2[24..28].try_into().unwrap()), 16000);
    assert_eq!(loads(d.path()), ["tts:ok:2"]);
    // another model replaces it
    h.request("pack-b", &init(d.path(), "ok", "tts"), &speak(d.path(), "c.wav", "x", "en")).unwrap();
    assert_eq!(loads(d.path()).len(), 2);
    assert_eq!(h.loaded(), "pack-b");
}

#[test]
fn a_recording_reaches_the_listener_as_real_samples() {
    let d = tempfile::tempdir().unwrap();
    let h = Host::new(HostConfig { ..config(60_000, 10_000, 10_000) });
    let r = h.request("ears", &init(d.path(), "ok", "ears"), &Request::Hear { samples: vec![0.25; 16_000] }).unwrap();
    assert_eq!(r.text, "heard 16000 samples");
    assert!((r.seconds - 1.0).abs() < 1e-9);
}

#[test]
fn a_model_that_cannot_load_gives_its_own_message_and_leaves_nothing_running() {
    let d = tempfile::tempdir().unwrap();
    let h = Host::new(config(60_000, 10_000, 10_000));
    let e = h.request("p", &init(d.path(), "badload", "tts"), &speak(d.path(), "a.wav", "x", "en")).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), ("engine", "The model files are damaged."));
    assert!(!h.running() && h.loaded().is_empty());
    // and the host still works afterwards
    h.request("q", &init(d.path(), "ok", "tts"), &speak(d.path(), "a.wav", "x", "en")).unwrap();
}

#[test]
fn an_engine_error_is_reported_and_the_helper_stays_up() {
    let d = tempfile::tempdir().unwrap();
    let h = Host::new(config(60_000, 10_000, 10_000));
    let e = h.request("p", &init(d.path(), "err", "tts"), &speak(d.path(), "a.wav", "x", "en")).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), ("engine", "boom"));
    assert!(h.running());
    let again = h.request("p", &init(d.path(), "err", "tts"), &speak(d.path(), "a.wav", "x", "en")).unwrap_err();
    assert_eq!(again.message, "boom");
    assert_eq!(loads(d.path()).len(), 1, "not started again");
}

#[test]
fn a_crash_is_reported_and_the_next_request_starts_a_fresh_helper() {
    let d = tempfile::tempdir().unwrap();
    let h = Host::new(config(60_000, 10_000, 10_000));
    let e = h.request("p", &init(d.path(), "crash", "tts"), &speak(d.path(), "a.wav", "x", "en")).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), ("engine", "The voice engine stopped."));
    assert!(!h.running());
    // even the same key starts again after a crash
    h.request("p", &init(d.path(), "ok", "tts"), &speak(d.path(), "a.wav", "x", "en")).unwrap();
    assert!(h.running());
}

#[test]
fn a_slow_request_times_out_and_the_helper_is_ended() {
    let d = tempfile::tempdir().unwrap();
    let h = Host::new(config(60_000, 10_000, 400));
    let t = Instant::now();
    let e = h.request("p", &init(d.path(), "slow", "tts"), &speak(d.path(), "a.wav", &"x".repeat(40), "en")).unwrap_err();
    assert_eq!(e.kind, "timeout");
    assert!(e.message.contains("too long"), "{e:?}");
    assert!(t.elapsed() < Duration::from_secs(3));
    assert!(!h.running());
}

#[test]
fn a_helper_that_never_gets_ready_is_given_up_on() {
    let d = tempfile::tempdir().unwrap();
    let h = Host::new(config(60_000, 500, 10_000));
    let t = Instant::now();
    let e = h.request("p", &init(d.path(), "stall-load", "tts"), &speak(d.path(), "a.wav", "x", "en")).unwrap_err();
    assert_eq!(e.kind, "engine");
    assert!(e.message.contains("took too long to start"), "{e:?}");
    assert!(t.elapsed() < Duration::from_secs(4));
    assert!(!h.running());
}

#[test]
fn stop_cancels_the_running_request_and_the_ones_waiting_behind_it() {
    let d = tempfile::tempdir().unwrap();
    let h = Arc::new(Host::new(config(60_000, 10_000, 30_000)));
    let dir = d.path().to_path_buf();
    let first = {
        let (h, dir) = (h.clone(), dir.clone());
        std::thread::spawn(move || h.request("p", &init(&dir, "slow", "tts"), &speak(&dir, "a.wav", &"x".repeat(60), "en")))
    };
    std::thread::sleep(Duration::from_millis(700)); // the first one is running (it takes 6 s)
    let second = {
        let (h, dir) = (h.clone(), dir.clone());
        std::thread::spawn(move || h.request("p", &init(&dir, "slow", "tts"), &speak(&dir, "b.wav", "y", "en")))
    };
    std::thread::sleep(Duration::from_millis(200));
    let t = Instant::now();
    h.stop();
    let a = first.join().unwrap().unwrap_err();
    let b = second.join().unwrap().unwrap_err();
    assert!(t.elapsed() < Duration::from_secs(3), "stopped quickly");
    assert_eq!((a.kind, a.message.as_str()), ("cancelled", "The voice was stopped."));
    assert_eq!(b.kind, "cancelled");
    assert!(!h.running());
    // a request made after the stop works as usual
    h.request("p", &init(&dir, "ok", "tts"), &speak(&dir, "c.wav", "z", "en")).unwrap();
}

#[test]
fn the_helper_is_ended_after_a_quiet_while_and_comes_back_on_demand() {
    let d = tempfile::tempdir().unwrap();
    let h = Host::new(config(300, 10_000, 10_000));
    h.request("p", &init(d.path(), "ok", "tts"), &speak(d.path(), "a.wav", "x", "en")).unwrap();
    assert!(h.running());
    std::thread::sleep(Duration::from_millis(900));
    assert!(!h.running() && h.loaded().is_empty(), "idle stop");
    h.request("p", &init(d.path(), "ok", "tts"), &speak(d.path(), "b.wav", "x", "en")).unwrap();
    assert_eq!(loads(d.path()).len(), 2);
}

#[test]
fn a_busy_helper_is_not_ended_by_the_idle_timer() {
    let d = tempfile::tempdir().unwrap();
    let h = Host::new(config(200, 10_000, 10_000));
    // takes 1.2 s, longer than the idle time
    h.request("p", &init(d.path(), "slow", "tts"), &speak(d.path(), "a.wav", &"x".repeat(12), "en")).unwrap();
    assert!(h.running());
}

#[test]
fn dropping_the_host_ends_the_helper() {
    let d = tempfile::tempdir().unwrap();
    {
        let h = Host::new(config(60_000, 10_000, 10_000));
        h.request("p", &init(d.path(), "ok", "tts"), &speak(d.path(), "a.wav", "x", "en")).unwrap();
    }
    // nothing to assert beyond not hanging: the process was killed in Drop
}

// ---- real engine through a real helper process (ignored by default) ----------------------------------------------

#[test]
#[ignore = "needs the real engine library and models (see voice/sherpa/tests.rs)"]
fn real_helper_speaks_and_listens_through_the_host() {
    let lib = PathBuf::from(std::env::var("STUDYDESK_SHERPA_LIB").expect("STUDYDESK_SHERPA_LIB"));
    let models = PathBuf::from(std::env::var("STUDYDESK_SHERPA_MODELS").expect("STUDYDESK_SHERPA_MODELS"));
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_real_voice_worker"));
    let mut cfg = HostConfig::voice(Box::new(move || Command::new(&exe)));
    cfg.request_timeout = Duration::from_secs(120);
    let speaker = Host::new(cfg);
    let exe2 = PathBuf::from(env!("CARGO_BIN_EXE_real_voice_worker"));
    let ears = Host::new(HostConfig::listener(Box::new(move || Command::new(&exe2))));
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("line.wav");
    let tts = Init { mode: "tts".into(), lib_dir: lib.clone(), kind: "kokoro".into(), pack_dir: models.join("kokoro-int8-multi-lang-v1_0"), threads: 2, vad_model: None, gain: None, context: None };
    let r = speaker.request("kokoro-en", &tts, &Request::Speak { text: "Hello world. Please read this lesson carefully.".into(), sid: 3, speed: 1.0, lang: "en".into(), out: out.clone() }).expect("speak");
    println!("spoke {:.1}s in {} ms", r.seconds, r.ms);
    let wav = std::fs::read(&out).unwrap();
    assert_eq!(&wav[0..4], b"RIFF");
    // turn the WAV into 16 kHz samples and listen
    let rate = u32::from_le_bytes(wav[24..28].try_into().unwrap());
    let pcm: Vec<f32> = wav[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
    let n = pcm.len() as u64 * 16000 / rate as u64;
    let mut x = vec![0.0f32; 8000];
    x.extend((0..n).map(|i| pcm[((i as f64 * rate as f64 / 16000.0) as usize).min(pcm.len() - 1)]));
    let init = Init { mode: "ears".into(), lib_dir: lib, kind: "moonshine".into(), pack_dir: models.join("sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27"), threads: 2, vad_model: Some(models.join("silero_vad.onnx")), gain: None, context: None };
    let heard = ears.request("moonshine-en", &init, &Request::Hear { samples: x }).expect("hear");
    println!("heard {:?} in {} ms", heard.text, heard.ms);
    assert!(heard.text.to_lowercase().contains("lesson"), "{:?}", heard.text);
    // stopping really ends the process and memory use goes away
    speaker.stop();
    assert!(!speaker.running());
}
