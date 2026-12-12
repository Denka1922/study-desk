//! Remembers spoken lines on disk so a lesson read twice is not made twice. Small, and cleaned by age when it grows.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const MAX_BYTES: u64 = 150 * 1024 * 1024;
const PART_MAX_AGE: Duration = Duration::from_secs(10 * 60);

/// First 40 hex characters of the SHA-256 of the JSON of `parts`.
pub fn key_for(parts: &[Value]) -> String {
    let json = serde_json::to_string(parts).unwrap_or_default();
    let digest = Sha256::digest(json.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect::<String>()[..40].to_string()
}

pub struct Cache {
    dir: PathBuf,
    max: u64,
}

impl Cache {
    pub fn new(dir: PathBuf) -> Self {
        Cache { dir, max: MAX_BYTES }
    }
    pub fn with_max(dir: PathBuf, max: u64) -> Self {
        Cache { dir, max }
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    pub fn file(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.wav"))
    }
    /// The sound for a key, or None when it is not there. Reading counts as use, so it stays.
    pub fn read(&self, key: &str) -> Option<Vec<u8>> {
        let f = self.file(key);
        let b = fs::read(&f).ok()?;
        if let Ok(h) = fs::OpenOptions::new().write(true).open(&f) {
            let _ = h.set_modified(SystemTime::now());
        }
        Some(b)
    }
    /// Stores a sound whole or not at all.
    pub fn write(&self, key: &str, wav: &[u8]) -> std::io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let f = self.file(key);
        let part = part_of(&f);
        let r = fs::write(&part, wav).and_then(|()| fs::rename(&part, &f));
        if r.is_err() {
            let _ = fs::remove_file(&part);
        }
        r
    }
    /// A temporary name next to the final file, for the worker to write into.
    pub fn part_file(&self, key: &str) -> PathBuf {
        part_of(&self.file(key))
    }
    pub fn prune(&self) {
        let Ok(rd) = fs::read_dir(&self.dir) else { return };
        let mut list: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            let Ok(m) = e.metadata() else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            let t = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if name.ends_with(".part") {
                if t.elapsed().map(|a| a > PART_MAX_AGE).unwrap_or(false) {
                    let _ = fs::remove_file(&p);
                }
            } else if name.ends_with(".wav") {
                list.push((p, m.len(), t));
            }
        }
        let mut total: u64 = list.iter().map(|x| x.1).sum();
        list.sort_by_key(|x| x.2);
        for (p, size, _) in list {
            if total <= self.max {
                break;
            }
            if fs::remove_file(&p).is_ok() {
                total -= size;
            }
        }
    }
    pub fn clear(&self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn part_of(f: &Path) -> PathBuf {
    let mut s = f.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_are_stable_and_distinct() {
        let a = key_for(&[json!("kokoro"), json!("v"), json!(1.0), json!("hi")]);
        assert_eq!(a.len(), 40);
        assert_eq!(a, key_for(&[json!("kokoro"), json!("v"), json!(1.0), json!("hi")]));
        assert_ne!(a, key_for(&[json!("kokoro"), json!("v"), json!(1.0), json!("hi!")]));
        assert_ne!(a, key_for(&[json!("kokoro"), json!("v"), json!(1.1), json!("hi")]));
    }

    #[test]
    fn write_read_and_prune_oldest_first() {
        let d = tempfile::tempdir().unwrap();
        let c = Cache::with_max(d.path().join("cache"), 25);
        assert!(c.read("nope").is_none());
        c.write("a", &[1u8; 10]).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        c.write("b", &[2u8; 10]).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        c.write("c", &[3u8; 10]).unwrap();
        assert_eq!(c.read("a").unwrap(), vec![1u8; 10]); // using "a" makes it the newest
        c.prune();
        assert!(c.read("b").is_none(), "the oldest unused one went");
        assert!(c.file("a").exists() && c.file("c").exists());
        assert!(!c.part_file("a").exists());
    }

    #[test]
    fn old_part_files_are_removed_fresh_ones_kept() {
        let d = tempfile::tempdir().unwrap();
        let c = Cache::new(d.path().to_path_buf());
        let old = d.path().join("old.wav.part");
        let fresh = d.path().join("fresh.wav.part");
        fs::write(&old, b"x").unwrap();
        fs::write(&fresh, b"x").unwrap();
        let h = fs::OpenOptions::new().write(true).open(&old).unwrap();
        h.set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        drop(h);
        c.prune();
        assert!(!old.exists() && fresh.exists());
    }

    #[test]
    fn clear_removes_everything() {
        let d = tempfile::tempdir().unwrap();
        let c = Cache::new(d.path().join("cache"));
        c.write("a", b"x").unwrap();
        c.clear();
        assert!(!d.path().join("cache").exists());
    }
}
