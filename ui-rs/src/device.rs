//! What the computer program tells Settings (disk use, live meters, folders), as plain data with its own formatting.
//! Nothing here touches the browser, so it is tested natively. The calls themselves are in `bridge.rs`.

use serde::Deserialize;

const GB: f64 = 1_073_741_824.0;
pub const GROUPS: [&str; 4] = ["ai", "voice", "listen", "cache"];

/// "1.5 GB", "320 MB", "12 KB": the same rounding the classic page uses.
pub fn size(n: f64) -> String {
    let n = if n.is_finite() && n > 0.0 { n } else { 0.0 };
    if n >= GB {
        let g = (n / GB * 10.0).round() / 10.0;
        return if g.fract() == 0.0 { format!("{g:.0} GB") } else { format!("{g:.1} GB") };
    }
    if n >= 1_048_576.0 {
        return format!("{:.0} MB", (n / 1_048_576.0).round());
    }
    format!("{:.0} KB", (n / 1024.0).round().max(1.0))
}

pub fn platform_name(p: &str) -> String {
    match p {
        "win32" => "Windows".into(),
        "darwin" => "Mac".into(),
        "linux" => "Linux".into(),
        other => other.into(),
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    pub id: String,
    pub group: String,
    pub title: String,
    pub bytes: f64,
    pub removable: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub items: Vec<Item>,
    pub used_bytes: f64,
    pub free_bytes: Option<f64>,
}

impl Usage {
    pub fn group_bytes(&self, g: &str) -> f64 {
        self.items.iter().filter(|i| i.group == g).map(|i| i.bytes).sum()
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Folder {
    pub id: String,
    pub path: String,
    pub bytes: f64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Info {
    pub version: String,
    pub platform: String,
    pub arch: String,
    pub total_ram_bytes: f64,
    pub cores: u32,
    pub gpu_name: String,
    pub folders: Vec<Folder>,
}

impl Info {
    /// "Windows · x64 · 16 GB RAM · 8 CPU · NVIDIA ..."
    pub fn system_line(&self) -> String {
        [platform_name(&self.platform), self.arch.clone(), format!("{} RAM", size(self.total_ram_bytes)), format!("{} CPU", self.cores), self.gpu_name.clone()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Ram {
    pub total_bytes: f64,
    pub used_bytes: f64,
    pub pct: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Cpu {
    pub pct: Option<u32>,
    pub cores: u32,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Gpu {
    pub available: bool,
    pub reason: String,
    pub name: String,
    pub pct: Option<u32>,
    pub vram_used_bytes: Option<f64>,
    pub vram_total_bytes: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct App {
    pub ram_bytes: f64,
    pub cpu_pct: u32,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Meters {
    pub ram: Ram,
    pub cpu: Cpu,
    pub gpu: Gpu,
    pub app: App,
}

/// The download limit the user typed, in GB. `Ok(None)` clears it; anything that is not a plain positive number is refused.
#[derive(Debug, PartialEq, Eq)]
pub struct BadLimit;

pub fn parse_limit(raw: &str) -> Result<Option<f64>, BadLimit> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let plain = raw.split_once([',', '.']).map_or((raw, ""), |(a, b)| (a, b));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if plain.0.is_empty() || !digits(plain.0) || !digits(plain.1) || raw.matches([',', '.']).count() > 1 {
        return Err(BadLimit);
    }
    let n: f64 = raw.replace(',', ".").parse().map_err(|_| BadLimit)?;
    if n > 0.0 && n <= 100_000.0 { Ok(Some(n)) } else { Err(BadLimit) }
}

/// True when a download of `add` bytes would take Study Desk past the limit (0 = no limit).
pub fn over_limit(limit_gb: f64, used: f64, add: f64) -> bool {
    limit_gb > 0.0 && add > 0.0 && used + add > limit_gb * GB
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_round_like_the_classic_page() {
        assert_eq!(size(0.0), "1 KB");
        assert_eq!(size(2048.0), "2 KB");
        assert_eq!(size(5.0 * 1_048_576.0), "5 MB");
        assert_eq!(size(GB), "1 GB");
        assert_eq!(size(1.5 * GB), "1.5 GB");
        assert_eq!(size(1.54 * GB), "1.5 GB");
        assert_eq!(size(f64::NAN), "1 KB");
    }

    #[test]
    fn limit_accepts_plain_numbers_only() {
        assert_eq!(parse_limit(""), Ok(None));
        assert_eq!(parse_limit(" 20 "), Ok(Some(20.0)));
        assert_eq!(parse_limit("2,5"), Ok(Some(2.5)));
        for bad in ["0", "-3", "abc", "1.2.3", "1e3", ".5", "100001", "2 GB"] {
            assert_eq!(parse_limit(bad), Err(BadLimit), "{bad}");
        }
    }

    #[test]
    fn a_download_is_blocked_only_past_the_limit() {
        assert!(!over_limit(0.0, 1e12, 1e12));
        assert!(!over_limit(10.0, 5.0 * GB, 5.0 * GB));
        assert!(over_limit(10.0, 5.0 * GB, 5.0 * GB + 1.0));
        assert!(!over_limit(10.0, 20.0 * GB, 0.0));
    }

    #[test]
    fn what_the_program_sends_is_read_even_when_fields_are_missing() {
        let u: Usage = serde_json::from_str(r#"{"items":[{"id":"ai-engine","group":"ai","title":"AI engine","bytes":1048576,"removable":true},{"id":"voice-engine","group":"voice","title":"v","bytes":10,"removable":false}],"usedBytes":1048586,"freeBytes":null,"diskBytes":9}"#).unwrap();
        assert_eq!((u.items.len(), u.free_bytes, u.group_bytes("ai")), (2, None, 1_048_576.0));
        let m: Meters = serde_json::from_str(r#"{"ram":{"totalBytes":8,"usedBytes":4,"pct":50},"cpu":{"pct":null,"cores":4},"gpu":{"available":false,"reason":"mac","name":"","pct":null},"app":{"ramBytes":2048,"cpuPct":3}}"#).unwrap();
        assert_eq!((m.ram.pct, m.cpu.pct, m.gpu.available, m.app.cpu_pct), (Some(50), None, false, 3));
        let i: Info = serde_json::from_str(r#"{"version":"1.2.1","platform":"win32","arch":"x64","totalRamBytes":17179869184,"cores":8,"gpuName":"","folders":[]}"#).unwrap();
        assert_eq!(i.system_line(), "Windows · x64 · 16 GB RAM · 8 CPU");
    }
}
