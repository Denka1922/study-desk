//! The engine build and the AI models Study Desk may download, plus the download host allowlist.
//! Port of desktop/ai/catalog.js. The JSON file is the one the Electron version used.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CATALOG_JSON: &str = include_str!("../../data/ai-catalog.json");
const ALLOWED_SUFFIXES: [&str; 4] = ["github.com", "githubusercontent.com", "huggingface.co", "hf.co"];
pub const ASSET_IDS: [&str; 4] = ["win-x64-cpu", "win-x64-vulkan", "mac-arm64", "mac-x64"];

fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct License {
    pub name: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Languages {
    #[serde(default)]
    pub strong: Vec<String>,
    #[serde(default)]
    pub fair: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default)]
    pub params: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub min_ram_bytes: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rec_ram_bytes: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub kv_bytes_per_token: u64,
    pub license: License,
    #[serde(default)]
    pub tier: u32,
    #[serde(default)]
    pub line: String,
    #[serde(default)]
    pub languages: Languages,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub list_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub file: String,
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub format: String,
    pub server_path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Engine {
    pub tag: String,
    pub assets: BTreeMap<String, Asset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Catalog {
    #[serde(default)]
    pub schema: u32,
    pub engine: Engine,
    pub models: Vec<Model>,
}

impl Catalog {
    pub fn shipped() -> Catalog {
        serde_json::from_str(CATALOG_JSON).expect("the shipped AI catalog is valid JSON")
    }

    /// A model the student can download and run (never a list-only one).
    pub fn downloadable(&self, id: &str) -> Option<&Model> {
        let ok = !id.is_empty() && id.len() <= 60 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_' || b == b'-');
        if !ok {
            return None;
        }
        self.models.iter().find(|m| m.id == id && !m.list_only)
    }

    pub fn by_id(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }
}

impl Model {
    /// The model's file name; it never reaches outside the models folder.
    pub fn file_name(&self) -> Option<&str> {
        self.file.as_deref().filter(|f| !f.is_empty() && !f.contains(['/', '\\']) && *f != "..")
    }
}

/// https only, no credentials, host equals or is a subdomain of an allowlisted host.
pub fn host_allowed(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() {
        return false;
    }
    let Some(host) = u.host_str() else { return false };
    let h = host.to_ascii_lowercase();
    ALLOWED_SUFFIXES.iter().any(|s| h == *s || h.ends_with(&format!(".{s}")))
}

fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Returns a list of problems; empty means valid.
pub fn validate(c: &Catalog) -> Vec<String> {
    let mut bad = Vec::new();
    if c.schema != 1 {
        bad.push("schema must be 1".to_string());
    }
    for id in ASSET_IDS {
        let Some(a) = c.engine.assets.get(id) else {
            bad.push(format!("engine asset missing: {id}"));
            continue;
        };
        if !hex(&a.sha256, 64) {
            bad.push(format!("engine {id}: sha256 must be 64 hex characters"));
        }
        if a.size_bytes == 0 {
            bad.push(format!("engine {id}: sizeBytes"));
        }
        if !host_allowed(&a.url) || !a.url.ends_with(&a.file) {
            bad.push(format!("engine {id}: url must be an allowed host and end with the file name"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    for m in &c.models {
        if !seen.insert(m.id.as_str()) {
            bad.push(format!("duplicate model id: {}", m.id));
        }
        if m.license.name.is_empty() {
            bad.push(format!("{}: license missing", m.id));
        }
        if m.languages.strong.is_empty() {
            bad.push(format!("{}: languages.strong missing", m.id));
        }
        if m.list_only {
            // shown to the student as "too big for this PC"; nothing about it can be downloaded
            if m.enabled || m.url.is_some() || m.file.is_some() || m.sha256.is_some() {
                bad.push(format!("{}: a list-only model must not be enabled or have a download", m.id));
            }
            if m.needs.as_deref().is_none_or(|n| n.chars().count() < 10) {
                bad.push(format!("{}: a list-only model needs a \"needs\" sentence", m.id));
            }
            continue;
        }
        let url = m.url.as_deref().unwrap_or("");
        let file = m.file.as_deref().unwrap_or("");
        if !host_allowed(url) || file.is_empty() || !url.ends_with(file) || m.file_name().is_none() {
            bad.push(format!("{}: url must be an allowed host and end with the file name", m.id));
        }
        if m.enabled {
            if !hex(m.sha256.as_deref().unwrap_or(""), 64) {
                bad.push(format!("{}: enabled model needs a 64-hex sha256", m.id));
            }
            if m.size_bytes == 0 {
                bad.push(format!("{}: enabled model needs sizeBytes", m.id));
            }
            // the url must pin a 40-hex revision: /resolve/<40 hex>/
            let pinned = url.split("/resolve/").nth(1).and_then(|r| r.split('/').next()).is_some_and(|r| hex(r, 40));
            if !pinned {
                bad.push(format!("{}: enabled model url must pin a 40-hex revision", m.id));
            }
        }
    }
    bad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_catalog_is_valid() {
        let c = Catalog::shipped();
        assert_eq!(validate(&c), Vec::<String>::new());
        assert!(c.models.iter().any(|m| m.list_only));
        assert!(c.downloadable("qwen3-4b").is_some());
        assert!(c.downloadable("nemotron-3-ultra-550b-a55b").is_none(), "list-only models cannot be downloaded");
    }

    #[test]
    fn only_https_on_allowed_hosts_without_credentials() {
        assert!(host_allowed("https://github.com/a/b"));
        assert!(host_allowed("https://cdn-lfs.huggingface.co/x"));
        assert!(host_allowed("https://objects.githubusercontent.com/x"));
        assert!(!host_allowed("http://github.com/a"));
        assert!(!host_allowed("https://evilgithub.com/a"));
        assert!(!host_allowed("https://github.com.evil.com/a"));
        assert!(!host_allowed("https://user:pw@github.com/a"));
        assert!(!host_allowed("not a url"));
    }

    #[test]
    fn a_broken_catalog_is_reported() {
        let mut c = Catalog::shipped();
        c.models[0].sha256 = Some("zz".into());
        c.models[0].url = Some("https://example.com/x/".to_string() + c.models[0].file.as_deref().unwrap());
        c.models[1].id = c.models[0].id.clone();
        c.engine.assets.remove("mac-x64");
        let bad = validate(&c);
        assert!(bad.iter().any(|b| b.contains("engine asset missing: mac-x64")));
        assert!(bad.iter().any(|b| b.contains("duplicate model id")));
        assert!(bad.iter().any(|b| b.contains("64-hex sha256")));
        assert!(bad.iter().any(|b| b.contains("allowed host")));
    }

    #[test]
    fn model_json_keeps_the_fields_the_page_reads() {
        let c = Catalog::shipped();
        let v = serde_json::to_value(&c.models[0]).unwrap();
        assert_eq!(v["id"], "nemotron-3-nano-4b");
        assert_eq!(v["license"]["name"], "NVIDIA Nemotron Open Model License");
        assert_eq!(v["languages"]["strong"][0], "English");
        assert!(v["sizeBytes"].as_u64().unwrap() > 0);
    }

    #[test]
    fn file_names_cannot_escape() {
        let mut m = Catalog::shipped().models[0].clone();
        assert!(m.file_name().is_some());
        m.file = Some("../x.gguf".into());
        assert!(m.file_name().is_none());
        m.file = Some("a\\b".into());
        assert!(m.file_name().is_none());
    }
}
