use super::*;
use crate::ai::hardware::test_hardware;
use std::sync::Mutex;

/// Stands in for the network and for tar: what a "download" writes and what an "unpack" produces is set per test.
struct Fake {
    log: Mutex<Vec<String>>,
    /// files (relative to the unpack folder) an archive unpacks to
    unpack: Mutex<Vec<(String, String)>>,
    fail_download: Mutex<Option<VoiceError>>,
    fail_extract: Mutex<Option<VoiceError>>,
}

impl Fake {
    fn new(unpack: &[(&str, &str)]) -> Fake {
        Fake { log: Mutex::new(vec![]), unpack: Mutex::new(unpack.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()), fail_download: Mutex::new(None), fail_extract: Mutex::new(None) }
    }
    fn calls(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

impl Backend for Fake {
    fn download(&self, a: &Asset, dest: &Path, _c: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), VoiceError> {
        self.log.lock().unwrap().push(format!("download {}", a.file));
        if let Some(e) = self.fail_download.lock().unwrap().take() {
            return Err(e);
        }
        progress(a.size_bytes / 2);
        progress(a.size_bytes);
        fs::write(dest, format!("bytes of {}", a.file)).unwrap();
        Ok(())
    }
    fn extract(&self, archive: &Path, dest: &Path) -> Result<(), VoiceError> {
        self.log.lock().unwrap().push(format!("extract {}", archive.file_name().unwrap().to_string_lossy()));
        assert!(archive.exists(), "the archive is there when unpacking");
        if let Some(e) = self.fail_extract.lock().unwrap().take() {
            return Err(e);
        }
        for (name, body) in self.unpack.lock().unwrap().iter() {
            let p = dest.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        Ok(())
    }
    fn sign(&self, dir: &Path) -> Result<(), VoiceError> {
        self.log.lock().unwrap().push(format!("sign {}", dir.file_name().unwrap().to_string_lossy()));
        Ok(())
    }
}

fn win() -> Hardware {
    test_hardware("win32", "x64", 16.0, 8.0, false)
}
fn mac() -> Hardware {
    test_hardware("darwin", "arm64", 16.0, 8.0, false)
}
fn never() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn engine_installs_into_the_layout_the_electron_version_used() {
    let d = tempfile::tempdir().unwrap();
    let c = Catalog::shipped();
    let b = Fake::new(&[("package/sherpa-onnx-c-api.dll", "dll"), ("package/onnxruntime.dll", "rt"), ("package/sherpa-onnx.node", "node")]);
    assert!(!engine_installed(d.path(), &c, &win()));
    let seen = Mutex::new(Vec::new());
    let p = ensure_engine(d.path(), &c, &win(), &b, &never(), &|n| seen.lock().unwrap().push(n)).unwrap();
    assert_eq!(p.key, "win-x64");
    assert_eq!(p.platform_dir, d.path().join("voice/engine/2.0.2/node_modules/sherpa-onnx-win-x64"));
    assert!(p.platform_dir.join("sherpa-onnx-c-api.dll").exists() && p.platform_dir.join("onnxruntime.dll").exists());
    assert!(p.marker.exists());
    assert!(engine_installed(d.path(), &c, &win()));
    assert_eq!(b.calls(), ["download sherpa-onnx-win-x64-2.0.2.tgz", "extract sherpa-onnx-win-x64-2.0.2.tgz"], "only the platform file; the Node wrapper is not needed");
    let want = c.engine.platforms["win-x64"].size_bytes;
    assert_eq!(*seen.lock().unwrap(), [want / 2, want]);
    // nothing left behind, and a second call downloads nothing
    let root = d.path().join("voice/engine/2.0.2/node_modules");
    let names: Vec<_> = fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(names, ["sherpa-onnx-win-x64"]);
    ensure_engine(d.path(), &c, &win(), &b, &never(), &|_| {}).unwrap();
    assert_eq!(b.calls().len(), 2);
}

#[test]
fn an_engine_installed_by_the_electron_version_is_recognised() {
    let d = tempfile::tempdir().unwrap();
    let c = Catalog::shipped();
    let root = d.path().join("voice/engine/2.0.2");
    fs::create_dir_all(root.join("node_modules/sherpa-onnx-win-x64")).unwrap();
    fs::create_dir_all(root.join("node_modules/sherpa-onnx-node")).unwrap();
    fs::write(root.join("installed.json"), "{}").unwrap();
    fs::write(root.join("node_modules/sherpa-onnx-win-x64/sherpa-onnx-c-api.dll"), "x").unwrap();
    assert!(engine_installed(d.path(), &c, &win()));
}

#[test]
fn mac_engine_is_signed_and_unsupported_devices_are_refused() {
    let d = tempfile::tempdir().unwrap();
    let c = Catalog::shipped();
    let b = Fake::new(&[("package/libsherpa-onnx-c-api.dylib", "d"), ("package/libonnxruntime.dylib", "r")]);
    ensure_engine(d.path(), &c, &mac(), &b, &never(), &|_| {}).unwrap();
    assert_eq!(b.calls().last().unwrap(), "sign sherpa-onnx-darwin-arm64");
    let e = ensure_engine(d.path(), &c, &test_hardware("linux", "x64", 16.0, 8.0, false), &b, &never(), &|_| {}).unwrap_err();
    assert_eq!((e.kind, e.message.contains("not available on this device")), ("engine", true));
}

#[test]
fn an_engine_download_without_the_library_is_refused_and_cleaned_up() {
    let d = tempfile::tempdir().unwrap();
    let c = Catalog::shipped();
    let b = Fake::new(&[("package/readme.txt", "x")]);
    let e = ensure_engine(d.path(), &c, &win(), &b, &never(), &|_| {}).unwrap_err();
    assert!(e.message.contains("did not contain the expected program"), "{e:?}");
    assert!(!d.path().join("voice/engine/2.0.2").exists());
    assert!(!engine_installed(d.path(), &c, &win()));
}

#[test]
fn failed_downloads_and_unpacks_keep_their_kind_and_leave_no_litter() {
    let d = tempfile::tempdir().unwrap();
    let c = Catalog::shipped();
    let b = Fake::new(&[("package/sherpa-onnx-c-api.dll", "x")]);
    *b.fail_download.lock().unwrap() = Some(VoiceError::new("network", "The connection broke."));
    let e = ensure_engine(d.path(), &c, &win(), &b, &never(), &|_| {}).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), ("network", "The connection broke."));
    *b.fail_extract.lock().unwrap() = Some(VoiceError::new("disk", "full"));
    let e = ensure_engine(d.path(), &c, &win(), &b, &never(), &|_| {}).unwrap_err();
    assert_eq!(e.kind, "disk");
    let left: Vec<_> = walk(&d.path().join("voice"));
    assert!(left.iter().all(|p| !p.ends_with(".tgz") && !p.ends_with(".tmp")), "{left:?}");
    // and a retry works
    ensure_engine(d.path(), &c, &win(), &b, &never(), &|_| {}).unwrap();
    assert!(engine_installed(d.path(), &c, &win()));
}

fn walk(d: &Path) -> Vec<String> {
    let mut out = vec![];
    if let Ok(rd) = fs::read_dir(d) {
        for e in rd.flatten() {
            out.push(e.path().to_string_lossy().to_string());
            if e.path().is_dir() {
                out.extend(walk(&e.path()));
            }
        }
    }
    out
}

#[test]
fn a_voice_pack_is_unpacked_from_its_inner_folder() {
    let d = tempfile::tempdir().unwrap();
    let c = Catalog::shipped();
    let pack = c.pack("kokoro-en").unwrap();
    let b = Fake::new(&[("kokoro-int8-multi-lang-v1_0/model.int8.onnx", "m"), ("kokoro-int8-multi-lang-v1_0/tokens.txt", "t")]);
    assert!(!pack_installed(d.path(), &pack.id));
    let dir = ensure_pack(d.path(), pack, &b, &never(), &|_| {}).unwrap();
    assert_eq!(dir, d.path().join("voice/packs/kokoro-en"));
    assert!(dir.join("model.int8.onnx").exists() && dir.join("installed.json").exists());
    assert!(pack_installed(d.path(), &pack.id));
    assert!(!d.path().join("voice/packs/kokoro-int8-multi-lang-v1_0.tar.bz2").exists(), "the archive is removed");
    ensure_pack(d.path(), pack, &b, &never(), &|_| {}).unwrap();
    assert_eq!(b.calls().len(), 2, "installed packs are not downloaded again");
    // a wrong archive layout is refused
    let other = c.pack("supertonic-3").unwrap();
    let e = ensure_pack(d.path(), other, &b, &never(), &|_| {}).unwrap_err();
    assert!(e.message.contains("did not contain the expected files"), "{e:?}");
    assert!(!pack_installed(d.path(), &other.id));
}

#[test]
fn the_silence_finder_is_downloaded_once() {
    let d = tempfile::tempdir().unwrap();
    let c = Catalog::shipped();
    let b = Fake::new(&[]);
    assert!(!vad_installed(d.path()));
    let f = ensure_vad(d.path(), &c, &b, &never(), &|_| {}).unwrap();
    assert_eq!(f, d.path().join("voice/vad/silero_vad.onnx"));
    assert!(vad_installed(d.path()));
    ensure_vad(d.path(), &c, &b, &never(), &|_| {}).unwrap();
    assert_eq!(b.calls(), ["download silero_vad.onnx"]);
}

#[test]
fn a_listening_model_in_one_archive_must_hold_all_its_files() {
    let d = tempfile::tempdir().unwrap();
    let c = Catalog::shipped();
    let pack = c.ears_pack("moonshine-en").unwrap();
    let inner = &pack.dir;
    let short = Fake::new(&[(&format!("{inner}/encoder_model.ort"), "e")]);
    let e = ensure_ears_pack(d.path(), pack, &short, &never(), &|_| {}).unwrap_err();
    assert!(e.message.contains("did not contain the expected files"), "{e:?}");
    assert!(!d.path().join("voice/packs/moonshine-en").exists(), "nothing half-installed");
    let full = Fake::new(&[(&format!("{inner}/encoder_model.ort"), "e"), (&format!("{inner}/decoder_model_merged.ort"), "d"), (&format!("{inner}/tokens.txt"), "t")]);
    let dir = ensure_ears_pack(d.path(), pack, &full, &never(), &|_| {}).unwrap();
    assert!(dir.join("installed.json").exists() && dir.join("tokens.txt").exists());
}

#[test]
fn a_listening_model_of_single_files_reports_progress_across_files() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Catalog::shipped();
    let kind_files = required("nemo-ctc");
    let base = c.ears.as_ref().unwrap().vad.clone();
    let files: Vec<Asset> = kind_files.iter().map(|n| Asset { file: n.to_string(), url: format!("https://huggingface.co/x/{n}"), size_bytes: 100, sha256: base.sha256.clone() }).collect();
    let pack = &mut c.ears.as_mut().unwrap().packs[0];
    pack.file = None;
    pack.url = None;
    pack.sha256 = None;
    pack.size_bytes = 100 * files.len() as u64;
    pack.files = Some(files);
    let pack = pack.clone();
    let b = Fake::new(&[]);
    let seen = Mutex::new(Vec::new());
    let dir = ensure_ears_pack(d.path(), &pack, &b, &never(), &|n| seen.lock().unwrap().push(n)).unwrap();
    assert!(dir.join("model.int8.onnx").exists() && dir.join("tokens.txt").exists() && dir.join("installed.json").exists());
    assert_eq!(*seen.lock().unwrap().last().unwrap(), 200);
    assert!(seen.lock().unwrap().windows(2).all(|w| w[0] <= w[1]), "progress never goes back");
    assert!(!PathBuf::from(format!("{}.tmp", dir.display())).exists());
}

#[test]
fn unsafe_archive_names_are_caught() {
    for bad in ["../x", "a/../../x", "/etc/passwd", "C:\\x", "a\\..\\b", "", "a\0b"] {
        assert!(unsafe_name(bad), "{bad:?}");
    }
    for ok in ["package/index.js", "a/b/c.txt", "kokoro-int8/model.onnx", "a..b/c"] {
        assert!(!unsafe_name(ok), "{ok:?}");
    }
}

#[cfg(unix)]
#[test]
fn the_real_tar_unpacks_and_refuses_unsafe_archives() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("src");
    fs::create_dir_all(src.join("package")).unwrap();
    fs::write(src.join("package/a.txt"), "hello").unwrap();
    let archive = d.path().join("a.tar.gz");
    assert!(std::process::Command::new("tar").args(["-czf"]).arg(&archive).arg("-C").arg(&src).arg("package").status().unwrap().success());
    let out = d.path().join("out");
    extract_tarball(&archive, &out).unwrap();
    assert_eq!(fs::read_to_string(out.join("package/a.txt")).unwrap(), "hello");
    // bz2 too (the voice packs are .tar.bz2)
    let bz = d.path().join("a.tar.bz2");
    assert!(std::process::Command::new("tar").args(["-cjf"]).arg(&bz).arg("-C").arg(&src).arg("package").status().unwrap().success());
    extract_tarball(&bz, &d.path().join("out2")).unwrap();
    assert!(d.path().join("out2/package/a.txt").exists());
    // an archive with a path that climbs out of the folder (a minimal tar written by hand, so any tar program reads it)
    let evil = d.path().join("evil.tar");
    fs::write(&evil, tar_with("../escape.txt", b"gotcha")).unwrap();
    let e = extract_tarball(&evil, &d.path().join("out3")).unwrap_err();
    assert!(e.message.contains("unsafe file name"), "{e:?}");
    assert!(!d.path().join("escape.txt").exists());
    // not an archive at all
    fs::write(d.path().join("junk.tgz"), "nope").unwrap();
    assert!(extract_tarball(&d.path().join("junk.tgz"), &d.path().join("out4")).unwrap_err().message.contains("could not be opened"));
}

/// One-file ustar archive with the given member name.
#[cfg(unix)]
fn tar_with(name: &str, body: &[u8]) -> Vec<u8> {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..108].copy_from_slice(b"0000644\0");
    h[108..116].copy_from_slice(b"0000000\0");
    h[116..124].copy_from_slice(b"0000000\0");
    h[124..136].copy_from_slice(format!("{:011o}\0", body.len()).as_bytes());
    h[136..148].copy_from_slice(b"00000000000\0");
    h[148..156].copy_from_slice(b"        ");
    h[156] = b'0';
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    let sum: u32 = h.iter().map(|b| *b as u32).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = h.to_vec();
    out.extend_from_slice(body);
    out.resize(512 + body.len().div_ceil(512) * 512, 0);
    out.extend_from_slice(&[0u8; 1024]);
    out
}
