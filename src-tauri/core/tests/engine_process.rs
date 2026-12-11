//! The engine code against a stand-in server program (src/bin/fake_llama_server.rs): start, health wait, restart,
//! crash, port clash, timeout, stop and the clean-up of a leftover process file.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use studydesk_core::ai::engine::{Conn, Engine, EngineConfig, StartOpts};
use studydesk_core::ai::hardware::{Gpu, Hardware};
use studydesk_core::ai::local_http::request;

fn hardware() -> Hardware {
    let gib = 1024u64 * 1024 * 1024;
    Hardware { platform: "win32".into(), arch: "x64".into(), total_ram_bytes: 16 * gib, free_ram_bytes: 12 * gib, cores: 8, gpu: Gpu { present: true, vendor: "nvidia".into(), name: "x".into() }, apple_silicon: false }
}

struct Setup {
    _dir: tempfile::TempDir,
    server: PathBuf,
    model: PathBuf,
    dir: PathBuf,
}

fn setup(cfg: &str) -> Setup {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().to_path_buf();
    let server = dir.join(if cfg!(windows) { "llama-server.exe" } else { "llama-server" });
    std::fs::copy(env!("CARGO_BIN_EXE_fake_llama_server"), &server).unwrap();
    std::fs::write(dir.join("fake.cfg"), cfg).unwrap();
    let model = dir.join("m.gguf");
    std::fs::write(&model, "x").unwrap();
    Setup { _dir: t, server, model, dir }
}

fn engine(pid_file: Option<PathBuf>, health_timeout: Duration) -> Engine {
    let mut c = EngineConfig::new(pid_file);
    c.poll = Duration::from_millis(100);
    c.health_timeout = health_timeout;
    Engine::new(c)
}

fn opts<'a>(s: &'a Setup, hw: &'a Hardware, level: &'a str) -> StartOpts<'a> {
    StartOpts { server_path: &s.server, model_path: &s.model, level, hardware: hw }
}

fn health(c: &Conn) -> bool {
    matches!(request(c.port, "GET", "/health", &[], None, &AtomicBool::new(false), Duration::from_secs(2)), Ok((200, _)))
}

fn wait_for(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn starts_with_the_right_arguments_answers_and_stops_cleanly() {
    let s = setup(&format!("args_out={}\n", Path::new("args.txt").display()));
    let pid_file = s.dir.join("run").join("engine.pid");
    let e = engine(Some(pid_file.clone()), Duration::from_secs(30));
    let hw = hardware();
    let conn = e.start(&opts(&s, &hw, "light")).unwrap();
    assert!(e.running() && health(&conn));
    assert_eq!(conn.token.len(), 48);

    let args = std::fs::read_to_string(s.dir.join("args.txt")).unwrap();
    let a: Vec<&str> = args.lines().collect();
    let after = |name: &str| a[a.iter().position(|x| *x == name).unwrap() + 1].to_string();
    assert_eq!(after("-m"), s.model.to_string_lossy());
    assert_eq!(after("--host"), "127.0.0.1");
    assert_eq!(after("--port"), conn.port.to_string());
    assert_eq!(after("--api-key"), conn.token);
    assert_eq!(after("--ctx-size"), "4096");
    assert_eq!(after("--threads"), "2");
    assert_eq!(after("--gpu-layers"), "auto");
    assert_eq!(after("--parallel"), "1");
    assert!(a.contains(&"--jinja") && a.contains(&"--no-webui"));

    // the token is needed, and the right one works
    let bad = request(conn.port, "POST", "/v1/chat/completions", &[("authorization", "Bearer nope".into())], Some(b"{}"), &AtomicBool::new(false), Duration::from_secs(2)).unwrap();
    assert_eq!(bad.0, 401);
    let good = request(conn.port, "POST", "/v1/chat/completions", &[("authorization", format!("Bearer {}", conn.token))], Some(b"{}"), &AtomicBool::new(false), Duration::from_secs(2)).unwrap();
    assert_eq!(good.0, 200);

    // the process file names the program, so a leftover can be told apart from an unrelated process later
    let rec: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&pid_file).unwrap()).unwrap();
    assert_eq!(rec["exe"], s.server.file_name().unwrap().to_string_lossy().as_ref());
    assert!(rec["pid"].as_u64().unwrap() > 1);

    e.stop();
    assert!(!e.running());
    assert!(!pid_file.exists());
    wait_for("the port to close", || !health(&conn));
}

#[test]
fn a_cpu_only_pc_keeps_every_layer_on_the_processor() {
    let s = setup("args_out=args.txt\n");
    let mut hw = hardware();
    hw.gpu = Gpu::none();
    let e = engine(None, Duration::from_secs(30));
    e.start(&opts(&s, &hw, "max")).unwrap();
    let args = std::fs::read_to_string(s.dir.join("args.txt")).unwrap();
    let a: Vec<&str> = args.lines().collect();
    assert_eq!(a[a.iter().position(|x| *x == "--gpu-layers").unwrap() + 1], "0");
    assert_eq!(a[a.iter().position(|x| *x == "--ctx-size").unwrap() + 1], "32768");
    e.stop();
}

#[test]
fn starting_again_replaces_the_running_engine() {
    let s = setup("");
    let e = engine(None, Duration::from_secs(30));
    let hw = hardware();
    let first = e.start(&opts(&s, &hw, "light")).unwrap();
    let second = e.start(&opts(&s, &hw, "medium")).unwrap();
    assert_ne!(first.token, second.token);
    assert!(health(&second));
    wait_for("the first engine to end", || !health(&first));
    e.stop();
}

#[test]
fn a_crash_while_starting_reports_what_the_program_said() {
    let s = setup("crash=1\n");
    let e = engine(None, Duration::from_secs(30));
    let err = e.start(&opts(&s, &hardware(), "light")).unwrap_err();
    assert_eq!(err.kind, "engine");
    assert!(err.message.contains("stopped while starting") && err.message.contains("boom"), "{}", err.message);
    assert!(!e.running());
}

#[test]
fn a_port_clash_is_retried_with_another_port() {
    let s = setup(&format!("fail_first={}\n", s_marker()));
    let e = engine(None, Duration::from_secs(30));
    let conn = e.start(&opts(&s, &hardware(), "light")).unwrap();
    assert!(health(&conn));
    e.stop();
    let _ = std::fs::remove_file(s_marker());
}

fn s_marker() -> String {
    std::env::temp_dir().join(format!("studydesk-fake-bind-{}", std::process::id())).to_string_lossy().into_owned()
}

#[test]
fn an_engine_that_never_answers_health_is_given_up_on_and_ended() {
    let s = setup("health_delay_ms=8000\n");
    let e = engine(None, Duration::from_millis(900));
    let t = Instant::now();
    let err = e.start(&opts(&s, &hardware(), "light")).unwrap_err();
    assert!(err.message.contains("did not become ready in time"), "{}", err.message);
    assert!(t.elapsed() < Duration::from_secs(6));
    assert!(!e.running());
}

#[test]
fn an_engine_that_dies_later_tells_the_exit_callback_but_a_stop_does_not() {
    let s = setup("die_after_ms=1500\n");
    let e = engine(None, Duration::from_secs(30));
    let code = Arc::new(AtomicI32::new(-1));
    let c2 = code.clone();
    e.on_exit(move |c| c2.store(c.unwrap_or(-2), Ordering::SeqCst));
    let hw = hardware();
    e.start(&opts(&s, &hw, "light")).unwrap();
    wait_for("the exit callback", || code.load(Ordering::SeqCst) != -1);
    assert_eq!(code.load(Ordering::SeqCst), 9);
    assert!(!e.running());

    // a stop on purpose is not reported
    let s2 = setup("");
    let e2 = engine(None, Duration::from_secs(30));
    let called = Arc::new(AtomicBool::new(false));
    let c3 = called.clone();
    e2.on_exit(move |_| c3.store(true, Ordering::SeqCst));
    e2.start(&opts(&s2, &hw, "light")).unwrap();
    e2.stop();
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!called.load(Ordering::SeqCst));
}

#[test]
fn a_missing_program_is_an_engine_error() {
    let s = setup("");
    std::fs::remove_file(&s.server).unwrap();
    let e = engine(None, Duration::from_secs(5));
    let err = e.start(&opts(&s, &hardware(), "light")).unwrap_err();
    assert_eq!(err.kind, "engine");
}
