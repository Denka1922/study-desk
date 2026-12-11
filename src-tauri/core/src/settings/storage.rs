//! What Study Desk keeps on the disk (AI models, voices, listening models, caches) and how to remove each piece.
//! Removing goes through handlers owned by the services, so a running model is stopped before its file is deleted.

use super::BadRequest;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

/// Total size of everything below `dir`. A missing folder is 0. Links are not followed.
pub fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else { return 0 };
    let mut total = 0u64;
    for e in entries.flatten() {
        let Ok(ft) = e.file_type() else { continue }; // file_type() does not follow links
        if ft.is_dir() {
            total += dir_size(&e.path());
        } else if ft.is_file() {
            total += e.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    total
}

fn file_size(p: &Path) -> u64 {
    fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct AiModel {
    pub id: String,
    pub title: String,
    pub file: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UsageItem {
    pub id: String,
    pub group: &'static str,
    pub title: String,
    pub bytes: u64,
    pub removable: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub items: Vec<UsageItem>,
    pub used_bytes: u64,
    pub free_bytes: Option<u64>,
    pub disk_bytes: Option<u64>,
}

/// The services that own the files. Each call returns `Err(())` only for a real failure.
pub trait Handlers: Send + Sync {
    fn remove_ai_model(&self, id: &str) -> Result<(), String>;
    fn remove_ai_engine(&self) -> Result<(), String>;
    fn remove_voice_pack(&self, id: &str) -> Result<(), String>;
    fn remove_listen_pack(&self, id: &str) -> Result<(), String>;
    fn clear_voice_cache(&self) -> Result<(), String>;
}

/// (free, total) bytes of the disk that holds the given folder; None when it could not be read.
pub type DiskReader = Box<dyn Fn(&Path) -> Option<(u64, u64)> + Send + Sync>;

pub struct Storage {
    pub ai_dir: PathBuf,
    pub voice_dir: PathBuf,
    pub ai_models: Vec<AiModel>,
    pub voice_packs: Vec<Item>,
    pub listen_packs: Vec<Item>,
    pub disk: DiskReader,
    pub handlers: Box<dyn Handlers>,
}

impl Storage {
    fn voice_root(&self) -> PathBuf {
        self.voice_dir.join("voice")
    }
    fn pack(&self, id: &str) -> PathBuf {
        self.voice_root().join("packs").join(id)
    }

    pub fn usage(&self) -> Usage {
        let mut items = Vec::new();
        let mut add = |id: String, group: &'static str, title: String, bytes: u64, removable: bool| {
            if bytes > 0 {
                items.push(UsageItem { id, group, title, bytes, removable });
            }
        };
        for m in &self.ai_models {
            let f = self.ai_dir.join("models").join(&m.file);
            let part = PathBuf::from(format!("{}.part", f.display()));
            add(format!("ai-model:{}", m.id), "ai", m.title.clone(), file_size(&f) + file_size(&part), true);
        }
        add("ai-engine".into(), "ai", "AI engine".into(), dir_size(&self.ai_dir.join("engine")), true);
        for p in &self.voice_packs {
            add(format!("voice-pack:{}", p.id), "voice", p.title.clone(), dir_size(&self.pack(&p.id)), true);
        }
        for p in &self.listen_packs {
            add(format!("listen-pack:{}", p.id), "listen", p.title.clone(), dir_size(&self.pack(&p.id)), true);
        }
        let shared = dir_size(&self.voice_root().join("engine")) + dir_size(&self.voice_root().join("vad"));
        add("voice-engine".into(), "voice", "Voice engine (shared)".into(), shared, false);
        add("voice-cache".into(), "cache", "Spoken lines kept for replay".into(), dir_size(&self.voice_root().join("cache")), true);
        let (free, total) = match (self.disk)(&self.ai_dir) {
            Some((f, t)) => (Some(f), Some(t)),
            None => (None, None),
        };
        let used = items.iter().map(|i| i.bytes).sum();
        Usage { items, used_bytes: used, free_bytes: free, disk_bytes: total }
    }

    /// Returns the removed id. Unknown ids are refused before any handler runs.
    pub fn remove(&self, id: &str) -> Result<String, BadRequest> {
        let unknown = || BadRequest::new("That item is not known.");
        let failed = |_: String| BadRequest::new("That could not be removed.");
        let (kind, rest) = id.split_once(':').map_or((id, ""), |(k, r)| (k, r));
        match (id, kind) {
            ("ai-engine", _) => self.handlers.remove_ai_engine().map_err(failed)?,
            ("voice-cache", _) => self.handlers.clear_voice_cache().map_err(failed)?,
            (_, "ai-model") if self.ai_models.iter().any(|m| m.id == rest) => self.handlers.remove_ai_model(rest).map_err(failed)?,
            (_, "voice-pack") if self.voice_packs.iter().any(|p| p.id == rest) => self.handlers.remove_voice_pack(rest).map_err(failed)?,
            (_, "listen-pack") if self.listen_packs.iter().any(|p| p.id == rest) => self.handlers.remove_listen_pack(rest).map_err(failed)?,
            _ => return Err(unknown()),
        }
        Ok(id.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);
    impl Handlers for Log {
        fn remove_ai_model(&self, id: &str) -> Result<(), String> { self.0.lock().unwrap().push(format!("model:{id}")); Ok(()) }
        fn remove_ai_engine(&self) -> Result<(), String> { self.0.lock().unwrap().push("engine".into()); Ok(()) }
        fn remove_voice_pack(&self, id: &str) -> Result<(), String> { self.0.lock().unwrap().push(format!("voice:{id}")); Ok(()) }
        fn remove_listen_pack(&self, id: &str) -> Result<(), String> { self.0.lock().unwrap().push(format!("listen:{id}")); Ok(()) }
        fn clear_voice_cache(&self) -> Result<(), String> { self.0.lock().unwrap().push("cache".into()); Ok(()) }
    }

    fn write(p: &Path, n: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![0u8; n]).unwrap();
    }

    fn make(dir: &Path, log: &Log) -> Storage {
        Storage {
            ai_dir: dir.join("ai"),
            voice_dir: dir.join("voice-data"),
            ai_models: vec![AiModel { id: "m1".into(), title: "Model one".into(), file: "m1.gguf".into() }, AiModel { id: "m2".into(), title: "Model two".into(), file: "m2.gguf".into() }],
            voice_packs: vec![Item { id: "kokoro".into(), title: "Kokoro".into() }],
            listen_packs: vec![Item { id: "whisper".into(), title: "Whisper".into() }],
            disk: Box::new(|_| Some((1000, 5000))),
            handlers: Box::new(log.clone()),
        }
    }

    #[test]
    fn dir_size_counts_files_and_missing_is_zero() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("a/b/one"), 10);
        write(&d.path().join("a/two"), 5);
        assert_eq!(dir_size(&d.path().join("a")), 15);
        assert_eq!(dir_size(&d.path().join("nope")), 0);
    }

    #[cfg(unix)]
    #[test]
    fn dir_size_does_not_follow_links() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("real/f"), 100);
        fs::create_dir_all(d.path().join("scan")).unwrap();
        std::os::unix::fs::symlink(d.path().join("real"), d.path().join("scan/link")).unwrap();
        assert_eq!(dir_size(&d.path().join("scan")), 0);
    }

    #[test]
    fn usage_lists_only_what_exists_and_sums() {
        let d = tempfile::tempdir().unwrap();
        let log = Log::default();
        let s = make(d.path(), &log);
        write(&d.path().join("ai/models/m1.gguf"), 100);
        write(&d.path().join("ai/models/m1.gguf.part"), 20); // an unfinished download counts too
        write(&d.path().join("ai/engine/bin"), 50);
        write(&d.path().join("voice-data/voice/packs/kokoro/v"), 30);
        write(&d.path().join("voice-data/voice/engine/e"), 7);
        write(&d.path().join("voice-data/voice/cache/c"), 3);
        let u = s.usage();
        let ids: Vec<_> = u.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["ai-model:m1", "ai-engine", "voice-pack:kokoro", "voice-engine", "voice-cache"]);
        assert_eq!(u.used_bytes, 120 + 50 + 30 + 7 + 3);
        assert!(!u.items.iter().find(|i| i.id == "voice-engine").unwrap().removable);
        assert_eq!((u.free_bytes, u.disk_bytes), (Some(1000), Some(5000)));
    }

    #[test]
    fn usage_serializes_for_the_page() {
        let d = tempfile::tempdir().unwrap();
        let log = Log::default();
        let s = make(d.path(), &log);
        write(&d.path().join("ai/engine/bin"), 1);
        let v = serde_json::to_value(s.usage()).unwrap();
        assert_eq!(v["items"][0], serde_json::json!({"id": "ai-engine", "group": "ai", "title": "AI engine", "bytes": 1, "removable": true}));
        assert_eq!(v["usedBytes"], 1);
        assert_eq!(v["freeBytes"], 1000);
        assert_eq!(v["diskBytes"], 5000);
    }

    #[test]
    fn remove_routes_to_the_owning_service() {
        let d = tempfile::tempdir().unwrap();
        let log = Log::default();
        let s = make(d.path(), &log);
        for id in ["ai-engine", "voice-cache", "ai-model:m2", "voice-pack:kokoro", "listen-pack:whisper"] {
            assert_eq!(s.remove(id).unwrap(), id);
        }
        assert_eq!(*log.0.lock().unwrap(), ["engine", "cache", "model:m2", "voice:kokoro", "listen:whisper"]);
    }

    #[test]
    fn remove_refuses_unknown_ids_before_touching_anything() {
        let d = tempfile::tempdir().unwrap();
        let log = Log::default();
        let s = make(d.path(), &log);
        for id in ["", "ai-model:nope", "voice-engine", "voice-pack:../x", "whatever", "ai-model", "listen-pack:kokoro"] {
            assert_eq!(s.remove(id).unwrap_err(), BadRequest::new("That item is not known."), "{id}");
        }
        assert!(log.0.lock().unwrap().is_empty());
    }

    #[test]
    fn unreadable_disk_gives_nulls() {
        let d = tempfile::tempdir().unwrap();
        let mut s = make(d.path(), &Log::default());
        s.disk = Box::new(|_| None);
        let v = serde_json::to_value(s.usage()).unwrap();
        assert!(v["freeBytes"].is_null() && v["diskBytes"].is_null());
    }
}
