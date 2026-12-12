use super::*;
use crate::ai::hardware::test_hardware;
use std::sync::atomic::AtomicUsize;

const SMALL: &str = "nemotron-3-nano-4b";

struct Fake {
    hw: Mutex<Hardware>,
    log: Mutex<Vec<String>>,
    running: AtomicBool,
    exit_cb: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    hold_download: AtomicBool,
    hold_chat: AtomicBool,
    start_error: Mutex<Option<AiError>>,
    chat_error: Mutex<Option<AiError>>,
    last_chat: Mutex<Option<(u32, String, bool)>>,
    starts: AtomicUsize,
    stops: AtomicUsize,
}

impl Fake {
    fn new() -> Arc<Fake> {
        Arc::new(Fake {
            hw: Mutex::new(test_hardware("win32", "x64", 16.0, 12.0, true)),
            log: Mutex::new(vec![]),
            running: AtomicBool::new(false),
            exit_cb: Mutex::new(None),
            hold_download: AtomicBool::new(false),
            hold_chat: AtomicBool::new(false),
            start_error: Mutex::new(None),
            chat_error: Mutex::new(None),
            last_chat: Mutex::new(None),
            starts: AtomicUsize::new(0),
            stops: AtomicUsize::new(0),
        })
    }
    fn log(&self, s: impl Into<String>) {
        lock(&self.log).push(s.into());
    }
    fn logged(&self) -> Vec<String> {
        lock(&self.log).clone()
    }
}

impl Backend for Fake {
    fn hardware(&self) -> Hardware {
        lock(&self.hw).clone()
    }
    fn free_bytes(&self, _dir: &Path) -> Option<u64> {
        Some(123_456)
    }
    fn ensure_engine(&self, data_dir: &Path, hw: &Hardware, catalog: &Catalog, _cancel: &AtomicBool, progress: Progress) -> Result<Installed, AiError> {
        self.log("ensure_engine");
        let asset = engine_asset_for(hw).unwrap();
        let dir = data_dir.join("engine").join(&catalog.engine.tag).join(asset);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("installed.json"), "{}").unwrap();
        let server = dir.join("llama-server");
        fs::write(&server, "x").unwrap();
        progress(50, 100);
        progress(100, 100);
        Ok(Installed { server_path: server, asset_id: asset })
    }
    fn download_model(&self, m: &Model, dest: &Path, cancel: &AtomicBool, progress: Progress) -> Result<(), AiError> {
        self.log(format!("download {}", m.id));
        if self.hold_download.load(Ordering::SeqCst) {
            while !cancel.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            return Err(AiError::new("cancelled", "The download was cancelled."));
        }
        for i in 1..=5u64 {
            progress(i * 20, 100); // five updates within a few microseconds: the page only needs the first and the last
        }
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(dest, "model bytes").unwrap();
        Ok(())
    }
    fn engine_start(&self, o: &StartOpts) -> Result<Conn, AiError> {
        self.log(format!("start {} {}", o.model_path.file_name().unwrap().to_string_lossy(), o.level));
        if let Some(e) = lock(&self.start_error).clone() {
            return Err(e);
        }
        self.starts.fetch_add(1, Ordering::SeqCst);
        self.running.store(true, Ordering::SeqCst);
        Ok(Conn { port: 1234, token: "tok".into() })
    }
    fn engine_stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
        self.running.store(false, Ordering::SeqCst);
    }
    fn engine_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
    fn on_engine_exit(&self, cb: Box<dyn Fn() + Send + Sync>) {
        *lock(&self.exit_cb) = Some(cb);
    }
    fn chat_local(&self, _conn: &Conn, system: &str, _messages: &[Message], max_tokens: u32, json: bool, cancel: &AtomicBool) -> Result<Reply, AiError> {
        *lock(&self.last_chat) = Some((max_tokens, system.to_string(), json));
        while self.hold_chat.load(Ordering::SeqCst) {
            if cancel.load(Ordering::SeqCst) {
                return Err(AiError::new("cancelled", "Cancelled."));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if let Some(e) = lock(&self.chat_error).clone() {
            return Err(e);
        }
        Ok(Reply { text: "pong".into(), cut: false, usage: localchat::Usage { input: 1, output: 1, estimated: true } })
    }
    fn run_cli(&self, tool_id: &str, prompt: &str, _cancel: &AtomicBool) -> Result<Reply, AiError> {
        self.log(format!("cli {tool_id}: {prompt}"));
        Ok(Reply { text: "from cli".into(), cut: false, usage: localchat::Usage { input: 2, output: 2, estimated: true } })
    }
    fn detect_tools(&self) -> Vec<Detected> {
        vec![]
    }
}

struct Rig {
    svc: AiService,
    fake: Arc<Fake>,
    dir: tempfile::TempDir,
    events: Arc<Mutex<Vec<Value>>>,
}

fn rig_with(idle: Duration) -> Rig {
    let fake = Fake::new();
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let e2 = events.clone();
    let svc = AiService::with_timing(dir.path().to_path_buf(), Catalog::shipped(), fake.clone(), Arc::new(move |v| lock(&e2).push(v)), idle, Duration::from_millis(250));
    Rig { svc, fake, dir, events }
}

fn rig() -> Rig {
    rig_with(Duration::from_secs(600))
}

impl Rig {
    fn install_small(&self, level: &str) {
        self.svc.install(SMALL, level).unwrap();
    }
    fn model_file(&self) -> PathBuf {
        self.dir.path().join("models").join(Catalog::shipped().by_id(SMALL).unwrap().file.clone().unwrap())
    }
}

fn user(text: &str) -> Message {
    Message { role: "user".into(), text: text.into() }
}

fn local_req(max_tokens: u32, text: &str) -> ChatRequest {
    ChatRequest { mode: "local".into(), cli_id: None, system: "Be brief.".into(), messages: vec![user(text)], max_tokens, json: false }
}

#[test]
fn recommend_has_the_shape_the_page_reads() {
    let r = rig();
    let v = r.svc.recommend("medium", Some("English")).unwrap();
    assert_eq!(v["ok"], true);
    assert!(v["model"]["id"].is_string() && v["model"]["url"].is_string());
    assert_eq!(v["engineAsset"], "win-x64-vulkan");
    assert!(v["budget"]["ramBytes"].as_u64().unwrap() > 0 && v["budget"]["ctx"] == 8192);
    assert!(v["reasons"][0].as_str().unwrap().starts_with("Uses about"));
    let models = v["models"].as_array().unwrap();
    let nano = models.iter().find(|m| m["id"] == SMALL).unwrap();
    assert_eq!((nano["fit"].as_str(), nano["fits"].as_bool()), (Some("strong"), Some(true)));
    assert!(nano.get("url").is_none() && nano.get("sha256").is_none(), "no internal fields");
    let huge = models.iter().find(|m| m["tooBig"] == true).unwrap();
    assert!(huge["sizeBytes"].is_null() && huge["fits"] == false && huge["needs"].is_string());
    assert!(models.iter().all(|m| m["license"]["name"].is_string()));

    assert_eq!(r.svc.recommend("turbo", None).unwrap_err().kind, "bad");
    *lock(&r.fake.hw) = test_hardware("linux", "x64", 16.0, 12.0, false);
    let no = r.svc.recommend("medium", None).unwrap();
    assert_eq!((no["ok"].as_bool(), no["suggest"].as_str()), (Some(false), Some("api")));
    assert!(no.get("raiseTo").is_none());
}

#[test]
fn hardware_is_passed_through_in_the_page_shape() {
    let r = rig();
    let h = r.svc.get_hardware();
    assert_eq!((h["platform"].as_str(), h["arch"].as_str()), (Some("win32"), Some("x64")));
    assert!(h["totalRamBytes"].as_u64().unwrap() > 0 && h["gpu"]["present"] == true && h["appleSilicon"] == false);
}

#[test]
fn status_lists_installed_models_the_engine_and_the_running_choice() {
    let r = rig();
    let s = r.svc.local_status();
    assert_eq!((s["installed"].as_array().unwrap().len(), s["engineInstalled"].as_bool(), s["diskFreeBytes"].as_u64()), (0, Some(false), Some(123_456)));
    assert!(s["running"].is_null());
    r.install_small("medium");
    r.svc.start(SMALL, "medium").unwrap();
    let s = r.svc.local_status();
    assert_eq!(s["installed"][0]["modelId"], SMALL);
    assert_eq!(s["installed"][0]["sizeBytes"], "model bytes".len());
    assert_eq!(s["engineInstalled"], true);
    assert_eq!(s["running"], json!({ "modelId": SMALL, "level": "medium" }));
}

#[test]
fn installing_downloads_the_engine_then_the_model_and_reports_progress_without_flooding() {
    let r = rig();
    let v = r.svc.install(SMALL, "medium").unwrap();
    assert_eq!(v, json!({ "modelId": SMALL }));
    assert_eq!(r.fake.logged(), ["ensure_engine".to_string(), format!("download {SMALL}")]);
    assert!(r.model_file().exists());
    let ev = lock(&r.events).clone();
    let phases: Vec<(&str, u64)> = ev.iter().map(|e| (e["phase"].as_str().unwrap(), e["done"].as_u64().unwrap())).collect();
    // engine: first and last; model: first (20) and the finished one (100); the three in between are dropped
    assert_eq!(phases, [("engine", 50), ("engine", 100), ("model", 20), ("model", 100)]);
    assert!(ev.iter().all(|e| e["modelId"] == SMALL && e["total"] == 100));
}

#[test]
fn installing_checks_the_request_and_that_the_model_fits() {
    let r = rig();
    for (m, l) in [("nope", "medium"), ("nemotron-3-ultra-550b-a55b", "medium"), ("../x", "medium"), (SMALL, "turbo")] {
        assert_eq!(r.svc.install(m, l).unwrap_err().kind, "bad", "{m} {l}");
    }
    let cat = Catalog::shipped();
    let hw = r.fake.hardware();
    let b = budget_for("light", &hw).unwrap();
    let big = cat.models.iter().find(|m| m.enabled && estimate_need_bytes(m, b.ctx) > b.ram_bytes).expect("a model too big for light");
    let e = r.svc.install(&big.id, "light").unwrap_err();
    assert_eq!(e.kind, "ram");
    assert!(e.message.starts_with(&format!("{} needs more memory than the light power level allows", big.name)));
    let s = e.suggestion.unwrap();
    assert_eq!(s["modelId"].is_string(), e.message.contains("A smaller model fits"));
    assert!(r.fake.logged().is_empty(), "nothing is downloaded for a model that cannot run");
}

#[test]
fn a_second_install_is_refused_and_a_cancel_stops_the_first() {
    let r = rig();
    r.fake.hold_download.store(true, Ordering::SeqCst);
    let svc = r.svc.clone();
    let first = std::thread::spawn(move || svc.install(SMALL, "medium"));
    while !r.fake.logged().iter().any(|l| l.starts_with("download")) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.svc.install(SMALL, "medium").unwrap_err().message, "A download is already running.");
    r.svc.cancel_install();
    assert_eq!(first.join().unwrap().unwrap_err().kind, "cancelled");
    // the slot is free again and nothing was chosen
    r.fake.hold_download.store(false, Ordering::SeqCst);
    assert!(r.svc.chat(&local_req(100, "hi")).unwrap_err().message.contains("Choose and install a model first"));
    r.svc.install(SMALL, "medium").unwrap();
}

#[test]
fn start_needs_an_installed_model_and_does_not_restart_the_same_one() {
    let r = rig();
    assert_eq!(r.svc.start(SMALL, "medium").unwrap_err().message, "That model is not installed yet.");
    r.install_small("medium");
    let v = r.svc.start(SMALL, "medium").unwrap();
    assert_eq!(v, json!({ "running": { "modelId": SMALL, "level": "medium" } }));
    r.svc.start(SMALL, "medium").unwrap();
    assert_eq!(r.fake.starts.load(Ordering::SeqCst), 1);
    // another level ends the running engine first
    r.svc.start(SMALL, "high").unwrap();
    assert_eq!((r.fake.starts.load(Ordering::SeqCst), r.fake.stops.load(Ordering::SeqCst)), (2, 1));
    assert!(r.fake.logged().contains(&"start NVIDIA-Nemotron3-Nano-4B-Q4_K_M.gguf high".to_string()));
    r.svc.stop();
    assert!(!r.fake.engine_running());
    assert!(r.svc.local_status()["running"].is_null());
}

#[test]
fn a_failed_start_leaves_nothing_running() {
    let r = rig();
    r.install_small("medium");
    *lock(&r.fake.start_error) = Some(AiError::engine("The AI engine stopped while starting. boom"));
    let e = r.svc.start(SMALL, "medium").unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), ("engine", "The AI engine stopped while starting. boom"));
    assert!(r.svc.local_status()["running"].is_null());
}

#[test]
fn chat_starts_the_remembered_engine_and_sends_the_answer_allowance() {
    let r = rig();
    assert!(r.svc.chat(&local_req(100, "hi")).unwrap_err().message.contains("Choose and install a model first"));
    r.install_small("medium");
    let reply = r.svc.chat(&local_req(500, "What is 2+2?")).unwrap();
    assert_eq!(reply.text, "pong");
    assert_eq!(r.fake.starts.load(Ordering::SeqCst), 1);
    let (max, system, json_mode) = lock(&r.fake.last_chat).clone().unwrap();
    assert_eq!((max, system.as_str(), json_mode), (500, "Be brief.", false));
    // the answer shrinks to what the context has room for; the question is never cut
    let long = "x".repeat(4 * 7000); // about 7000 tokens of the 8192 the medium level allows
    r.svc.chat(&local_req(4000, &long)).unwrap();
    let (max, _, _) = lock(&r.fake.last_chat).clone().unwrap();
    assert!((256..4000).contains(&max), "{max}");
    // a conversation with no room left is refused with advice
    let huge = "x".repeat(4 * 8100);
    let e = r.svc.chat(&local_req(100, &huge)).unwrap_err();
    assert_eq!(e.kind, "bad");
    assert!(e.message.contains("too long for the medium power level"));
}

#[test]
fn an_engine_that_died_is_restarted_by_the_next_chat() {
    let r = rig();
    r.install_small("medium");
    r.svc.chat(&local_req(100, "one")).unwrap();
    // it ends by itself: the service learns of it and starts it again on the next question
    r.fake.running.store(false, Ordering::SeqCst);
    (lock(&r.fake.exit_cb).as_ref().unwrap())();
    assert!(r.svc.local_status()["running"].is_null());
    r.svc.chat(&local_req(100, "two")).unwrap();
    assert_eq!(r.fake.starts.load(Ordering::SeqCst), 2);

    // found stopped before asking: it is restarted, and an error from a running engine keeps its own kind
    *lock(&r.fake.chat_error) = Some(AiError::new("network", "Could not reach the local AI."));
    r.fake.running.store(false, Ordering::SeqCst);
    assert_eq!(r.svc.chat(&local_req(100, "three")).unwrap_err().kind, "network");
    assert_eq!(r.fake.starts.load(Ordering::SeqCst), 3);
    *lock(&r.fake.chat_error) = None;
    assert_eq!(r.svc.chat(&local_req(100, "four")).unwrap().text, "pong");
    assert_eq!(r.fake.starts.load(Ordering::SeqCst), 3, "a healthy engine is not restarted");
}

#[test]
fn a_crash_during_an_answer_says_so() {
    let r = rig();
    r.install_small("medium");
    r.svc.chat(&local_req(100, "warm up")).unwrap();
    // the engine ends while the answer is on its way, and the answer then fails
    *lock(&r.fake.chat_error) = Some(AiError::new("network", "Could not reach the local AI."));
    let fake = r.fake.clone();
    fake.hold_chat.store(true, Ordering::SeqCst);
    let svc = r.svc.clone();
    let h = std::thread::spawn(move || svc.chat(&local_req(100, "q")));
    std::thread::sleep(Duration::from_millis(100));
    fake.running.store(false, Ordering::SeqCst);
    fake.hold_chat.store(false, Ordering::SeqCst);
    let e = h.join().unwrap().unwrap_err();
    assert_eq!(e.kind, "engine");
    assert_eq!(e.message, "The local AI stopped unexpectedly. Send your message again to restart it.");
    assert!(r.svc.local_status()["running"].is_null());
}

#[test]
fn only_one_answer_at_a_time_and_cancel_works() {
    let r = rig();
    r.install_small("medium");
    r.fake.hold_chat.store(true, Ordering::SeqCst);
    let svc = r.svc.clone();
    let h = std::thread::spawn(move || svc.chat(&local_req(100, "slow")));
    while lock(&r.fake.last_chat).is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.svc.chat(&local_req(100, "second")).unwrap_err().message, "The AI is still answering the last question.");
    r.svc.cancel_chat();
    assert_eq!(h.join().unwrap().unwrap_err().kind, "cancelled");
    r.fake.hold_chat.store(false, Ordering::SeqCst);
    assert_eq!(r.svc.chat(&local_req(100, "again")).unwrap().text, "pong");
    assert_eq!(r.svc.chat(&ChatRequest { mode: "email".into(), ..local_req(1, "x") }).unwrap_err().message, "Unknown AI source.");
}

#[test]
fn the_cli_gets_one_composed_prompt() {
    let r = rig();
    let req = ChatRequest {
        mode: "cli".into(),
        cli_id: Some("goose".into()),
        system: "You are a tutor.".into(),
        messages: vec![user("Hi"), Message { role: "assistant".into(), text: "Hello".into() }, user("Why?")],
        max_tokens: 100,
        json: true,
    };
    assert_eq!(r.svc.chat(&req).unwrap().text, "from cli");
    assert_eq!(r.fake.logged(), ["cli goose: You are a tutor.\n\nStudent: Hi\n\nTutor: Hello\n\nStudent: Why?\n\nTutor:\n\nReply with valid JSON only, nothing else."]);
    assert_eq!(compose_prompt("S", &[user("a")], false), "S\n\nStudent: a\n\nTutor:");
}

#[test]
fn the_engine_ends_after_the_idle_time_and_a_new_question_keeps_it_alive() {
    let r = rig_with(Duration::from_millis(400));
    r.install_small("medium");
    r.svc.chat(&local_req(100, "hi")).unwrap();
    assert!(r.fake.engine_running());
    std::thread::sleep(Duration::from_millis(250));
    r.svc.chat(&local_req(100, "still here")).unwrap(); // restarts the countdown
    std::thread::sleep(Duration::from_millis(250));
    assert!(r.fake.engine_running(), "the countdown started again with the second question");
    let t = Instant::now();
    while r.fake.engine_running() {
        assert!(t.elapsed() < Duration::from_secs(5), "the engine was never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(r.svc.local_status()["running"].is_null());
    // asking again brings it back
    r.svc.chat(&local_req(100, "back")).unwrap();
    assert!(r.fake.engine_running());
    r.svc.shutdown();
}

#[test]
fn removing_a_model_ends_it_and_deletes_its_files() {
    let r = rig();
    r.install_small("medium");
    r.svc.start(SMALL, "medium").unwrap();
    let mut part = r.model_file().into_os_string();
    part.push(".part");
    fs::write(&part, "half").unwrap();
    assert_eq!(r.svc.remove(SMALL).unwrap(), json!({ "modelId": SMALL }));
    assert!(!r.model_file().exists() && !PathBuf::from(part).exists());
    assert!(!r.fake.engine_running());
    assert_eq!(r.svc.remove("nope").unwrap_err().kind, "bad");
    assert_eq!(r.svc.remove("nemotron-3-ultra-550b-a55b").unwrap_err().kind, "bad");
}

#[test]
fn remove_all_clears_models_engine_and_the_remembered_choice() {
    let r = rig();
    r.install_small("medium");
    r.svc.start(SMALL, "medium").unwrap();
    assert_eq!(r.svc.remove_all(), json!({}));
    assert!(!r.dir.path().join("models").exists() && !r.dir.path().join("engine").exists());
    assert!(!r.fake.engine_running());
    assert!(r.svc.chat(&local_req(100, "hi")).unwrap_err().message.contains("Choose and install a model first"));
}

#[test]
fn shutdown_cancels_work_ends_the_engine_and_refuses_new_questions() {
    let r = rig();
    r.install_small("medium");
    r.svc.start(SMALL, "medium").unwrap();
    r.fake.hold_chat.store(true, Ordering::SeqCst);
    let svc = r.svc.clone();
    let h = std::thread::spawn(move || svc.chat(&local_req(100, "slow")));
    while lock(&r.fake.last_chat).is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    r.svc.shutdown();
    assert_eq!(h.join().unwrap().unwrap_err().kind, "cancelled");
    assert!(!r.fake.engine_running());
    assert_eq!(r.svc.chat(&local_req(100, "late")).unwrap_err().message, "The app is closing.");
}

#[test]
fn detection_is_passed_through() {
    let r = rig();
    assert_eq!(r.svc.cli_detect(), json!([]));
}

#[test]
fn settings_removals_go_through_the_ai_service() {
    use crate::settings::storage::Handlers;
    let r = rig();
    r.install_small("medium");
    r.svc.start(SMALL, "medium").unwrap();
    let h = AiHandlers {
        files: crate::settings::handlers::DirHandlers { ai_dir: r.dir.path().to_path_buf(), voice_dir: r.dir.path().join("vd"), ai_models: vec![] },
        ai: r.svc.clone(),
    };
    h.remove_ai_model(SMALL).unwrap();
    assert!(!r.model_file().exists() && !r.fake.engine_running(), "the engine ended before its model went");
    assert!(h.remove_ai_model("nope").is_err());
    r.install_small("medium");
    r.svc.start(SMALL, "medium").unwrap();
    h.remove_ai_engine().unwrap();
    assert!(!r.fake.engine_running());
    assert!(!r.dir.path().join("engine").exists());
}

/// Needs the internet: downloads the real Windows engine from GitHub (following its redirect to the allowlisted
/// download host), verifies the checksum from the catalog and unpacks it. Run with `cargo test -- --ignored real_engine`.
#[test]
#[ignore]
fn real_engine_download_from_github() {
    let dir = tempfile::tempdir().unwrap();
    let backend = RealBackend::new(dir.path());
    let hw = test_hardware("win32", "x64", 16.0, 12.0, false);
    let cat = Catalog::shipped();
    let cancel = AtomicBool::new(false);
    let last = Mutex::new((0u64, 0u64));
    let got = backend.ensure_engine(dir.path(), &hw, &cat, &cancel, &|d, t| *lock(&last) = (d, t)).unwrap();
    assert_eq!(got.asset_id, "win-x64-cpu");
    assert!(got.server_path.exists() && got.server_path.ends_with("llama-server.exe"));
    let (d, t) = *lock(&last);
    assert_eq!(d, t);
    assert_eq!(t, cat.engine.assets["win-x64-cpu"].size_bytes);
    // a second call finds it and downloads nothing
    let again = backend.ensure_engine(dir.path(), &hw, &cat, &cancel, &|_, _| panic!("downloaded twice")).unwrap();
    assert_eq!(again.server_path, got.server_path);
}

/// Unpacks the real macOS archive with the system tar (Linux and Mac only), as the Mac install does.
#[test]
#[ignore]
fn real_mac_archive_unpacks() {
    let src = std::env::var("STUDYDESK_REAL_DIR").expect("STUDYDESK_REAL_DIR");
    let dir = tempfile::tempdir().unwrap();
    crate::ai::engine::extract_archive(&Path::new(&src).join("llama-b12360-bin-macos-arm64.tar.gz"), dir.path(), "tar.gz").unwrap();
    assert!(dir.path().join("llama-b12360").join("llama-server").exists());
}
