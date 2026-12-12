//! Installs the voice engine (small, per platform), the voice packs and the listening models into the app's data folder.
//! Everything is downloaded from a pinned address and checked against a pinned SHA-256 before it is unpacked.
//! Port of desktop/voice/install.js. The folder layout is the Electron version's, so voices installed by it still work:
//!   voice/engine/<version>/node_modules/sherpa-onnx-<platform>/  (+ installed.json one level up)
//!   voice/packs/<id>/   voice/vad/silero_vad.onnx

use super::catalog::{platform_key, Asset, Catalog, EarsPack, Pack};
use super::ears::required;
use super::error::VoiceError;
use crate::ai::hardware::Hardware;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// The parts of installing that touch the network and the system, so tests can stand in for them.
pub trait Backend: Send + Sync {
    /// Downloads and verifies one file; `progress` gets the bytes done so far.
    fn download(&self, asset: &Asset, dest: &Path, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), VoiceError>;
    /// Unpacks a .tar.gz / .tar.bz2 into `dest` (created if needed). Must refuse names that leave the folder.
    fn extract(&self, archive: &Path, dest: &Path) -> Result<(), VoiceError>;
    /// macOS only: lets the system load the downloaded libraries.
    fn sign(&self, dir: &Path) -> Result<(), VoiceError>;
}

fn disk(_: std::io::Error) -> VoiceError {
    VoiceError::new("disk", "The voice could not be saved. Check the free disk space.")
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|t| t.as_millis()).unwrap_or(0)
}

pub fn voice_root(data_dir: &Path) -> PathBuf {
    data_dir.join("voice")
}

// ---- engine -------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct EnginePaths {
    pub key: &'static str,
    pub root: PathBuf,
    pub node_modules: PathBuf,
    /// the folder with the engine's library and onnxruntime
    pub platform_dir: PathBuf,
    pub marker: PathBuf,
}

pub fn engine_paths(data_dir: &Path, catalog: &Catalog, hw: &Hardware) -> Option<EnginePaths> {
    let key = platform_key(&hw.platform, &hw.arch)?;
    let root = voice_root(data_dir).join("engine").join(&catalog.engine.version);
    let node_modules = root.join("node_modules");
    Some(EnginePaths { key, platform_dir: node_modules.join(format!("sherpa-onnx-{key}")), marker: root.join("installed.json"), root, node_modules })
}

fn lib_name_for(key: &str) -> &'static str {
    if key.starts_with("win") {
        "sherpa-onnx-c-api.dll"
    } else {
        "libsherpa-onnx-c-api.dylib"
    }
}

pub fn engine_installed(data_dir: &Path, catalog: &Catalog, hw: &Hardware) -> bool {
    engine_paths(data_dir, catalog, hw).is_some_and(|p| p.marker.exists() && p.platform_dir.join(lib_name_for(p.key)).exists())
}

/// Downloads `asset` into `root`, unpacks it, and moves its `inner` folder to `final_dir`. The archive is removed.
fn fetch_and_unpack(b: &dyn Backend, asset: &Asset, final_dir: &Path, inner: &str, label: &str, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), VoiceError> {
    let root = final_dir.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(root).map_err(disk)?;
    let archive = root.join(&asset.file);
    let tmp = PathBuf::from(format!("{}.tmp", final_dir.display()));
    let r = (|| {
        b.download(asset, &archive, cancel, progress)?;
        let _ = fs::remove_dir_all(&tmp);
        b.extract(&archive, &tmp)?;
        let from = tmp.join(inner);
        if !from.exists() {
            return Err(VoiceError::engine(format!("The {label} download did not contain the expected files.")));
        }
        let _ = fs::remove_dir_all(final_dir);
        fs::rename(&from, final_dir).map_err(disk)
    })();
    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_file(&archive);
    r
}

/// Makes sure the engine for this device is there. `progress` gets the bytes of the engine download done so far.
pub fn ensure_engine(data_dir: &Path, catalog: &Catalog, hw: &Hardware, b: &dyn Backend, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<EnginePaths, VoiceError> {
    let Some(p) = engine_paths(data_dir, catalog, hw) else {
        return Err(VoiceError::engine("Offline voices are not available on this device. The built-in device voice still works."));
    };
    if engine_installed(data_dir, catalog, hw) {
        return Ok(p);
    }
    let _ = fs::remove_dir_all(&p.root);
    let asset = catalog.engine.platforms.get(p.key).ok_or_else(|| VoiceError::engine("Offline voices are not available on this device."))?;
    fetch_and_unpack(b, asset, &p.platform_dir, "package", "voice engine", cancel, progress)?;
    if !p.platform_dir.join(lib_name_for(p.key)).exists() {
        let _ = fs::remove_dir_all(&p.root);
        return Err(VoiceError::engine("The voice engine download did not contain the expected program."));
    }
    if hw.platform == "darwin" {
        b.sign(&p.platform_dir)?;
    }
    let note = serde_json::json!({ "version": catalog.engine.version, "key": p.key, "at": now_ms().to_string() });
    fs::write(&p.marker, note.to_string()).map_err(disk)?;
    Ok(p)
}

// ---- voice packs --------------------------------------------------------------------------------------------------

pub fn pack_dir(data_dir: &Path, id: &str) -> PathBuf {
    voice_root(data_dir).join("packs").join(id)
}

pub fn pack_installed(data_dir: &Path, id: &str) -> bool {
    pack_dir(data_dir, id).join("installed.json").exists()
}

fn mark(dir: &Path, id: &str) -> Result<(), VoiceError> {
    fs::write(dir.join("installed.json"), serde_json::json!({ "id": id, "at": now_ms().to_string() }).to_string()).map_err(disk)
}

pub fn ensure_pack(data_dir: &Path, pack: &Pack, b: &dyn Backend, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<PathBuf, VoiceError> {
    let dir = pack_dir(data_dir, &pack.id);
    if pack_installed(data_dir, &pack.id) {
        return Ok(dir);
    }
    fetch_and_unpack(b, &pack.asset(), &dir, &pack.dir, "voice", cancel, progress)?;
    mark(&dir, &pack.id)?;
    Ok(dir)
}

// ---- speech input -------------------------------------------------------------------------------------------------
// One small shared file (it finds where speech starts and stops) plus a listening model.

pub fn vad_file(data_dir: &Path) -> PathBuf {
    voice_root(data_dir).join("vad").join("silero_vad.onnx")
}

pub fn vad_installed(data_dir: &Path) -> bool {
    vad_file(data_dir).exists()
}

pub fn ensure_vad(data_dir: &Path, catalog: &Catalog, b: &dyn Backend, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<PathBuf, VoiceError> {
    let dest = vad_file(data_dir);
    if dest.exists() {
        return Ok(dest);
    }
    let a = &catalog.ears.as_ref().ok_or_else(|| VoiceError::bad("That listening model is not in the list."))?.vad;
    fs::create_dir_all(dest.parent().unwrap()).map_err(disk)?;
    b.download(a, &dest, cancel, progress)?;
    Ok(dest)
}

fn missing_files(dir: &Path, kind: &str) -> Vec<&'static str> {
    required(kind).iter().copied().filter(|n| !dir.join(n).exists()).collect()
}

/// `progress` counts the bytes of this model only.
pub fn ensure_ears_pack(data_dir: &Path, pack: &EarsPack, b: &dyn Backend, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<PathBuf, VoiceError> {
    let dir = pack_dir(data_dir, &pack.id);
    if dir.join("installed.json").exists() {
        return Ok(dir);
    }
    let bad = || VoiceError::engine("The listening model download did not contain the expected files.");
    match &pack.files {
        None => {
            let asset = pack.archive().ok_or_else(bad)?;
            let r = fetch_and_unpack(b, &asset, &dir, &pack.dir, "listening model", cancel, progress).and_then(|()| if missing_files(&dir, &pack.kind).is_empty() { Ok(()) } else { Err(bad()) });
            if r.is_err() {
                let _ = fs::remove_dir_all(&dir);
            }
            r?;
        }
        Some(files) => {
            let tmp = PathBuf::from(format!("{}.tmp", dir.display()));
            let _ = fs::remove_dir_all(&tmp);
            fs::create_dir_all(&tmp).map_err(disk)?;
            let r = (|| {
                let mut base = 0u64;
                for f in files {
                    let b0 = base;
                    b.download(f, &tmp.join(&f.file), cancel, &|d| progress(b0 + d.min(f.size_bytes)))?;
                    base += f.size_bytes;
                    progress(base);
                }
                if !missing_files(&tmp, &pack.kind).is_empty() {
                    return Err(bad());
                }
                let _ = fs::remove_dir_all(&dir);
                fs::rename(&tmp, &dir).map_err(disk)
            })();
            let _ = fs::remove_dir_all(&tmp);
            if r.is_err() {
                let _ = fs::remove_dir_all(&dir);
            }
            r?;
        }
    }
    mark(&dir, &pack.id)?;
    Ok(dir)
}

// ---- the real network and system ----------------------------------------------------------------------------------

fn unsafe_name(raw: &str) -> bool {
    let n = raw.replace('\\', "/");
    let drive = n.len() >= 2 && n.as_bytes()[1] == b':' && n.as_bytes()[0].is_ascii_alphabetic();
    n.is_empty() || n.contains('\0') || n.starts_with('/') || drive || n.split('/').any(|p| p == "..")
}

fn tar_program() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        root.join("System32").join("tar.exe")
    } else {
        PathBuf::from("tar")
    }
}

fn run_tool(cmd: &Path, args: &[&std::ffi::OsStr]) -> std::io::Result<std::process::Output> {
    let mut c = std::process::Command::new(cmd);
    c.args(args).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.output()
}

/// Unpacks with the tar program every supported system has (Windows 10+ ships bsdtar as tar.exe). The list of names is
/// checked first, so an archive can never write outside its target folder.
pub fn extract_tarball(archive: &Path, dest: &Path) -> Result<(), VoiceError> {
    let tar = tar_program();
    let listing = run_tool(&tar, &["-tf".as_ref(), archive.as_os_str()]).ok().filter(|o| o.status.success());
    let Some(listing) = listing else { return Err(VoiceError::engine("The voice download could not be opened. Try again, or remove it and download it again.")) };
    let text = String::from_utf8_lossy(&listing.stdout).into_owned();
    let names: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    if names.is_empty() {
        return Err(VoiceError::engine("The voice download was empty."));
    }
    if names.iter().any(|n| unsafe_name(n)) {
        return Err(VoiceError::engine("The voice download contains an unsafe file name, so it was not installed."));
    }
    fs::create_dir_all(dest).map_err(disk)?;
    let ok = run_tool(&tar, &["-xf".as_ref(), archive.as_os_str(), "-C".as_ref(), dest.as_os_str()]).is_ok_and(|o| o.status.success());
    if ok {
        Ok(())
    } else {
        Err(VoiceError::new("disk", "The voice download could not be unpacked. Check the free disk space and try again."))
    }
}

/// macOS only: ad-hoc sign the downloaded libraries so the system lets them load.
pub fn sign_dir(dir: &Path) -> Result<(), VoiceError> {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "dylib" || x == "node") {
                    out.push(p);
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, &mut files);
    for f in files {
        let ok = run_tool(Path::new("codesign"), &["--force".as_ref(), "-s".as_ref(), "-".as_ref(), f.as_os_str()]).is_ok_and(|o| o.status.success());
        if !ok {
            return Err(VoiceError::engine("The voice engine could not be prepared for this Mac."));
        }
    }
    Ok(())
}

pub struct RealBackend;

impl Backend for RealBackend {
    fn download(&self, a: &Asset, dest: &Path, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), VoiceError> {
        use crate::ai::download::{download_verified, Deps, Request, UreqFetch};
        let fetch = UreqFetch::new();
        let free = |dir: &Path| crate::settings::service::disk_space(dir).map(|(f, _)| f);
        let on = |d: u64, _t: u64| progress(d);
        let deps = Deps { fetch: &fetch, allowed: &super::catalog::host_allowed, free_bytes: &free, cancel, on_progress: &on };
        download_verified(&deps, &Request { url: &a.url, dest, sha256: &a.sha256, size_bytes: a.size_bytes })?;
        Ok(())
    }
    fn extract(&self, archive: &Path, dest: &Path) -> Result<(), VoiceError> {
        extract_tarball(archive, dest)
    }
    fn sign(&self, dir: &Path) -> Result<(), VoiceError> {
        sign_dir(dir)
    }
}

#[cfg(test)]
mod tests;
