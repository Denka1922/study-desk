//! Reads what the device has, and says which engine build fits it. Port of desktop/ai/hardware.js.
//! Platform and architecture use the same words as the page already knows: win32, darwin, linux; x64, arm64.

use crate::settings::meters::run;
use serde::Serialize;
use sysinfo::System;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gpu {
    pub present: bool,
    pub vendor: String,
    pub name: String,
}

impl Gpu {
    pub fn none() -> Gpu {
        Gpu { present: false, vendor: "unknown".into(), name: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub platform: String,
    pub arch: String,
    pub total_ram_bytes: u64,
    pub free_ram_bytes: u64,
    pub cores: usize,
    pub gpu: Gpu,
    pub apple_silicon: bool,
}

fn vendor_of(id: &str) -> &'static str {
    match id {
        "10de" => "nvidia",
        "1002" | "1022" => "amd",
        "8086" => "intel",
        "106b" => "apple",
        _ => "unknown",
    }
}

/// One line per video controller: `PNPDeviceID|Name`. A discrete card (Nvidia, AMD) beats Intel integrated graphics.
pub fn parse_video_controllers(text: &str) -> Gpu {
    let mut best: Option<(u8, Gpu)> = None;
    for line in text.lines() {
        let Some((pnp, name)) = line.split_once('|') else { continue };
        let lower = pnp.to_ascii_lowercase();
        let vendor = lower.find("ven_").and_then(|i| lower.get(i + 4..i + 8)).map(vendor_of).unwrap_or("unknown");
        let rank = u8::from(vendor == "nvidia" || vendor == "amd");
        let gpu = Gpu { present: true, vendor: vendor.into(), name: name.trim().into() };
        if best.as_ref().is_none_or(|(r, _)| rank > *r) {
            best = Some((rank, gpu));
        }
    }
    best.map(|(_, g)| g).unwrap_or_else(Gpu::none)
}

fn read_gpu_default(platform: &str) -> Gpu {
    if platform == "win32" {
        let script = "Get-CimInstance Win32_VideoController | ForEach-Object { $_.PNPDeviceID + '|' + $_.Name }";
        return run("powershell", &["-NoProfile", "-NonInteractive", "-Command", script]).map(|o| parse_video_controllers(&o)).unwrap_or_else(Gpu::none);
    }
    Gpu::none()
}

pub fn platform_word() -> &'static str {
    match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    }
}

pub fn arch_word() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    }
}

pub fn read_hardware() -> Hardware {
    read_hardware_with(platform_word(), arch_word(), read_gpu_default)
}

pub fn read_hardware_with(platform: &str, arch: &str, gpu_reader: impl Fn(&str) -> Gpu) -> Hardware {
    let apple_silicon = platform == "darwin" && arch == "arm64";
    let gpu = if apple_silicon { Gpu { present: true, vendor: "apple".into(), name: "Apple GPU".into() } } else { gpu_reader(platform) };
    let (total, free, cores) = match System::new() {
        Ok(mut s) => {
            s.refresh_memory();
            (s.total_memory(), s.available_memory(), s.cpus().len())
        }
        Err(_) => (0, 0, 0),
    };
    let cores = if cores == 0 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) } else { cores };
    Hardware { platform: platform.into(), arch: arch.into(), total_ram_bytes: total, free_ram_bytes: free, cores: cores.max(1), gpu, apple_silicon }
}

/// Local AI exists only for Windows (x64) and Mac.
pub fn engine_asset_for(hw: &Hardware) -> Option<&'static str> {
    match hw.platform.as_str() {
        "win32" if hw.arch == "x64" => Some(if hw.gpu.present { "win-x64-vulkan" } else { "win-x64-cpu" }),
        "darwin" => Some(if hw.apple_silicon || hw.arch == "arm64" { "mac-arm64" } else { "mac-x64" }),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) fn test_hardware(platform: &str, arch: &str, total_gb: f64, free_gb: f64, gpu: bool) -> Hardware {
    let gib = 1024.0 * 1024.0 * 1024.0;
    Hardware {
        platform: platform.into(),
        arch: arch.into(),
        total_ram_bytes: (total_gb * gib) as u64,
        free_ram_bytes: (free_gb * gib) as u64,
        cores: 8,
        gpu: if gpu { Gpu { present: true, vendor: "nvidia".into(), name: "GPU".into() } } else { Gpu::none() },
        apple_silicon: platform == "darwin" && arch == "arm64",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_build_follows_platform_and_gpu() {
        assert_eq!(engine_asset_for(&test_hardware("win32", "x64", 16.0, 8.0, true)), Some("win-x64-vulkan"));
        assert_eq!(engine_asset_for(&test_hardware("win32", "x64", 16.0, 8.0, false)), Some("win-x64-cpu"));
        assert_eq!(engine_asset_for(&test_hardware("win32", "arm64", 16.0, 8.0, false)), None);
        assert_eq!(engine_asset_for(&test_hardware("darwin", "arm64", 16.0, 8.0, false)), Some("mac-arm64"));
        assert_eq!(engine_asset_for(&test_hardware("darwin", "x64", 16.0, 8.0, false)), Some("mac-x64"));
        assert_eq!(engine_asset_for(&test_hardware("linux", "x64", 16.0, 8.0, false)), None);
    }

    #[test]
    fn a_discrete_card_beats_integrated_graphics() {
        let g = parse_video_controllers("PCI\\VEN_8086&DEV_9A49\\3&11583659|Intel(R) Iris(R) Xe Graphics\nPCI\\VEN_10DE&DEV_2560\\4&1|NVIDIA GeForce RTX 3060\n");
        assert_eq!((g.vendor.as_str(), g.name.as_str()), ("nvidia", "NVIDIA GeForce RTX 3060"));
        let only_intel = parse_video_controllers("PCI\\VEN_8086&DEV_9A49|Intel UHD\n");
        assert_eq!(only_intel.vendor, "intel");
        assert!(only_intel.present);
        assert!(!parse_video_controllers("junk\n\n").present);
    }

    #[test]
    fn apple_silicon_always_has_a_gpu() {
        let hw = read_hardware_with("darwin", "arm64", |_| Gpu::none());
        assert!(hw.gpu.present && hw.apple_silicon && hw.gpu.vendor == "apple");
        assert!(hw.cores >= 1);
    }
}
