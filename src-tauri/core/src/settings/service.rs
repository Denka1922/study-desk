//! The one doorway from the page to Settings. Port of desktop/settings/ipc.js (the checks) and the service object in main.js.
//! Every call is checked: which command, and exactly what was sent. The window shell only forwards (name, arg) here.

use super::files::{Files, FOLDER_IDS};
use super::meters::Meters;
use super::storage::Storage;
use super::{failure, valid_storage_id, BadRequest};
use serde_json::{json, Value};

pub const NAMES: [&str; 5] = ["storage:usage", "storage:remove", "meters:read", "files:info", "files:open"];

pub struct Service {
    pub storage: Storage,
    pub files: Files,
    pub meters: Meters,
}

fn bad_request() -> BadRequest {
    BadRequest::new("The request was not valid.")
}

fn id_of(arg: &Value) -> Option<&str> {
    arg.as_object().and_then(|o| o.get("id")).and_then(Value::as_str)
}

impl Service {
    /// `Ok(value)` goes back as the answer; `Err({kind, message})` goes back as the page's rejection.
    pub fn call(&self, name: &str, arg: &Value) -> Result<Value, Value> {
        self.run(name, arg).map_err(|e| failure(&e))
    }

    fn run(&self, name: &str, arg: &Value) -> Result<Value, BadRequest> {
        match name {
            "storage:usage" => Ok(json!(self.storage.usage())),
            "meters:read" => Ok(self.meters.read()),
            "files:info" => Ok(json!(self.files.info())),
            "storage:remove" => {
                let id = id_of(arg).filter(|i| valid_storage_id(i)).ok_or_else(bad_request)?;
                self.storage.remove(id).map(|removed| json!({ "removed": removed }))
            }
            "files:open" => {
                let id = id_of(arg).filter(|i| FOLDER_IDS.contains(i)).ok_or_else(bad_request)?;
                self.files.open(id)
            }
            _ => Err(bad_request()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::files::Facts;
    use crate::settings::handlers::DirHandlers;
    use crate::settings::meters::Gpu;
    use crate::settings::storage::{AiModel, Item};
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;

    fn make(root: &Path) -> Service {
        let ai = root.join("data/ai");
        let voice = root.join("data/voice-data");
        let models = vec![AiModel { id: "m1".into(), title: "Model".into(), file: "m1.gguf".into() }];
        Service {
            storage: Storage {
                ai_dir: ai.clone(),
                voice_dir: voice.clone(),
                ai_models: models.clone(),
                voice_packs: vec![Item { id: "kokoro".into(), title: "Kokoro".into() }],
                listen_packs: vec![],
                disk: Box::new(|_| Some((10, 20))),
                handlers: Box::new(DirHandlers { ai_dir: ai.clone(), voice_dir: voice.clone(), ai_models: models }),
            },
            files: Files {
                facts: Facts { version: "1".into(), platform: "p".into(), arch: "a".into(), os_release: "r".into(), total_ram_bytes: 1, cores: 1, gpu_name: String::new(), versions: BTreeMap::new() },
                program_dir: root.join("prog"),
                data_dir: root.join("data"),
                ai_dir: ai,
                voice_dir: voice,
                open_path: Box::new(|_| Ok(())),
            },
            meters: Meters::with_gpu_reader(|| Gpu::Unavailable("unreadable"), String::new),
        }
    }

    #[test]
    fn every_command_the_page_uses_answers() {
        let d = tempfile::tempdir().unwrap();
        let s = make(d.path());
        assert!(s.call("storage:usage", &Value::Null).unwrap()["items"].is_array());
        assert!(s.call("meters:read", &Value::Null).unwrap()["ram"].is_object());
        assert_eq!(s.call("files:info", &Value::Null).unwrap()["folders"].as_array().unwrap().len(), 4);
        assert_eq!(s.call("files:open", &json!({"id": "ai"})).unwrap(), json!({"opened": "ai"}));
        assert_eq!(NAMES.len(), 5);
    }

    #[test]
    fn remove_deletes_the_file_and_answers_with_the_id() {
        let d = tempfile::tempdir().unwrap();
        let s = make(d.path());
        let f = d.path().join("data/ai/models/m1.gguf");
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, b"abc").unwrap();
        assert_eq!(s.call("storage:usage", &Value::Null).unwrap()["usedBytes"], 3);
        assert_eq!(s.call("storage:remove", &json!({"id": "ai-model:m1"})).unwrap(), json!({"removed": "ai-model:m1"}));
        assert!(!f.exists());
        assert_eq!(s.call("storage:usage", &Value::Null).unwrap()["usedBytes"], 0);
    }

    #[test]
    fn bad_requests_get_short_fixed_messages() {
        let d = tempfile::tempdir().unwrap();
        let s = make(d.path());
        let bad = json!({"kind": "bad", "message": "The request was not valid."});
        for (name, arg) in [
            ("storage:remove", Value::Null),
            ("storage:remove", json!("ai-engine")),
            ("storage:remove", json!({"id": 5})),
            ("storage:remove", json!({"id": "AI-ENGINE"})),
            ("storage:remove", json!({"id": "x".repeat(81)})),
            ("files:open", json!({"id": "/etc"})),
            ("files:open", json!({"id": "../x"})),
            ("files:open", Value::Null),
            ("nope", Value::Null),
            ("", Value::Null),
        ] {
            assert_eq!(s.call(name, &arg).unwrap_err(), bad, "{name} {arg}");
        }
        // a well-formed id that is not in the catalogs is refused by the storage rules
        assert_eq!(s.call("storage:remove", &json!({"id": "ai-model:ghost"})).unwrap_err(), json!({"kind": "bad", "message": "That item is not known."}));
    }
}

/// Free and total bytes of the disk that holds `dir` (or its nearest existing parent). None when it cannot be read.
pub fn disk_space(dir: &std::path::Path) -> Option<(u64, u64)> {
    let mut d = dir;
    while !d.exists() {
        d = d.parent()?;
    }
    // On Windows canonicalize() gives `\\?\C:\...`, which never matches a disk's mount point `C:\`.
    #[cfg(windows)]
    let d = std::path::absolute(d).ok()?;
    #[cfg(not(windows))]
    let d = d.canonicalize().ok()?;
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks.iter().filter(|x| d.starts_with(x.mount_point())).max_by_key(|x| x.mount_point().as_os_str().len()).map(|x| (x.available_space(), x.total_space()))
}

/// The real thing, built from the folders the shell found. `open_path` opens a folder in the system file manager.
pub fn build(
    data_dir: std::path::PathBuf,
    program_dir: std::path::PathBuf,
    facts: super::files::Facts,
    gpu_name: impl Fn() -> String + Send + Sync + 'static,
    open_path: impl Fn(&std::path::Path) -> Result<(), String> + Send + Sync + 'static,
) -> Service {
    build_with_handlers(data_dir, program_dir, facts, gpu_name, open_path, |h| Box::new(h))
}

/// Like `build`, but the shell can put the running services in front of the file removal (the AI engine must end
/// before its files are deleted, as the Electron version did through its services).
pub fn build_with_handlers(
    data_dir: std::path::PathBuf,
    program_dir: std::path::PathBuf,
    facts: super::files::Facts,
    gpu_name: impl Fn() -> String + Send + Sync + 'static,
    open_path: impl Fn(&std::path::Path) -> Result<(), String> + Send + Sync + 'static,
    make_handlers: impl FnOnce(super::handlers::DirHandlers) -> Box<dyn super::storage::Handlers>,
) -> Service {
    let ai_dir = data_dir.join("ai");
    let voice_dir = data_dir.join("voice-data");
    let ai_cat: Value = serde_json::from_str(crate::catalog::AI_CATALOG).unwrap_or(Value::Null);
    let voice_cat: Value = serde_json::from_str(crate::catalog::VOICE_CATALOG).unwrap_or(Value::Null);
    let ai_models = crate::catalog::ai_models(&ai_cat);
    Service {
        storage: Storage {
            ai_dir: ai_dir.clone(),
            voice_dir: voice_dir.clone(),
            ai_models: ai_models.clone(),
            voice_packs: crate::catalog::voice_packs(&voice_cat),
            listen_packs: crate::catalog::listen_packs(&voice_cat),
            disk: Box::new(disk_space),
            handlers: make_handlers(super::handlers::DirHandlers { ai_dir: ai_dir.clone(), voice_dir: voice_dir.clone(), ai_models }),
        },
        files: Files { facts, program_dir, data_dir, ai_dir, voice_dir, open_path: Box::new(open_path) },
        meters: Meters::new(gpu_name),
    }
}

#[cfg(test)]
mod build_tests {
    use super::*;
    use crate::settings::files::Facts;
    use std::collections::BTreeMap;

    #[test]
    fn built_service_knows_the_shipped_catalogs_and_reads_the_disk() {
        let d = tempfile::tempdir().unwrap();
        let facts = Facts { version: "1".into(), platform: "p".into(), arch: "a".into(), os_release: "r".into(), total_ram_bytes: 1, cores: 1, gpu_name: String::new(), versions: BTreeMap::new() };
        let s = build(d.path().join("data"), d.path().join("prog"), facts, String::new, |_| Ok(()));
        assert!(s.storage.ai_models.iter().any(|m| m.id == "nemotron-3-nano-4b"));
        assert!(!s.storage.voice_packs.is_empty());
        let u = s.call("storage:usage", &Value::Null).unwrap();
        assert!(u["items"].as_array().unwrap().is_empty()); // nothing downloaded yet
        let (free, total) = disk_space(d.path()).expect("the temp folder is on a disk");
        assert!(total > 0 && free <= total);
        assert!(disk_space(&d.path().join("not/yet/created")).is_some(), "a folder that does not exist yet uses its parent");
    }
}
