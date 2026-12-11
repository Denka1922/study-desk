//! Power levels: how much memory, how many processor cores and how long a context the local AI may use.
//! Port of desktop/ai/levels.js.

use super::hardware::Hardware;
use serde::Serialize;

pub const GIB: f64 = 1_073_741_824.0;
pub const LEVEL_ORDER: [&str; 5] = ["light", "medium", "high", "xhigh", "max"];

struct Level {
    ram: f64,
    cores: f64,
    ctx: u32,
}

fn level(name: &str) -> Option<Level> {
    Some(match name {
        "light" => Level { ram: 0.25, cores: 0.25, ctx: 4096 },
        "medium" => Level { ram: 0.40, cores: 0.50, ctx: 8192 },
        "high" => Level { ram: 0.55, cores: 0.65, ctx: 12288 },
        "xhigh" => Level { ram: 0.70, cores: 0.80, ctx: 16384 },
        "max" => Level { ram: 0.85, cores: 1.00, ctx: 32768 },
        _ => return None,
    })
}

pub fn is_level(name: &str) -> bool {
    LEVEL_ORDER.contains(&name)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    pub ram_bytes: u64,
    pub threads: usize,
    pub ctx: u32,
    pub max_answer_tokens: u32,
}

/// `ram_bytes` is the most memory the AI may use: the level's share of total memory, and never more than what is
/// free minus a reserve for Windows/macOS and the other programs (the larger of 2 GB and 15% of total). macOS reports
/// cached memory as used, so on a Mac the free reading is ignored.
pub fn budget_for(level_name: &str, hw: &Hardware) -> Option<Budget> {
    let l = level(level_name)?;
    let total = hw.total_ram_bytes as f64;
    let mut ram = total * l.ram;
    if hw.platform != "darwin" {
        ram = ram.min(hw.free_ram_bytes as f64 - (2.0 * GIB).max(0.15 * total));
    }
    Some(Budget {
        ram_bytes: ram.max(0.0).floor() as u64,
        threads: ((hw.cores as f64 * l.cores).floor() as usize).max(1),
        ctx: l.ctx,
        max_answer_tokens: 4096.min(l.ctx / 4),
    })
}

#[cfg(test)]
mod tests {
    use super::super::hardware::test_hardware;
    use super::*;

    #[test]
    fn budget_is_the_levels_share_of_memory_limited_by_free_memory() {
        let hw = test_hardware("win32", "x64", 16.0, 12.0, false);
        let b = budget_for("medium", &hw).unwrap();
        assert_eq!(b.ram_bytes, (16.0 * GIB * 0.40) as u64);
        assert_eq!((b.threads, b.ctx, b.max_answer_tokens), (4, 8192, 2048));
        // little free memory: free minus the 2.4 GB reserve (15% of 16 GB) is what remains
        let tight = test_hardware("win32", "x64", 16.0, 4.0, false);
        assert_eq!(budget_for("max", &tight).unwrap().ram_bytes, (4.0 * GIB - 0.15 * 16.0 * GIB) as u64);
        // nothing left: zero, never negative
        assert_eq!(budget_for("light", &test_hardware("win32", "x64", 8.0, 1.0, false)).unwrap().ram_bytes, 0);
    }

    #[test]
    fn a_mac_ignores_the_free_reading() {
        let hw = test_hardware("darwin", "arm64", 16.0, 0.5, false);
        assert_eq!(budget_for("high", &hw).unwrap().ram_bytes, (16.0 * GIB * 0.55) as u64);
    }

    #[test]
    fn unknown_levels_are_refused_and_answers_are_capped() {
        let hw = test_hardware("win32", "x64", 32.0, 30.0, false);
        assert!(budget_for("turbo", &hw).is_none());
        assert_eq!(budget_for("max", &hw).unwrap().max_answer_tokens, 4096);
        assert_eq!(budget_for("light", &hw).unwrap().threads, 2);
    }
}
