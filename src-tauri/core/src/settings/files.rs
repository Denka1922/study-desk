//! Study Desk's own folders: where the program and its data live, how big they are, and a safe "open folder".
//! The page names a folder by id (program, data, ai, voice); it can never hand over a path.

use super::{storage::dir_size, BadRequest};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const FOLDER_IDS: [&str; 4] = ["program", "data", "ai", "voice"];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Folder {
    pub id: &'static str,
    pub title: &'static str,
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub version: String,
    pub platform: String,
    pub arch: String,
    pub os_release: String,
    pub total_ram_bytes: u64,
    pub cores: usize,
    pub gpu_name: String,
    pub versions: BTreeMap<String, String>,
    pub folders: Vec<Folder>,
}

pub struct Facts {
    pub version: String,
    pub platform: String,
    pub arch: String,
    pub os_release: String,
    pub total_ram_bytes: u64,
    pub cores: usize,
    pub gpu_name: String,
    pub versions: BTreeMap<String, String>,
}

/// Opens a folder in the system file manager. Returns Err when it could not.
pub type OpenPath = Box<dyn Fn(&std::path::Path) -> Result<(), String> + Send + Sync>;

pub struct Files {
    pub facts: Facts,
    pub program_dir: PathBuf,
    pub data_dir: PathBuf,
    pub ai_dir: PathBuf,
    pub voice_dir: PathBuf,
    pub open_path: OpenPath,
}

impl Files {
    fn dir(&self, id: &str) -> Option<(&'static str, &PathBuf)> {
        match id {
            "program" => Some(("Program", &self.program_dir)),
            "data" => Some(("Your data", &self.data_dir)),
            "ai" => Some(("AI downloads", &self.ai_dir)),
            "voice" => Some(("Voice and listening downloads", &self.voice_dir)),
            _ => None,
        }
    }

    pub fn info(&self) -> Info {
        let folders = FOLDER_IDS
            .iter()
            .map(|id| {
                let (title, path) = self.dir(id).expect("known id");
                Folder { id, title, path: path.display().to_string(), bytes: dir_size(path) }
            })
            .collect();
        let f = &self.facts;
        Info {
            version: f.version.clone(),
            platform: f.platform.clone(),
            arch: f.arch.clone(),
            os_release: f.os_release.clone(),
            total_ram_bytes: f.total_ram_bytes,
            cores: f.cores,
            gpu_name: f.gpu_name.clone(),
            versions: f.versions.clone(),
            folders,
        }
    }

    pub fn open(&self, id: &str) -> Result<serde_json::Value, BadRequest> {
        let (_, path) = self.dir(id).ok_or_else(|| BadRequest::new("That folder is not known."))?;
        let _ = std::fs::create_dir_all(path);
        (self.open_path)(path).map_err(|_| BadRequest::new("The folder could not be opened."))?;
        Ok(serde_json::json!({ "opened": id }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn make(root: &std::path::Path, opened: Arc<Mutex<Vec<PathBuf>>>, fail: bool) -> Files {
        Files {
            facts: Facts { version: "1.0.4".into(), platform: "linux".into(), arch: "x86_64".into(), os_release: "6".into(), total_ram_bytes: 8, cores: 4, gpu_name: String::new(), versions: BTreeMap::from([("tauri".to_string(), "2".to_string())]) },
            program_dir: root.join("program"),
            data_dir: root.join("data"),
            ai_dir: root.join("data/ai"),
            voice_dir: root.join("data/voice-data"),
            open_path: Box::new(move |p| {
                opened.lock().unwrap().push(p.to_path_buf());
                if fail { Err("no".into()) } else { Ok(()) }
            }),
        }
    }

    #[test]
    fn info_has_the_four_folders_with_sizes() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("data/ai")).unwrap();
        std::fs::write(d.path().join("data/ai/x"), [0u8; 9]).unwrap();
        let f = make(d.path(), Default::default(), false);
        let info = f.info();
        let ids: Vec<_> = info.folders.iter().map(|x| x.id).collect();
        assert_eq!(ids, FOLDER_IDS);
        assert_eq!(info.folders[2].bytes, 9);
        let v = serde_json::to_value(&info).unwrap();
        assert_eq!(v["totalRamBytes"], 8);
        assert_eq!(v["gpuName"], "");
        assert_eq!(v["versions"]["tauri"], "2");
        assert_eq!(v["folders"][0]["title"], "Program");
    }

    #[test]
    fn open_creates_the_folder_and_hands_it_to_the_system() {
        let d = tempfile::tempdir().unwrap();
        let opened = Arc::new(Mutex::new(vec![]));
        let f = make(d.path(), opened.clone(), false);
        assert_eq!(f.open("voice").unwrap(), serde_json::json!({"opened": "voice"}));
        assert!(d.path().join("data/voice-data").is_dir());
        assert_eq!(*opened.lock().unwrap(), [d.path().join("data/voice-data")]);
    }

    #[test]
    fn open_refuses_unknown_ids_and_reports_failure_in_plain_words() {
        let d = tempfile::tempdir().unwrap();
        let opened = Arc::new(Mutex::new(vec![]));
        let f = make(d.path(), opened.clone(), false);
        for id in ["", "../etc", "/tmp", "AI", "ai/.."] {
            assert_eq!(f.open(id).unwrap_err(), BadRequest::new("That folder is not known."));
        }
        assert!(opened.lock().unwrap().is_empty());
        let bad = make(d.path(), Default::default(), true);
        assert_eq!(bad.open("ai").unwrap_err(), BadRequest::new("The folder could not be opened."));
    }
}
