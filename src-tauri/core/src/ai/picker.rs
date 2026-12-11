//! Chooses which downloadable model suits this device, power level and tutor language. Port of desktop/ai/picker.js.

use super::catalog::Model;
use super::hardware::{engine_asset_for, Hardware};
use super::levels::{budget_for, Budget, GIB, LEVEL_ORDER};

pub const OVERHEAD_BYTES: u64 = 600_000_000; // engine buffers and the program around the model

pub fn language_fit(model: &Model, language: Option<&str>) -> &'static str {
    let l = language.unwrap_or("English").to_lowercase();
    let has = |a: &[String]| a.iter().any(|x| x.to_lowercase() == l);
    if has(&model.languages.strong) {
        "strong"
    } else if has(&model.languages.fair) {
        "fair"
    } else {
        "weak"
    }
}

/// Model file + memory for the conversation (kvBytesPerToken is a deliberately generous estimate) + overhead.
pub fn estimate_need_bytes(model: &Model, ctx: u32) -> u64 {
    model.size_bytes + model.kv_bytes_per_token * ctx as u64 + OVERHEAD_BYTES
}

fn gb(n: u64) -> String {
    format!("{:.1} GB", n as f64 / GIB)
}

pub fn fits(m: &Model, hw: &Hardware, b: &Budget) -> bool {
    m.enabled && hw.total_ram_bytes >= m.min_ram_bytes && estimate_need_bytes(m, b.ctx) <= b.ram_bytes
}

fn pick<'a>(models: &'a [Model], hw: &Hardware, budget: &Budget, language: Option<&str>) -> Option<&'a Model> {
    let ok: Vec<&Model> = models.iter().filter(|m| fits(m, hw, budget)).collect();
    let best = ok.iter().map(|m| m.tier).max()?;
    let strong = |m: &Model| language_fit(m, language) == "strong";
    let mut tops: Vec<&Model> = ok.iter().copied().filter(|m| m.tier == best).collect();
    tops.sort_by(|a, b| strong(b).cmp(&strong(a)).then(a.size_bytes.cmp(&b.size_bytes)));
    let top = tops[0];
    if strong(top) {
        return Some(top);
    }
    let mut near: Vec<&Model> = ok.iter().copied().filter(|m| m.tier + 1 >= best && strong(m)).collect();
    near.sort_by(|a, b| b.tier.cmp(&a.tier).then(a.size_bytes.cmp(&b.size_bytes)));
    Some(near.first().copied().unwrap_or(top))
}

#[derive(Debug)]
pub enum Recommendation<'a> {
    Ok { model: &'a Model, engine_asset: &'static str, budget: Budget, language_fit: &'static str, reasons: Vec<String>, upgrade: Option<&'a Model> },
    No { reason: String, suggest: &'static str, raise_to: Option<&'static str> },
}

pub fn recommend<'a>(hw: &Hardware, level: &str, language: Option<&str>, models: &'a [Model]) -> Recommendation<'a> {
    let Some(engine_asset) = engine_asset_for(hw) else {
        return Recommendation::No { reason: "Local AI works on Windows and Mac computers only. Use your own API key instead.".into(), suggest: "api", raise_to: None };
    };
    let Some(budget) = budget_for(level, hw) else {
        return Recommendation::No { reason: "Unknown power level.".into(), suggest: "cli", raise_to: None };
    };
    let Some(model) = pick(models, hw, &budget, language) else {
        let idx = LEVEL_ORDER.iter().position(|l| *l == level).unwrap_or(0);
        let raise_to = LEVEL_ORDER[idx + 1..].iter().copied().find(|l| budget_for(l, hw).is_some_and(|b| pick(models, hw, &b, language).is_some()));
        let reason = match raise_to {
            Some(r) => format!("The {level} power level leaves too little memory for an AI model on this device. Choose {r} or a higher level, or use a command-line AI tool."),
            None => format!("This device has too little free memory ({} in total) to run an AI model well. Use a command-line AI tool or your own API key instead.", gb(hw.total_ram_bytes)),
        };
        return Recommendation::No { reason, suggest: "cli", raise_to };
    };
    let fit = language_fit(model, language);
    let mut reasons = vec![format!("Uses about {} of your {} memory at the {} level.", gb(estimate_need_bytes(model, budget.ctx)), gb(hw.total_ram_bytes), level)];
    if fit != "strong" {
        let lang = language.unwrap_or("English");
        let how = if fit == "fair" { "only fair" } else { "weak" };
        reasons.push(format!("{} is {} in {}, so explanations may be less clear. Switch the tutor language to English or pick another model.", model.name, how, lang));
    }
    let upgrade = LEVEL_ORDER.iter().position(|l| *l == level).and_then(|i| LEVEL_ORDER.get(i + 1)).and_then(|next| {
        let nb = budget_for(next, hw)?;
        let mut better: Vec<&Model> = models.iter().filter(|m| m.tier > model.tier && fits(m, hw, &nb)).collect();
        better.sort_by(|a, b| a.tier.cmp(&b.tier).then(a.size_bytes.cmp(&b.size_bytes)));
        better.first().copied()
    });
    Recommendation::Ok { model, engine_asset, budget, language_fit: fit, reasons, upgrade }
}

#[cfg(test)]
mod tests {
    use super::super::catalog::Catalog;
    use super::super::hardware::test_hardware;
    use super::*;

    fn models() -> Vec<Model> {
        Catalog::shipped().models
    }

    #[test]
    fn linux_gets_no_local_ai() {
        let m = models();
        let r = recommend(&test_hardware("linux", "x64", 32.0, 20.0, false), "medium", Some("English"), &m);
        assert!(matches!(r, Recommendation::No { suggest: "api", .. }));
    }

    #[test]
    fn a_big_machine_gets_a_model_that_fits_and_a_reason() {
        let m = models();
        let hw = test_hardware("win32", "x64", 32.0, 28.0, true);
        match recommend(&hw, "high", Some("English"), &m) {
            Recommendation::Ok { model, budget, reasons, .. } => {
                assert!(fits(model, &hw, &budget));
                assert!(reasons[0].starts_with("Uses about "));
                // the best tier that fits is chosen
                let best = m.iter().filter(|x| fits(x, &hw, &budget)).map(|x| x.tier).max().unwrap();
                assert_eq!(model.tier, best);
            }
            other => panic!("expected a model, got {other:?}"),
        }
    }

    #[test]
    fn a_weak_language_is_called_out_or_a_near_tier_strong_model_is_preferred() {
        let m = models();
        let hw = test_hardware("win32", "x64", 32.0, 28.0, true);
        if let Recommendation::Ok { model, language_fit: fit, reasons, .. } = recommend(&hw, "high", Some("Turkish"), &m) {
            if fit != "strong" {
                assert!(reasons.iter().any(|r| r.contains("Switch the tutor language")));
            } else {
                assert_eq!(language_fit(model, Some("Turkish")), "strong");
            }
        } else {
            panic!("a 32 GB PC must get a model");
        }
    }

    #[test]
    fn too_little_memory_suggests_a_higher_level_or_a_cli_tool() {
        let m = models();
        // light leaves too little for any model, but max does
        let hw = test_hardware("win32", "x64", 8.0, 6.5, false);
        let light = recommend(&hw, "light", Some("English"), &m);
        match light {
            Recommendation::No { suggest, raise_to, reason } => {
                assert_eq!(suggest, "cli");
                if let Some(r) = raise_to {
                    assert!(reason.contains(r));
                }
            }
            Recommendation::Ok { .. } => {}
        }
        let tiny = recommend(&test_hardware("win32", "x64", 2.0, 1.0, false), "max", Some("English"), &m);
        match tiny {
            Recommendation::No { raise_to, reason, .. } => {
                assert!(raise_to.is_none());
                assert!(reason.contains("too little free memory (2.0 GB in total)"));
            }
            other => panic!("expected no model, got {other:?}"),
        }
    }

    #[test]
    fn list_only_and_disabled_models_never_fit() {
        let mut m = models();
        for x in m.iter_mut() {
            x.enabled = false;
        }
        let hw = test_hardware("win32", "x64", 64.0, 60.0, true);
        assert!(matches!(recommend(&hw, "max", Some("English"), &m), Recommendation::No { .. }));
    }

    #[test]
    fn language_matching_ignores_case() {
        let m = &models()[0];
        assert_eq!(language_fit(m, Some("english")), "strong");
        assert_eq!(language_fit(m, None), "strong");
        assert_eq!(language_fit(m, Some("Klingon")), "weak");
    }
}
