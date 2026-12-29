//! Look and planner preferences. Same field names and the same checks as `prefsClean` / `applyLook` in app/index.html,
//! so a phone or computer that already saved settings under `sd-prefs-v1` keeps them.

use crate::color::{blend, lum};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PREF_KEY: &str = "sd-prefs-v1";
pub const THEME_KEY: &str = "sd-theme";
pub const LANG_KEY: &str = "study-desk-lang-v1";

pub const COLORS: [&str; 8] = ["#2540D9", "#0CA5B0", "#0B8F63", "#F5A623", "#E8590C", "#D6336C", "#7048E8", "#5F6B85"];
pub const SIZES: [u32; 4] = [90, 100, 112, 125];
pub const LEADS: [u32; 5] = [0, 1, 2, 3, 7];
pub const CLASS_LEADS: [u32; 5] = [0, 5, 10, 15, 30];
pub const GRADS: [(&str, [&str; 2]); 6] = [
    ("ocean", ["#2540D9", "#16B8F3"]),
    ("sunset", ["#FF7A18", "#E5266E"]),
    ("forest", ["#0B8F63", "#B5D334"]),
    ("lavender", ["#7048E8", "#E599F7"]),
    ("rose", ["#D6336C", "#FFA94D"]),
    ("aurora", ["#0CA5B0", "#7048E8"]),
];

fn grad(name: &str) -> Option<[&'static str; 2]> {
    GRADS.iter().find(|g| g.0 == name).map(|g| g.1)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    pub glass: bool,
    pub bg: String,
    pub color: String,
    pub g: String,
    pub c1: String,
    pub c2: String,
    pub angle: u32,
    pub strength: u32,
    pub range: u32,
    #[serde(rename = "nOn")]
    pub n_on: bool,
    #[serde(rename = "nLead")]
    pub n_lead: u32,
    #[serde(rename = "nTime")]
    pub n_time: String,
    pub accent: String,
    pub size: u32,
    pub round: String,
    pub motion: bool,
    /// the pass mark in percent
    pub pass: u32,
    /// minutes before a lesson to remind, 0 for never
    #[serde(rename = "nClass")]
    pub n_class: u32,
    /// focus timer: minutes of work and of break
    pub focus: u32,
    pub rest: u32,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            glass: true,
            bg: "default".into(),
            color: "#2540D9".into(),
            g: "ocean".into(),
            c1: "#2540D9".into(),
            c2: "#F5A623".into(),
            angle: 135,
            strength: 40,
            range: 14,
            n_on: false,
            n_lead: 1,
            n_time: "09:00".into(),
            accent: String::new(),
            size: 100,
            round: "normal".into(),
            motion: true,
            pass: 50,
            n_class: 10,
            focus: 25,
            rest: 5,
        }
    }
}

pub fn hex_ok(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn time_ok(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5 && b[2] == b':' && [0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit())
}

/// A JSON number rounded like JS Math.round and kept only inside `lo..=hi`.
fn int(v: Option<&Value>, lo: i64, hi: i64, fallback: u32) -> u32 {
    match v.and_then(Value::as_f64) {
        Some(n) if n.is_finite() => {
            let r = (n + 0.5).floor() as i64;
            if (lo..=hi).contains(&r) { r as u32 } else { fallback }
        }
        _ => fallback,
    }
}

impl Prefs {
    /// Takes whatever was stored (or nothing) and returns safe settings; every bad field falls back on its own.
    pub fn cleaned(raw: Option<&Value>) -> Prefs {
        let d = Prefs::default();
        let empty = Value::Null;
        let o = raw.filter(|v| v.is_object()).unwrap_or(&empty);
        let s = |k: &str| o.get(k).and_then(Value::as_str);
        let hex = |k: &str, fb: &str| match s(k) {
            Some(x) if hex_ok(x) => x.to_uppercase(),
            _ => fb.to_string(),
        };
        let size = o.get("size").and_then(Value::as_f64).map(|n| n as u32).filter(|n| SIZES.contains(n)).unwrap_or(d.size);
        let n_lead = o.get("nLead").and_then(Value::as_f64).map(|n| n as u32).filter(|n| LEADS.contains(n)).unwrap_or(d.n_lead);
        Prefs {
            glass: o.get("glass") != Some(&Value::Bool(false)),
            bg: match s("bg") { Some(x @ ("color" | "gradient")) => x.into(), _ => d.bg },
            color: hex("color", &d.color),
            c1: hex("c1", &d.c1),
            c2: hex("c2", &d.c2),
            g: match s("g") { Some(x) if x == "custom" || grad(x).is_some() => x.into(), _ => d.g },
            angle: int(o.get("angle"), 0, 360, d.angle),
            strength: int(o.get("strength"), 15, 70, d.strength),
            range: int(o.get("range"), 1, 30, d.range),
            accent: hex("accent", ""),
            size,
            round: match s("round") { Some(x @ ("sharp" | "round")) => x.into(), _ => d.round },
            motion: o.get("motion") != Some(&Value::Bool(false)),
            n_on: o.get("nOn") == Some(&Value::Bool(true)),
            n_lead,
            n_time: match s("nTime") { Some(x) if time_ok(x) => x.into(), _ => d.n_time },
            pass: int(o.get("pass"), 1, 100, d.pass),
            n_class: o.get("nClass").and_then(Value::as_f64).map(|n| n as u32).filter(|n| CLASS_LEADS.contains(n)).unwrap_or(d.n_class),
            focus: int(o.get("focus"), 1, 180, d.focus),
            rest: int(o.get("rest"), 1, 60, d.rest),
        }
    }

    /// "Reset appearance": every look setting goes back to its default; the planner and reminder settings stay.
    pub fn reset_look(&mut self) {
        let keep = self.clone();
        *self = Prefs { range: keep.range, n_on: keep.n_on, n_lead: keep.n_lead, n_time: keep.n_time, pass: keep.pass, n_class: keep.n_class, focus: keep.focus, rest: keep.rest, ..Prefs::default() };
    }

    fn stops(&self) -> Option<Vec<String>> {
        match self.bg.as_str() {
            "color" => Some(vec![self.color.clone()]),
            "gradient" => Some(if self.g == "custom" {
                vec![self.c1.clone(), self.c2.clone()]
            } else {
                grad(&self.g).unwrap_or(["#2540D9", "#16B8F3"]).iter().map(|s| s.to_string()).collect()
            }),
            _ => None,
        }
    }

    /// What `applyLook` puts on the page, as data, so it can be tested without a browser.
    pub fn look(&self, dark: bool, width: f64) -> Look {
        let bgx = self.stops().map(|stops| {
            // The colour only tints the theme's own page colour: one that fights the text is shown weaker.
            let base = if dark { "#252525" } else { "#F3F5F8" };
            let mix: Vec<String> = stops
                .iter()
                .map(|c| {
                    let l = lum(c);
                    let k = if dark { l } else { 1.0 - l };
                    let eff = (f64::from(self.strength) * (1.0 - 0.8 * k)).round().max(8.0);
                    blend(c, base, eff / 100.0)
                })
                .collect();
            let img = if self.bg == "gradient" {
                format!("linear-gradient({}deg,{},{})", self.angle, mix[0], mix.get(1).unwrap_or(&mix[0]))
            } else {
                "none".to_string()
            };
            (mix[0].clone(), img)
        });
        let accent = hex_ok(&self.accent).then(|| {
            let a = self.accent.as_str();
            let lt = if lum(a) > 0.35 { blend(a, "#252525", 0.6) } else { a.to_string() };
            let dk = if lum(a) < 0.22 { blend(a, "#FFFFFF", 0.55) } else { a.to_string() };
            let used = if dark { dk.clone() } else { lt.clone() };
            let ink = if lum(&used) > 0.4 { "#252525" } else { "#FFFFFF" }.to_string();
            let soft = format!("color-mix(in srgb,{used} 16%,var(--surface))");
            Accent { lt, dk, used, ink, soft }
        });
        // Interface size scales the page. Only a larger size on a desktop-wide window can run out of room:
        // the phone layout (style.css, up to 700 px) reflows, and a smaller size only adds room.
        let z = f64::from(self.size) / 100.0;
        let zoom = (z != 1.0 && (z < 1.0 || width <= 700.0 || width / z >= 860.0)).then_some(z);
        Look {
            glass: self.glass,
            bgx,
            accent,
            zoom,
            round: match self.round.as_str() { "sharp" => Some("sharp"), "round" => Some("round"), _ => None },
            motion_off: !self.motion,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Accent {
    pub lt: String,
    pub dk: String,
    pub used: String,
    pub ink: String,
    pub soft: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub glass: bool,
    /// (`--bgx-col`, `--bgx-img`); `None` removes the page tint.
    pub bgx: Option<(String, String)>,
    pub accent: Option<Accent>,
    pub zoom: Option<f64>,
    pub round: Option<&'static str>,
    pub motion_off: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::contrast;
    use serde_json::json;

    #[test]
    fn nothing_stored_gives_the_defaults() {
        assert_eq!(Prefs::cleaned(None), Prefs::default());
        assert_eq!(Prefs::cleaned(Some(&json!([1, 2]))), Prefs::default());
        assert_eq!(Prefs::cleaned(Some(&json!("x"))), Prefs::default());
    }

    #[test]
    fn each_bad_field_falls_back_on_its_own() {
        let p = Prefs::cleaned(Some(&json!({
            "glass": false, "bg": "wallpaper", "color": "#abcdef", "c1": "red", "g": "nope",
            "angle": 999, "strength": 10, "range": 7.4, "accent": "#0b8f63",
            "size": 112, "round": "round", "motion": false,
            "nOn": "yes", "nLead": 5, "nTime": "9:00"
        })));
        assert!(!p.glass);
        assert_eq!(p.bg, "default");
        assert_eq!(p.color, "#ABCDEF");
        assert_eq!(p.c1, "#2540D9");
        assert_eq!(p.g, "ocean");
        assert_eq!(p.angle, 135);
        assert_eq!(p.strength, 40);
        assert_eq!(p.range, 7);
        assert_eq!(p.accent, "#0B8F63");
        assert_eq!(p.size, 112);
        assert_eq!(p.round, "round");
        assert!(!p.motion);
        assert!(!p.n_on);
        assert_eq!(p.n_lead, 1);
        assert_eq!(p.n_time, "09:00");
    }

    #[test]
    fn keeps_the_javascript_field_names() {
        let v = serde_json::to_value(Prefs::default()).unwrap();
        for k in ["nOn", "nLead", "nTime", "glass", "bg", "color", "g", "c1", "c2", "angle", "strength", "range", "accent", "size", "round", "motion", "pass", "nClass", "focus", "rest"] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        // what the old page saved loads back unchanged
        let saved = r##"{"glass":true,"bg":"gradient","color":"#2540D9","g":"custom","c1":"#112233","c2":"#445566","angle":90,"strength":55,"range":21,"nOn":true,"nLead":3,"nTime":"07:30","accent":"#E8590C","size":125,"round":"sharp","motion":true,"pass":50,"nClass":10,"focus":25,"rest":5}"##;
        let p = Prefs::cleaned(Some(&serde_json::from_str(saved).unwrap()));
        assert_eq!(serde_json::to_value(&p).unwrap(), serde_json::from_str::<Value>(saved).unwrap());
    }

    #[test]
    fn reset_look_keeps_planner_and_reminder_settings() {
        let mut p = Prefs { bg: "color".into(), size: 125, range: 21, n_on: true, n_lead: 3, n_time: "07:30".into(), ..Prefs::default() };
        p.reset_look();
        assert_eq!((p.bg.as_str(), p.size), ("default", 100));
        assert_eq!((p.range, p.n_on, p.n_lead, p.n_time.as_str()), (21, true, 3, "07:30"));
    }

    #[test]
    fn default_look_changes_nothing() {
        let l = Prefs::default().look(false, 1400.0);
        assert!(l.glass && l.bgx.is_none() && l.accent.is_none() && l.zoom.is_none() && l.round.is_none() && !l.motion_off);
    }

    #[test]
    fn background_tint_keeps_the_tone_of_the_theme() {
        for (dark, base, ink) in [(false, "#F3F5F8", "#252525"), (true, "#252525", "#EDEDED")] {
            for c in COLORS {
                let p = Prefs { bg: "color".into(), color: c.into(), strength: 70, ..Prefs::default() };
                let (col, img) = p.look(dark, 1200.0).bgx.unwrap();
                assert_eq!(img, "none");
                assert!(contrast(&col, ink) > 4.5, "{c} on {base} (dark={dark}) gave {col}");
            }
        }
    }

    #[test]
    fn gradient_has_two_stops_and_the_angle() {
        let p = Prefs { bg: "gradient".into(), g: "sunset".into(), angle: 90, ..Prefs::default() };
        let (_, img) = p.look(false, 1200.0).bgx.unwrap();
        assert!(img.starts_with("linear-gradient(90deg,#") && img.matches('#').count() == 2, "{img}");
    }

    #[test]
    fn accent_has_a_readable_variant_per_theme() {
        let pale = Prefs { accent: "#F5A623".into(), ..Prefs::default() };
        let a = pale.look(false, 1200.0).accent.unwrap();
        assert_ne!(a.lt, "#F5A623"); // too light for white surfaces, so it is darkened
        assert_eq!(a.used, a.lt);
        let deep = Prefs { accent: "#2540D9".into(), ..Prefs::default() };
        let a = deep.look(true, 1200.0).accent.unwrap();
        assert_ne!(a.dk, "#2540D9"); // too dark for dark surfaces, so it is lightened
        assert_eq!(a.used, a.dk);
        assert!(a.soft.contains("var(--surface)"));
    }

    #[test]
    fn interface_size_applies_on_the_phone_and_where_the_desktop_has_room() {
        let p = Prefs { size: 125, ..Prefs::default() };
        assert_eq!(p.look(false, 1400.0).zoom, Some(1.25));
        assert_eq!(p.look(false, 900.0).zoom, None); // 900 / 1.25 = 720, below the desktop layout
        assert_eq!(p.look(false, 390.0).zoom, Some(1.25)); // a phone
        assert_eq!(Prefs { size: 90, ..Prefs::default() }.look(false, 800.0).zoom, Some(0.9));
    }
}
