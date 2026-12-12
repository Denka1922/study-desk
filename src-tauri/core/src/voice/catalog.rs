//! The voice engine and the voice packs Study Desk may download, plus the download host allowlist for voices.
//! Port of desktop/voice/catalog.js. The JSON file is the one the Electron version used.

use super::ears::{required, EAR_KINDS};
use crate::ai::catalog::License;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const CATALOG_JSON: &str = include_str!("../../data/voice-catalog.json");
const ALLOWED_SUFFIXES: [&str; 5] = ["github.com", "githubusercontent.com", "huggingface.co", "hf.co", "registry.npmjs.org"];
pub const PLATFORMS: [&str; 3] = ["win-x64", "darwin-arm64", "darwin-x64"];
const KINDS: [&str; 2] = ["kokoro", "supertonic"];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub file: String,
    pub url: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Engine {
    pub version: String,
    pub license: License,
    /// The Node wrapper of the Electron version. Not used here: the native library is called directly.
    #[serde(default)]
    pub wrapper: Option<Asset>,
    pub platforms: BTreeMap<String, Asset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Voice {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub note: Option<String>,
    pub sid: i32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub blurb: String,
    pub kind: String,
    pub languages: Vec<String>,
    pub license: License,
    pub file: String,
    pub url: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub dir: String,
    pub voices: Vec<Voice>,
}

impl Pack {
    pub fn asset(&self) -> Asset {
        Asset { file: self.file.clone(), url: self.url.clone(), size_bytes: self.size_bytes, sha256: self.sha256.clone() }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct Tune {
    pub gain: Option<f32>,
    pub context: Option<f32>,
}

impl From<Tune> for super::ears::Tune {
    fn from(t: Tune) -> Self {
        super::ears::Tune { gain: t.gain, context: t.context }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EarsPack {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub blurb: String,
    pub kind: String,
    pub languages: Vec<String>,
    pub license: License,
    #[serde(default)]
    pub credit: String,
    pub dir: String,
    pub size_bytes: u64,
    /// One tar file ...
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    /// ... or a list of single files, each pinned on its own.
    #[serde(default)]
    pub files: Option<Vec<Asset>>,
    #[serde(default)]
    pub tune: Option<Tune>,
}

impl EarsPack {
    /// The one-archive form as an asset.
    pub fn archive(&self) -> Option<Asset> {
        Some(Asset { file: self.file.clone()?, url: self.url.clone()?, size_bytes: self.size_bytes, sha256: self.sha256.clone()? })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Ears {
    pub vad: Asset,
    #[serde(default)]
    pub packs: Vec<EarsPack>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Catalog {
    pub schema: u32,
    pub engine: Engine,
    #[serde(default)]
    pub packs: Vec<Pack>,
    #[serde(default)]
    pub ears: Option<Ears>,
}

impl Catalog {
    pub fn shipped() -> Catalog {
        serde_json::from_str(CATALOG_JSON).expect("the shipped voice catalog is valid JSON")
    }
    pub fn pack(&self, id: &str) -> Option<&Pack> {
        self.packs.iter().find(|p| p.id == id)
    }
    pub fn ears_pack(&self, id: &str) -> Option<&EarsPack> {
        self.ears.as_ref()?.packs.iter().find(|p| p.id == id)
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

/// 'win-x64' | 'darwin-arm64' | 'darwin-x64', or None when the engine has no build for this device.
pub fn platform_key(platform: &str, arch: &str) -> Option<&'static str> {
    let word = if platform == "win32" { "win" } else { platform };
    let k = format!("{word}-{arch}");
    PLATFORMS.into_iter().find(|p| *p == k)
}

fn id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 60 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn check_asset(bad: &mut Vec<String>, label: &str, a: &Asset) {
    if !hex64(&a.sha256) {
        bad.push(format!("{label}: sha256 must be 64 hex characters"));
    }
    if a.size_bytes == 0 {
        bad.push(format!("{label}: sizeBytes"));
    }
    if !host_allowed(&a.url) || !a.url.ends_with(&format!("/{}", a.file)) {
        bad.push(format!("{label}: url must be an allowed host and end with the file name"));
    }
    if !name_ok(&a.file) {
        bad.push(format!("{label}: file name"));
    }
}

/// Returns a list of problems; empty means valid.
pub fn validate(c: &Catalog) -> Vec<String> {
    let mut bad = Vec::new();
    if c.schema != 1 {
        bad.push("schema must be 1".into());
        return bad;
    }
    if c.engine.version.is_empty() || c.engine.license.name.is_empty() {
        bad.push("engine: version and license".into());
    }
    if let Some(w) = &c.engine.wrapper {
        check_asset(&mut bad, "engine wrapper", w);
    }
    for p in PLATFORMS {
        match c.engine.platforms.get(p) {
            Some(a) => check_asset(&mut bad, &format!("engine {p}"), a),
            None => bad.push(format!("engine {p}: missing")),
        }
    }
    let mut seen = std::collections::HashSet::new();
    for p in &c.packs {
        let l = format!("pack {}", p.id);
        if !id_ok(&p.id) || !seen.insert(p.id.clone()) {
            bad.push(format!("{l}: id"));
        }
        if !KINDS.contains(&p.kind.as_str()) {
            bad.push(format!("{l}: kind"));
        }
        if p.license.name.is_empty() {
            bad.push(format!("{l}: license missing"));
        }
        if p.languages.is_empty() {
            bad.push(format!("{l}: languages"));
        }
        if !name_ok(&p.dir) {
            bad.push(format!("{l}: dir"));
        }
        check_asset(&mut bad, &l, &p.asset());
        if p.voices.is_empty() {
            bad.push(format!("{l}: voices"));
        }
        let mut vs = std::collections::HashSet::new();
        for v in &p.voices {
            if !id_ok(&v.id) || !vs.insert(v.id.clone()) {
                bad.push(format!("{l}: voice id {}", v.id));
            }
            if v.sid < 0 {
                bad.push(format!("{l}: voice sid {}", v.id));
            }
            if v.name.is_empty() {
                bad.push(format!("{l}: voice name {}", v.id));
            }
        }
    }
    if let Some(e) = &c.ears {
        validate_ears(&mut bad, e, &mut seen);
    }
    bad
}

fn validate_ears(bad: &mut Vec<String>, e: &Ears, seen: &mut std::collections::HashSet<String>) {
    check_asset(bad, "voice activity file", &e.vad);
    if !e.vad.file.ends_with(".onnx") {
        bad.push("voice activity file: must be an .onnx file".into());
    }
    for p in &e.packs {
        let l = format!("listening model {}", p.id);
        if !id_ok(&p.id) || !seen.insert(p.id.clone()) {
            bad.push(format!("{l}: id"));
        }
        if !EAR_KINDS.contains(&p.kind.as_str()) {
            bad.push(format!("{l}: kind"));
        }
        if p.license.name.is_empty() {
            bad.push(format!("{l}: license missing"));
        }
        if p.credit.is_empty() {
            bad.push(format!("{l}: credit missing"));
        }
        let lang_ok = |s: &String| (2..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase());
        if p.languages.is_empty() || !p.languages.iter().all(lang_ok) {
            bad.push(format!("{l}: languages"));
        }
        if !name_ok(&p.dir) {
            bad.push(format!("{l}: dir"));
        }
        if let Some(t) = p.tune {
            let gain_ok = t.gain.is_none_or(|g| g > 0.0 && g <= 32.0);
            let ctx_ok = t.context.is_none_or(|c| (0.0..=1.0).contains(&c));
            if !gain_ok || !ctx_ok {
                bad.push(format!("{l}: tune"));
            }
        }
        match &p.files {
            Some(files) => {
                if p.file.is_some() || p.url.is_some() {
                    bad.push(format!("{l}: files cannot be combined with one archive"));
                }
                for f in files {
                    check_asset(bad, &format!("{l} file {}", f.file), f);
                }
                let names: Vec<&str> = files.iter().map(|f| f.file.as_str()).collect();
                let need = required(&p.kind);
                let unique = names.iter().collect::<std::collections::HashSet<_>>().len() == names.len();
                if !unique || need.iter().any(|n| !names.contains(n)) || names.iter().any(|n| !need.contains(n)) {
                    bad.push(format!("{l}: files must be exactly the files this kind of model needs, once each"));
                }
                if files.iter().map(|f| f.size_bytes).sum::<u64>() != p.size_bytes {
                    bad.push(format!("{l}: size must be the sum of the file sizes"));
                }
            }
            None => match p.archive() {
                Some(a) => check_asset(bad, &l, &a),
                None => bad.push(format!("{l}: missing file, url or sha256")),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_catalog_is_valid() {
        let c = Catalog::shipped();
        assert_eq!(validate(&c), Vec::<String>::new());
        assert!(c.pack("kokoro-en").is_some() && c.pack("supertonic-3").is_some());
        assert!(c.ears_pack("moonshine-en").is_some());
        assert_eq!(c.engine.version, "2.0.2");
        for p in PLATFORMS {
            assert!(c.engine.platforms.contains_key(p));
        }
    }

    #[test]
    fn host_rules() {
        assert!(host_allowed("https://registry.npmjs.org/a/-/a.tgz"));
        assert!(host_allowed("https://github.com/x"));
        assert!(host_allowed("https://release-assets.githubusercontent.com/x"));
        assert!(!host_allowed("http://github.com/x"));
        assert!(!host_allowed("https://user:pw@github.com/x"));
        assert!(!host_allowed("https://evilgithub.com/x"));
        assert!(!host_allowed("https://github.com.evil.org/x"));
        assert!(!host_allowed("not a url"));
    }

    #[test]
    fn platform_keys() {
        assert_eq!(platform_key("win32", "x64"), Some("win-x64"));
        assert_eq!(platform_key("darwin", "arm64"), Some("darwin-arm64"));
        assert_eq!(platform_key("darwin", "x64"), Some("darwin-x64"));
        assert_eq!(platform_key("linux", "x64"), None);
        assert_eq!(platform_key("win32", "arm64"), None);
    }

    #[test]
    fn problems_are_reported() {
        let mut c = Catalog::shipped();
        c.packs[0].sha256 = "xyz".into();
        c.packs[0].url = "https://evil.example/".to_string() + &c.packs[0].file;
        c.packs[1].id = c.packs[0].id.clone();
        c.packs[0].voices[0].sid = -1;
        let ears = c.ears.as_mut().unwrap();
        ears.packs[0].tune = Some(Tune { gain: Some(99.0), context: None });
        ears.packs[1].kind = "whisper".into();
        let bad = validate(&c).join("\n");
        assert!(bad.contains("sha256 must be 64 hex"), "{bad}");
        assert!(bad.contains("url must be an allowed host"), "{bad}");
        assert!(bad.contains("pack kokoro-en: id") || bad.contains(": id"), "{bad}");
        assert!(bad.contains("voice sid"), "{bad}");
        assert!(bad.contains("tune"), "{bad}");
        assert!(bad.contains("kind"), "{bad}");
        let mut d = Catalog::shipped();
        d.schema = 2;
        assert_eq!(validate(&d), ["schema must be 1"]);
    }

    #[test]
    fn single_file_models_must_list_exactly_their_files() {
        let mut c = Catalog::shipped();
        let e = c.ears.as_mut().unwrap();
        let a = e.vad.clone();
        let p = &mut e.packs[0];
        p.file = None;
        p.url = None;
        p.sha256 = None;
        p.files = Some(vec![a.clone()]);
        p.size_bytes = a.size_bytes;
        let bad = validate(&c).join("\n");
        assert!(bad.contains("exactly the files"), "{bad}");
    }
}
