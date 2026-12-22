//! Voice tutor rules that need no browser: the script made fit for speaking, cut into short pieces,
//! the language it is read in, the chosen voice and the "stop when quiet" rule of the open microphone.

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

const MAX: usize = 220;
const JOIN: usize = 170;
pub const SPEEDS: [(&str, &str); 4] = [("0.8", "vc.speed.slow"), ("1", "vc.speed.normal"), ("1.2", "vc.speed.fast"), ("1.4", "vc.speed.faster")];
const LANGS: [(&str, &str, &str); 9] = [("english", "en", "English"), ("turkish", "tr", "Turkish"), ("spanish", "es", "Spanish"), ("french", "fr", "French"), ("german", "de", "German"), ("portuguese", "pt", "Portuguese"), ("italian", "it", "Italian"), ("russian", "ru", "Russian"), ("arabic", "ar", "Arabic")];

fn re<'a>(cell: &'a OnceLock<Regex>, pattern: &str) -> &'a Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("pattern"))
}

pub fn lang_name(code: &str) -> Option<&'static str> {
    LANGS.iter().find(|l| l.1 == code).map(|l| l.2)
}

/// Drops markdown, links, emoji and other things a voice would read aloud.
pub fn clean(t: &str) -> String {
    static CELLS: [OnceLock<Regex>; 13] = [const { OnceLock::new() }; 13];
    let steps: [(&str, &str); 11] = [
        (r"(?s)```.*?```", " "),
        (r"(?i)</?[a-z][^>]*>", " "),
        (r"\[([^\]]*)\]\([^)]*\)", "$1"),
        (r"https?://\S+", " "),
        (r"`([^`]*)`", "$1"),
        (r"(?m)^\s*[-=_*]{3,}\s*$", ""),
        (r"(?m)^\s{0,3}#{1,6}\s*", ""),
        (r"(?m)^\s*(?:[-*•]|\d+[.)])\s+", ""),
        (r"\*\*|__|~~", ""),
        (r"\$+", ""),
        (r"[\x{1F000}-\x{1FBFF}\x{2190}-\x{21FF}\x{2600}-\x{27BF}\x{FE0F}]", " "),
    ];
    let mut s = t.to_string();
    for (i, (p, to)) in steps.iter().enumerate() {
        if i == 9 {
            s = drop_stray_marks(&s);
        }
        s = re(&CELLS[i], p).replace_all(&s, *to).into_owned();
    }
    s = re(&CELLS[11], r"([^.!?…:;,\s])[ \t]*\n+").replace_all(&s, "$1. ").into_owned();
    re(&CELLS[12], r"\s+").replace_all(&s, " ").trim().to_string()
}

/// Removes `*` and `_` that start or end a word; those inside one (snake_case) stay.
fn drop_stray_marks(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mark = |x: char| x == '*' || x == '_';
    let (mut out, mut i) = (String::new(), 0);
    while i < c.len() {
        if !mark(c[i]) {
            out.push(c[i]);
            i += 1;
            continue;
        }
        let mut j = i;
        while j < c.len() && mark(c[j]) {
            j += 1;
        }
        let edge = i == 0 || c[i - 1].is_whitespace() || j == c.len() || c[j].is_whitespace();
        if !edge {
            out.extend(&c[i..j]);
        }
        i = j;
    }
    out
}

fn last_at(c: &[char], pat: &str) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    let top = MAX.min(c.len().saturating_sub(p.len()));
    (0..=top).rev().find(|&i| c[i..].starts_with(&p))
}

fn cut_at(c: &[char]) -> usize {
    let punct = [", ", "; ", ": "].iter().filter_map(|p| last_at(c, p)).max();
    let i = punct.filter(|i| *i >= 60).or_else(|| last_at(c, " "));
    i.filter(|i| *i >= 1).map_or(MAX, |i| i + 1)
}

/// Sentences, joined or cut so that each piece is short enough to synthesise quickly. At most 60.
pub fn split(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect();
    let n = c.len();
    let end = |x: char| matches!(x, '.' | '!' | '?' | '…');
    let closer = |x: char| end(x) || matches!(x, '"' | '\'' | '”' | '’' | ')' | ']');
    let digit = |i: usize| i < n && c[i].is_ascii_digit();
    let (mut raw, mut from, mut i) = (Vec::<String>::new(), 0, 0);
    while i < n {
        let ch = c[i];
        if !end(ch) {
            i += 1;
            continue;
        }
        let nx = c.get(i + 1).copied();
        let after_digit = i > 0 && digit(i - 1);
        if ch == '.' && after_digit {
            if digit(i + 1) {
                i += 1; // 3.5
                continue;
            }
            // "Bugün 3. gün": an ordinal, not the end (a four-digit year does end a sentence)
            let low = nx.is_some_and(char::is_whitespace) && c.get(i + 2).is_some_and(|x| x.is_ascii_lowercase() || "çğıöşü".contains(*x));
            let year = i >= 4 && c[i - 4..i].iter().all(char::is_ascii_digit);
            if low && !year {
                i += 1;
                continue;
            }
        }
        if nx.is_some_and(|x| !x.is_whitespace() && !closer(x)) {
            i += 1; // U.S. or file.txt
            continue;
        }
        let mut j = i + 1;
        while j < n && closer(c[j]) {
            j += 1;
        }
        raw.push(c[from..j].iter().collect());
        from = j;
        i = j;
    }
    if from < n {
        raw.push(c[from..].iter().collect());
    }
    let (mut out, mut cur) = (Vec::<String>::new(), String::new());
    let push = |out: &mut Vec<String>, cur: &mut String| {
        if !cur.trim().is_empty() {
            out.push(cur.trim().to_string());
        }
        cur.clear();
    };
    for s in raw {
        let mut s: Vec<char> = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
        while s.len() > MAX {
            push(&mut out, &mut cur);
            let k = cut_at(&s);
            out.push(s[..k].iter().collect::<String>().trim().to_string());
            s = s[k..].iter().collect::<String>().trim().chars().collect();
        }
        if s.is_empty() {
            continue;
        }
        if !cur.is_empty() && cur.chars().count() + 1 + s.len() > JOIN {
            push(&mut out, &mut cur);
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.extend(s);
    }
    push(&mut out, &mut cur);
    out.truncate(60);
    out
}

/// The course language if it is one we know, else a guess from the text.
pub fn lang_of(course_lang: &str, text: &str) -> &'static str {
    let k = course_lang.trim().to_lowercase();
    if let Some(l) = LANGS.iter().find(|l| l.0 == k) {
        return l.1;
    }
    static R: [OnceLock<Regex>; 13] = [const { OnceLock::new() }; 13];
    let has = |i: usize, p: &str| re(&R[i], p).is_match(text);
    if has(0, "[ğışİĞŞ]") || (has(1, "[çöüÇÖÜ]") && !has(2, "(?i)[ñ¿¡ßàèùâêîôûëïœæ]") && has(3, r"(?i)\b(bir|ve|bu|için|ile|çok|olan|gibi|daha|ne|mi|da|de)\b")) {
        "tr"
    } else if has(4, r"[\x{0400}-\x{04FF}]") {
        "ru"
    } else if has(5, r"[\x{0600}-\x{06FF}]") {
        "ar"
    } else if has(6, "(?i)[ñ¿¡]") {
        "es"
    } else if has(7, r"(?i)ß|\b(und|der|die|das|nicht|ist)\b") {
        "de"
    } else if has(8, "(?i)[àâçèêëîïôûùœ]") && has(9, r"(?i)\b(le|la|les|des|est|une|et|pour|que|dans)\b") {
        "fr"
    } else if has(10, r"(?i)[ãõ]|\b(não|você|uma|para|com)\b") {
        "pt"
    } else if has(11, r"(?i)\b(il|che|di|non|sono|della|per|una)\b") && has(12, "(?i)[àèéìòù]") {
        "it"
    } else {
        "en"
    }
}

// ---------- which voice: "os:<uri>", "pack:<packId>:<voiceId>" or "studio:<voiceId>" ----------

#[derive(Debug, PartialEq)]
pub enum Voice {
    Os(String),
    Pack(String, String),
    Studio(String),
}

pub fn parse_voice(v: &str) -> Voice {
    if let Some((p, id)) = v.strip_prefix("pack:").and_then(|r| r.split_once(':')).filter(|(p, id)| !p.is_empty() && !id.is_empty()) {
        return Voice::Pack(p.into(), id.into());
    }
    if let Some(id) = v.strip_prefix("studio:").filter(|id| !id.is_empty()) {
        return Voice::Studio(id.into());
    }
    Voice::Os(v.strip_prefix("os:").unwrap_or("").into())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cfg {
    pub voice: String,
    pub speed: f64,
    pub open_mic: bool,
    pub mic_ok: bool,
}

impl Cfg {
    pub fn cleaned(raw: Option<&Value>) -> Cfg {
        let get = |k: &str| raw.and_then(|r| r.get(k));
        let voice = get("voice").and_then(Value::as_str).filter(|v| v.len() < 200).unwrap_or("").to_string();
        let speed = get("speed").and_then(Value::as_f64).filter(|s| SPEEDS.iter().any(|x| x.0.parse() == Ok(*s))).unwrap_or(1.0);
        Cfg { voice, speed, open_mic: get("mic").and_then(Value::as_str) == Some("open"), mic_ok: get("micOk").and_then(Value::as_bool) == Some(true) }
    }

    pub fn stored(&self) -> String {
        serde_json::json!({ "voice": self.voice, "speed": self.speed, "mic": if self.open_mic { "open" } else { "push" }, "micOk": self.mic_ok }).to_string()
    }
}

pub fn megabytes(n: f64) -> String {
    format!("{} MB", (n / 1_048_576.0).round().max(1.0))
}

// ---------- the stopping rule of the open microphone ----------

pub const RATE: f32 = 16_000.0;
pub const MAX_MS: f64 = 110_000.0;
const QUIET_MS: f64 = 1600.0;
const WAIT_MS: f64 = 12_000.0;

/// Learn the room noise for 0.4 s; "talking" is anything clearly louder. Stop after talk then quiet, give up if
/// nobody talks, and never record for more than about two minutes.
#[derive(Debug)]
pub struct Endpoint {
    elapsed: f64,
    calib: f64,
    sum: f64,
    threshold: f64,
    speech: f64,
    quiet: f64,
    heard: bool,
}

impl Default for Endpoint {
    fn default() -> Self {
        Endpoint { elapsed: 0.0, calib: 0.0, sum: 0.0, threshold: 0.02, speech: 0.0, quiet: 0.0, heard: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stop {
    Quiet,
    Limit,
    Waited,
}

impl Endpoint {
    pub fn feed(&mut self, rms: f64, dt: f64) -> Option<Stop> {
        self.elapsed += dt;
        if self.calib < 400.0 {
            self.calib += dt;
            self.sum += rms * dt;
            // capped: a student who starts talking at once is not mistaken for room noise
            self.threshold = (self.sum / self.calib * 3.5).clamp(0.02, 0.06);
            return None;
        }
        if rms > self.threshold {
            self.speech += dt;
            self.quiet = 0.0;
            self.heard |= self.speech >= 150.0;
        } else {
            self.quiet += dt;
            if !self.heard {
                self.speech = (self.speech - dt).max(0.0);
            }
        }
        if self.heard && self.quiet >= QUIET_MS {
            Some(Stop::Quiet)
        } else if self.elapsed >= MAX_MS {
            Some(Stop::Limit)
        } else if !self.heard && self.elapsed >= WAIT_MS {
            Some(Stop::Waited)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_and_emoji_are_not_read_aloud() {
        assert_eq!(clean("## Title\n- **one** item 🎉\n- see [here](https://x.y) `code`"), "Title. one item. see here code");
        assert_eq!(clean("keep snake_case but *not this*"), "keep snake_case but not this");
    }

    #[test]
    fn sentences_are_joined_short_and_long_ones_cut() {
        assert_eq!(split("It is 3.5 today. Bugün 3. gün. Read file.txt now!"), ["It is 3.5 today. Bugün 3. gün. Read file.txt now!"]);
        let long = "word ".repeat(100);
        let parts = split(&long);
        assert!(parts.len() >= 3 && parts.iter().all(|p| p.chars().count() <= MAX + 1), "{parts:?}");
        assert_eq!(parts.join(" "), long.trim());
        assert!(split(&"A short one. ".repeat(40)).len() > 2);
    }

    #[test]
    fn the_language_and_the_voice_are_read() {
        assert_eq!(lang_of("Turkish", "hello"), "tr");
        assert_eq!(lang_of("auto", "Bu bir değişken"), "tr");
        assert_eq!(lang_of("", "Das ist nicht gut"), "de");
        assert_eq!(lang_of("", "plain words"), "en");
        assert_eq!(parse_voice("pack:p1:v:2"), Voice::Pack("p1".into(), "v:2".into()));
        assert_eq!(parse_voice("studio:s"), Voice::Studio("s".into()));
        assert_eq!(parse_voice("os:urn:x"), Voice::Os("urn:x".into()));
        assert_eq!(parse_voice("junk"), Voice::Os(String::new()));
        let c = Cfg::cleaned(Some(&serde_json::json!({ "speed": 1.2, "mic": "open", "voice": "os:a" })));
        assert_eq!((c.speed, c.open_mic, c.mic_ok), (1.2, true, false));
        assert_eq!(Cfg::cleaned(serde_json::from_str::<Value>(&c.stored()).ok().as_ref()), c);
    }

    #[test]
    fn the_open_microphone_stops_after_talk_then_quiet_or_gives_up() {
        let mut e = Endpoint::default();
        let run = |e: &mut Endpoint, rms: f64, ms: u32| (0..ms / 100).find_map(|_| e.feed(rms, 100.0));
        assert_eq!(run(&mut e, 0.005, 400), None);
        assert_eq!(run(&mut e, 0.2, 500), None);
        assert_eq!(run(&mut e, 0.005, 2000), Some(Stop::Quiet));
        assert_eq!(run(&mut Endpoint::default(), 0.005, 13_000), Some(Stop::Waited));
    }
}
