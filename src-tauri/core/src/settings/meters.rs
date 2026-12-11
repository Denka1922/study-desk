//! Live RAM, CPU and graphics readings for the Settings page. Reads only; nothing is stored or sent anywhere.
//! Port of desktop/settings/meters.js. The shape returned is exactly what the page already reads.

use serde_json::{json, Value};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{get_current_pid, Pid, ProcessesToUpdate, System};

const MB: u64 = 1_048_576;
const GPU_MIN_GAP: Duration = Duration::from_secs(2);
const RUN_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuReading {
    pub pct: u32,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gpu {
    Reading(GpuReading),
    /// "mac" or "unreadable"
    Unavailable(&'static str),
}

fn digits(s: &str) -> Option<u64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

/// nvidia-smi --query-gpu=utilization.gpu,memory.used,memory.total --format=csv,noheader,nounits
/// One line per GPU: `37, 1024, 8192`. The busiest GPU wins.
pub fn parse_nvidia_smi(text: &str) -> Option<GpuReading> {
    let mut best: Option<GpuReading> = None;
    for line in text.lines() {
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        if parts.len() != 3 || parts[0].len() > 3 {
            continue;
        }
        let (Some(pct), Some(used), Some(total)) = (digits(parts[0]), digits(parts[1]), digits(parts[2])) else { continue };
        if pct > 100 {
            continue;
        }
        let r = GpuReading { pct: pct as u32, vram_used: Some(used * MB), vram_total: Some(total * MB) };
        if best.is_none_or(|b| r.pct > b.pct) {
            best = Some(r);
        }
    }
    best
}

/// Windows "GPU Engine" counters, one `instance|percent` line each. Task Manager shows the busiest engine type.
pub fn parse_gpu_engines(text: &str) -> Option<GpuReading> {
    let mut sums: Vec<(String, f64)> = Vec::new();
    for line in text.lines().map(str::trim) {
        let Some((_, after)) = line.match_indices("engtype_").map(|(i, m)| (i, &line[i + m.len()..])).find(|(_, a)| engine_tail(a).is_some()) else { continue };
        let Some((kind, num)) = engine_tail(after) else { continue };
        match sums.iter_mut().find(|(k, _)| k == kind) {
            Some((_, s)) => *s += num,
            None => sums.push((kind.to_string(), num)),
        }
    }
    let max = sums.iter().map(|(_, v)| *v).fold(f64::NEG_INFINITY, f64::max);
    if sums.is_empty() {
        return None;
    }
    Some(GpuReading { pct: max.round().clamp(0.0, 100.0) as u32, vram_used: None, vram_total: None })
}

// "3D|12.5" -> ("3D", 12.5); the whole rest of the line must be that
fn engine_tail(s: &str) -> Option<(&str, f64)> {
    let (kind, num) = s.split_once('|')?;
    let ok_kind = !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_alphanumeric());
    let ok_num = !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    (ok_kind && ok_num).then(|| num.parse::<f64>().ok().map(|n| (kind, n)))?
}

/// Run a command with a time limit and a size limit on its output. None on any failure.
pub(crate) fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let mut c = Command::new(cmd);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = c.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = (&mut out).take(1 << 20).read_to_string(&mut buf);
        let _ = tx.send(buf);
    });
    match rx.recv_timeout(RUN_TIMEOUT) {
        Ok(text) => {
            let ok = child.wait().map(|s| s.success()).unwrap_or(false);
            ok.then_some(text)
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    }
}

const PS_COUNTERS: &str = "(Get-Counter '\\GPU Engine(*)\\Utilization Percentage' -ErrorAction Stop).CounterSamples | ForEach-Object { $_.InstanceName + '|' + $_.CookedValue }";

pub fn read_gpu_default() -> Gpu {
    if cfg!(target_os = "macos") {
        return Gpu::Unavailable("mac");
    }
    if let Some(r) = run("nvidia-smi", &["--query-gpu=utilization.gpu,memory.used,memory.total", "--format=csv,noheader,nounits"]).and_then(|t| parse_nvidia_smi(&t)) {
        return Gpu::Reading(r);
    }
    if cfg!(windows) {
        if let Some(r) = run("powershell", &["-NoProfile", "-NonInteractive", "-Command", PS_COUNTERS]).and_then(|t| parse_gpu_engines(&t)) {
            return Gpu::Reading(r);
        }
    }
    Gpu::Unavailable("unreadable")
}

struct GpuCache {
    at: Option<Instant>,
    last: Gpu,
}

pub struct Meters {
    sys: Mutex<Option<System>>,
    gpu: Mutex<GpuCache>,
    read_gpu: Box<dyn Fn() -> Gpu + Send + Sync>,
    gpu_name: Box<dyn Fn() -> String + Send + Sync>,
}

impl Meters {
    pub fn new(gpu_name: impl Fn() -> String + Send + Sync + 'static) -> Self {
        Self::with_gpu_reader(read_gpu_default, gpu_name)
    }

    pub fn with_gpu_reader(read_gpu: impl Fn() -> Gpu + Send + Sync + 'static, gpu_name: impl Fn() -> String + Send + Sync + 'static) -> Self {
        // On a system sysinfo cannot read, the meters show zeros instead of stopping the Settings page.
        let sys = System::new().ok().map(|mut s| {
            s.refresh_cpu_usage(); // CPU percent is the change between two readings, so take the first now
            s
        });
        Meters { sys: Mutex::new(sys), gpu: Mutex::new(GpuCache { at: None, last: Gpu::Unavailable("unreadable") }), read_gpu: Box::new(read_gpu), gpu_name: Box::new(gpu_name) }
    }

    fn gpu(&self) -> Gpu {
        let mut c = self.gpu.lock().unwrap_or_else(|e| e.into_inner());
        if c.at.is_some_and(|t| t.elapsed() < GPU_MIN_GAP) {
            return c.last.clone();
        }
        c.at = Some(Instant::now());
        c.last = (self.read_gpu)();
        c.last.clone()
    }

    /// This program plus everything it started (the web view runs in child processes).
    fn app_usage(sys: &mut System) -> (u64, f64) {
        sys.refresh_processes(ProcessesToUpdate::All, true);
        let Ok(me) = get_current_pid() else { return (0, 0.0) };
        let mut family: Vec<Pid> = vec![me];
        loop {
            let before = family.len();
            for (pid, p) in sys.processes() {
                if !family.contains(pid) && p.parent().is_some_and(|pp| family.contains(&pp)) {
                    family.push(*pid);
                }
            }
            if family.len() == before {
                break;
            }
        }
        let (mut ram, mut cpu) = (0u64, 0f64);
        for pid in &family {
            if let Some(p) = sys.process(*pid) {
                ram += p.memory();
                cpu += p.cpu_usage() as f64;
            }
        }
        (ram, cpu)
    }

    pub fn read(&self) -> Value {
        let gpu = self.gpu(); // may take a few seconds on a slow machine; do it before locking the system reader
        let name = (self.gpu_name)();
        let mut guard = self.sys.lock().unwrap_or_else(|e| e.into_inner());
        let (total, used, cores, cpu_pct, app_ram, app_cpu) = match guard.as_mut() {
            Some(sys) => {
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                let total = sys.total_memory();
                let (app_ram, app_cpu) = Self::app_usage(sys);
                (total, sys.used_memory().min(total), sys.cpus().len().max(1), sys.global_cpu_usage().round().clamp(0.0, 100.0) as u64, app_ram, app_cpu)
            }
            None => (0, 0, 1, 0, 0, 0.0),
        };
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        let gpu_json = match gpu {
            Gpu::Reading(r) => json!({ "available": true, "name": name, "pct": r.pct, "vramUsedBytes": r.vram_used, "vramTotalBytes": r.vram_total }),
            Gpu::Unavailable(why) => json!({ "available": false, "reason": why, "name": name, "pct": null, "vramUsedBytes": null, "vramTotalBytes": null }),
        };
        json!({
            "at": at,
            "ram": { "totalBytes": total, "usedBytes": used, "pct": if total > 0 { ((used as f64 / total as f64) * 100.0).round() as u64 } else { 0 } },
            "cpu": { "pct": cpu_pct, "cores": cores },
            "gpu": gpu_json,
            "app": { "ramBytes": app_ram, "cpuPct": app_cpu.round() as u64 },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_smi_takes_the_busiest_gpu() {
        let r = parse_nvidia_smi("12, 500, 8192\r\n 80 , 2048 , 8192\n").unwrap();
        assert_eq!((r.pct, r.vram_used, r.vram_total), (80, Some(2048 * MB), Some(8192 * MB)));
    }

    #[test]
    fn nvidia_smi_ignores_bad_lines() {
        assert_eq!(parse_nvidia_smi(""), None);
        assert_eq!(parse_nvidia_smi("N/A, 1, 2"), None);
        assert_eq!(parse_nvidia_smi("101, 1, 2"), None);
        assert_eq!(parse_nvidia_smi("1000, 1, 2"), None);
        assert_eq!(parse_nvidia_smi("5, 1"), None);
        assert_eq!(parse_nvidia_smi("5, 1, 2, 3"), None);
        assert_eq!(parse_nvidia_smi("nvidia-smi has failed"), None);
    }

    #[test]
    fn windows_engines_sum_per_type_and_show_the_busiest() {
        let text = "pid_1_luid_0x0_phys_0_eng_0_engtype_3D|10.5\npid_2_luid_0x0_phys_0_eng_0_engtype_3D|20\npid_3_luid_0x0_phys_0_eng_1_engtype_Copy|5\n";
        assert_eq!(parse_gpu_engines(text).unwrap().pct, 31); // 30.5 rounds to 31
        let big = "a_engtype_3D|70\nb_engtype_3D|70\n";
        assert_eq!(parse_gpu_engines(big).unwrap().pct, 100); // capped
    }

    #[test]
    fn windows_engines_ignore_other_text() {
        assert_eq!(parse_gpu_engines(""), None);
        assert_eq!(parse_gpu_engines("nothing useful\nengtype_|3\nengtype_3D|abc\nengtype_3D|"), None);
    }

    #[test]
    fn meters_read_has_the_shape_the_page_expects() {
        let m = Meters::with_gpu_reader(|| Gpu::Reading(GpuReading { pct: 42, vram_used: Some(1), vram_total: Some(2) }), || "Test GPU".into());
        let v = m.read();
        assert!(v["at"].as_u64().unwrap() > 1_600_000_000_000);
        assert!(v["ram"]["totalBytes"].as_u64().unwrap() > 0);
        assert!(v["ram"]["usedBytes"].as_u64().unwrap() <= v["ram"]["totalBytes"].as_u64().unwrap());
        assert!(v["ram"]["pct"].as_u64().unwrap() <= 100);
        assert!(v["cpu"]["cores"].as_u64().unwrap() >= 1);
        assert!(v["cpu"]["pct"].as_u64().unwrap() <= 100);
        assert_eq!(v["gpu"], json!({"available": true, "name": "Test GPU", "pct": 42, "vramUsedBytes": 1, "vramTotalBytes": 2}));
        assert!(v["app"]["ramBytes"].as_u64().unwrap() > 0, "this test program is running, so it uses some RAM");
        assert!(v["app"]["cpuPct"].is_u64());
    }

    #[test]
    fn unavailable_gpu_has_a_reason_and_nulls() {
        let m = Meters::with_gpu_reader(|| Gpu::Unavailable("mac"), String::new);
        let g = &m.read()["gpu"];
        assert_eq!(*g, json!({"available": false, "reason": "mac", "name": "", "pct": null, "vramUsedBytes": null, "vramTotalBytes": null}));
    }

    #[test]
    fn gpu_is_not_read_more_often_than_every_two_seconds() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        let m = Meters::with_gpu_reader(move || { n2.fetch_add(1, Ordering::SeqCst); Gpu::Unavailable("unreadable") }, String::new);
        m.read();
        m.read();
        m.read();
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }
}
