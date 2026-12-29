//! Translations. The same 20 files in app/lang/ the old page uses are built into the program, so a fix to a translation
//! reaches both. `t` falls back on English and then on the key, like `t()` in app/index.html.

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

type Table = HashMap<String, String>;

const RAW: [(&str, &str); 20] = [
    ("en", include_str!("../../app/lang/en.json")),
    ("zh", include_str!("../../app/lang/zh.json")),
    ("hi", include_str!("../../app/lang/hi.json")),
    ("es", include_str!("../../app/lang/es.json")),
    ("ar", include_str!("../../app/lang/ar.json")),
    ("fr", include_str!("../../app/lang/fr.json")),
    ("bn", include_str!("../../app/lang/bn.json")),
    ("pt", include_str!("../../app/lang/pt.json")),
    ("id", include_str!("../../app/lang/id.json")),
    ("ur", include_str!("../../app/lang/ur.json")),
    ("ru", include_str!("../../app/lang/ru.json")),
    ("de", include_str!("../../app/lang/de.json")),
    ("ja", include_str!("../../app/lang/ja.json")),
    ("mr", include_str!("../../app/lang/mr.json")),
    ("vi", include_str!("../../app/lang/vi.json")),
    ("te", include_str!("../../app/lang/te.json")),
    ("sw", include_str!("../../app/lang/sw.json")),
    ("ha", include_str!("../../app/lang/ha.json")),
    ("tr", include_str!("../../app/lang/tr.json")),
    ("fil", include_str!("../../app/lang/fil.json")),
];

const LIST: &str = include_str!("../../app/lang/languages.json");

fn tables() -> &'static HashMap<&'static str, Table> {
    static T: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    T.get_or_init(|| RAW.iter().map(|(c, s)| (*c, serde_json::from_str(s).expect("app/lang json"))).collect())
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct LangInfo {
    pub code: String,
    pub native: String,
    #[serde(default)]
    pub name: String,
    pub dir: String,
}

pub fn languages() -> Vec<LangInfo> {
    serde_json::from_str(LIST).expect("app/lang/languages.json")
}

pub fn is_known(code: &str) -> bool {
    tables().contains_key(code)
}

/// "rtl" for Arabic and Urdu, otherwise "ltr".
pub fn dir(code: &str) -> &'static str {
    if languages().iter().any(|l| l.code == code && l.dir == "rtl") { "rtl" } else { "ltr" }
}

/// The first language the person's browser asks for that Study Desk has, else English.
pub fn pick(preferred: &[String]) -> &'static str {
    for p in preferred {
        let base = p.split('-').next().unwrap_or("").to_lowercase();
        if let Some((c, _)) = RAW.iter().find(|(c, _)| *c == base) {
            return c;
        }
    }
    "en"
}

/// Fills `{name}` holes; a hole with no value is left as it is.
pub fn fill(s: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        match tail.find('}') {
            Some(j) if !tail[..j].is_empty() && tail[..j].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') => {
                let name = &tail[..j];
                match vars.iter().find(|v| v.0 == name) {
                    Some(v) => out.push_str(v.1),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &tail[j + 1..];
            }
            _ => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

fn lookup(code: &str, key: &str) -> Option<&'static str> {
    let t = tables();
    t.get(code).and_then(|m| m.get(key)).or_else(|| t["en"].get(key)).map(String::as_str)
}

pub fn t(code: &str, key: &str, vars: &[(&str, &str)]) -> String {
    match lookup(code, key) {
        Some(s) => fill(s, vars),
        None => key.to_string(),
    }
}

/// Plural form for a whole number, for the languages the translations carry extra forms for.
pub fn plural(code: &str, n: u64) -> &'static str {
    let (m10, m100) = (n % 10, n % 100);
    match code {
        "zh" | "ja" | "id" | "vi" => "other",
        "fr" | "pt" | "hi" | "bn" | "mr" => if n <= 1 { "one" } else { "other" },
        "ru" => {
            if m10 == 1 && m100 != 11 { "one" }
            else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) { "few" }
            else { "many" }
        }
        "ar" => match n {
            0 => "zero",
            1 => "one",
            2 => "two",
            _ if (3..=10).contains(&m100) => "few",
            _ if (11..=99).contains(&m100) => "many",
            _ => "other",
        },
        _ => if n == 1 { "one" } else { "other" },
    }
}

/// `tp("rel.in", 3)` picks `rel.in.one`, `.few`, … by the language's own rule and falls back on `.other`.
pub fn tp(code: &str, base: &str, n: u64, vars: &[(&str, &str)]) -> String {
    let ns = n.to_string();
    let mut v: Vec<(&str, &str)> = vec![("n", ns.as_str())];
    v.extend_from_slice(vars);
    let key = format!("{base}.{}", plural(code, n));
    let key = if lookup(code, &key).is_some() { key } else { format!("{base}.other") };
    t(code, &key, &v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_twenty_languages_load_and_are_listed() {
        assert_eq!(tables().len(), 20);
        let list = languages();
        assert_eq!(list.len(), 20);
        for l in &list {
            assert!(is_known(&l.code), "{} has no file", l.code);
        }
        assert_eq!((dir("ar"), dir("ur"), dir("tr"), dir("xx")), ("rtl", "rtl", "ltr", "ltr"));
    }

    #[test]
    fn every_key_the_interface_uses_exists_in_english_and_turkish() {
        for k in ["nav.overview", "nav.calendar", "nav.todo", "nav.grades", "nav.settings", "theme.label", "theme.auto", "theme.light", "theme.dark",
                  "settings.title", "settings.sub", "settings.tab.look", "settings.tab.general", "ap.title", "ap.sub", "ap.glass", "ap.glassHint",
                  "ap.bg", "ap.bg.default", "ap.bg.color", "ap.bg.gradient", "ap.color", "ap.custom", "ap.angle", "ap.strength", "ap.reset", "ap.theme",
                  "ap.accent", "ap.size", "ap.round", "ap.round.sharp", "ap.round.normal", "ap.round.round", "ap.motion", "ap.motionHint",
                  "gn.title", "gn.sub", "gn.range", "gn.rangeHint", "lg.title", "lg.sub", "lg.label", "lg.machine"] {
            for c in ["en", "tr"] {
                assert!(tables()[c].contains_key(k), "{c} lacks {k}");
            }
        }
    }

    #[test]
    fn fills_holes_and_leaves_unknown_ones() {
        assert_eq!(fill("Theme: {mode}", &[("mode", "Dark")]), "Theme: Dark");
        assert_eq!(fill("{a} and {b}", &[("a", "1")]), "1 and {b}");
        assert_eq!(fill("no holes { here", &[]), "no holes { here");
        assert_eq!(fill("{}", &[]), "{}");
        assert_eq!(t("en", "theme.label", &[("mode", "Light")]), "Theme: Light");
    }

    #[test]
    fn falls_back_on_english_then_on_the_key() {
        assert_eq!(t("tr", "no.such.key", &[]), "no.such.key");
        assert_eq!(t("zz", "nav.settings", &[]), "Settings");
        assert_ne!(t("tr", "nav.settings", &[]), "Settings");
    }

    #[test]
    fn plural_rules() {
        assert_eq!((plural("en", 1), plural("en", 2), plural("en", 0)), ("one", "other", "other"));
        assert_eq!((plural("ru", 1), plural("ru", 3), plural("ru", 5), plural("ru", 11), plural("ru", 21)), ("one", "few", "many", "many", "one"));
        assert_eq!((plural("ar", 0), plural("ar", 2), plural("ar", 5), plural("ar", 20), plural("ar", 100)), ("zero", "two", "few", "many", "other"));
        assert_eq!((plural("fr", 0), plural("fr", 2), plural("ja", 1)), ("one", "other", "other"));
    }

    #[test]
    fn tp_uses_the_languages_form_and_falls_back_on_other() {
        // the settings text with a count in it comes out with the number filled in
        assert_eq!(t("en", "gn.range", &[("n", "9")]), "Days shown in “Coming up”: 9");
        assert!(!tp("en", "rel.in", 3, &[]).contains("{n}"));
        assert_eq!(tp("en", "no.such", 2, &[]), "no.such.other");
    }

    #[test]
    fn picks_the_browser_language() {
        assert_eq!(pick(&["tr-TR".into(), "en".into()]), "tr");
        assert_eq!(pick(&["xx".into(), "pt-BR".into()]), "pt");
        assert_eq!(pick(&[]), "en");
    }

    /// Every text key written in the screens or in the model's error messages exists in all 20 languages
    /// (a missing one would show as its raw name on the screen).
    #[test]
    fn every_key_the_screens_use_exists_in_every_language() {
        const PREFIXES: [&str; 26] = ["nav.", "theme.", "view.", "common.", "type.", "rel.", "due.", "ov.", "cal.", "td.", "gr.", "md.", "gn.", "lg.", "lk.", "nt.", "pf.", "fl.", "st.", "ch.", "tt.", "fc.", "sr.", "sub.", "bk.", "tray."];
        let mut keys: Vec<String> = ["type.exam", "type.assignment", "type.project", "type.other"].map(String::from).to_vec();
        for src in [include_str!("screens.rs"), include_str!("model.rs"), include_str!("extras.rs"), include_str!("backup.rs"), include_str!("reminders.rs")] {
            for lit in src.split('"').skip(1).step_by(2) {
                let plain = lit.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.');
                if plain && PREFIXES.iter().any(|p| lit.starts_with(p)) && !lit.ends_with('.') {
                    keys.push(lit.to_string());
                }
            }
        }
        assert!(keys.len() > 40, "found only {} keys", keys.len());
        for (code, _) in RAW {
            for k in &keys {
                // a counted text ("ov.coming") is stored as ".one" / ".other"
                assert!(tables()[code].contains_key(k) || tables()[code].contains_key(&format!("{k}.other")), "{code} lacks {k}");
            }
        }
    }
}
