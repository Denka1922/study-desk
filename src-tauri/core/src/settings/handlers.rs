//! Removing downloads from the disk. Used by the Settings page.
//! Until the AI engine and the voice host are ported, nothing is running that could hold these files open; when they
//! are, the services will stop first and then call these (as the Electron version did through its services).

use super::storage::{AiModel, Handlers};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub struct DirHandlers {
    pub ai_dir: PathBuf,
    pub voice_dir: PathBuf,
    pub ai_models: Vec<AiModel>,
}

fn gone_ok(r: std::io::Result<()>) -> Result<(), String> {
    match r {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.kind().to_string()),
    }
}

fn rm_dir(p: &Path) -> Result<(), String> {
    gone_ok(fs::remove_dir_all(p))
}

/// A catalog id or file name is a single plain name: never a path.
fn plain(name: &str) -> Result<&str, String> {
    let ok = !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0']);
    ok.then_some(name).ok_or_else(|| "bad name".to_string())
}

impl DirHandlers {
    fn voice_root(&self) -> PathBuf {
        self.voice_dir.join("voice")
    }
}

impl Handlers for DirHandlers {
    fn remove_ai_model(&self, id: &str) -> Result<(), String> {
        let m = self.ai_models.iter().find(|m| m.id == id).ok_or("unknown model")?;
        let f = self.ai_dir.join("models").join(plain(&m.file)?);
        gone_ok(fs::remove_file(&f))?;
        gone_ok(fs::remove_file(PathBuf::from(format!("{}.part", f.display()))))
    }
    fn remove_ai_engine(&self) -> Result<(), String> {
        rm_dir(&self.ai_dir.join("engine"))
    }
    fn remove_voice_pack(&self, id: &str) -> Result<(), String> {
        rm_dir(&self.voice_root().join("packs").join(plain(id)?))
    }
    fn remove_listen_pack(&self, id: &str) -> Result<(), String> {
        self.remove_voice_pack(id)
    }
    fn clear_voice_cache(&self) -> Result<(), String> {
        rm_dir(&self.voice_root().join("cache"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(root: &Path) -> DirHandlers {
        DirHandlers { ai_dir: root.join("ai"), voice_dir: root.join("vd"), ai_models: vec![AiModel { id: "m".into(), title: "M".into(), file: "m.gguf".into() }, AiModel { id: "bad".into(), title: "B".into(), file: "../escape".into() }] }
    }
    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    #[test]
    fn removes_model_with_its_partial_download_and_keeps_others() {
        let d = tempfile::tempdir().unwrap();
        let h = make(d.path());
        touch(&d.path().join("ai/models/m.gguf"));
        touch(&d.path().join("ai/models/m.gguf.part"));
        touch(&d.path().join("ai/models/other.gguf"));
        h.remove_ai_model("m").unwrap();
        assert!(!d.path().join("ai/models/m.gguf").exists() && !d.path().join("ai/models/m.gguf.part").exists());
        assert!(d.path().join("ai/models/other.gguf").exists());
        h.remove_ai_model("m").unwrap(); // already gone is fine
    }

    #[test]
    fn removes_engine_packs_and_cache() {
        let d = tempfile::tempdir().unwrap();
        let h = make(d.path());
        touch(&d.path().join("ai/engine/bin"));
        touch(&d.path().join("vd/voice/packs/kokoro/v"));
        touch(&d.path().join("vd/voice/packs/whisper/w"));
        touch(&d.path().join("vd/voice/cache/c"));
        touch(&d.path().join("vd/voice/engine/keep"));
        h.remove_ai_engine().unwrap();
        h.remove_voice_pack("kokoro").unwrap();
        h.remove_listen_pack("whisper").unwrap();
        h.clear_voice_cache().unwrap();
        for gone in ["ai/engine", "vd/voice/packs/kokoro", "vd/voice/packs/whisper", "vd/voice/cache"] {
            assert!(!d.path().join(gone).exists(), "{gone}");
        }
        assert!(d.path().join("vd/voice/engine/keep").exists(), "the shared voice engine is never removed here");
    }

    #[test]
    fn never_leaves_the_download_folders() {
        let d = tempfile::tempdir().unwrap();
        let h = make(d.path());
        touch(&d.path().join("escape"));
        assert!(h.remove_ai_model("bad").is_err());
        assert!(h.remove_ai_model("nope").is_err());
        for id in ["..", "../x", "a/b", "a\\b", "", "."] {
            assert!(h.remove_voice_pack(id).is_err(), "{id:?}");
        }
        assert!(d.path().join("escape").exists());
    }
}
