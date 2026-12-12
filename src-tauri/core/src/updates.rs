//! Update check: asks GitHub for the latest published release and says whether it is newer than the running version.
//! It only reads. Installing is left to the student: the page offers to open the release page, or to stay.

use serde_json::{json, Value};
use std::time::Duration;

/// Where releases are published. Only links under this address are ever handed to the page.
pub const REPO: &str = "https://github.com/Denka1922/study-desk";
const API: &str = "https://api.github.com/repos/Denka1922/study-desk/releases/latest";
const NOTES_MAX: usize = 600;

/// `1.1.0`, `v1.1.0` and `1.1.0-beta.1` all read as (1, 1, 0). Anything else is not a version.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let t = text.trim().trim_start_matches(['v', 'V']);
    let core = t.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub notes: String,
}

/// Reads GitHub's "latest release" answer. A draft, a pre-release or a tag that is not a version gives None.
pub fn parse_release(body: &str) -> Option<Release> {
    let v: Value = serde_json::from_str(body).ok()?;
    if v["draft"].as_bool().unwrap_or(false) || v["prerelease"].as_bool().unwrap_or(false) {
        return None;
    }
    let tag = v["tag_name"].as_str()?;
    parse_version(tag)?;
    let url = v["html_url"].as_str().filter(|u| u.starts_with(&format!("{REPO}/"))).map_or_else(|| format!("{REPO}/releases/latest"), str::to_string);
    let notes: String = v["body"].as_str().unwrap_or("").chars().take(NOTES_MAX).collect();
    Some(Release { version: tag.trim_start_matches(['v', 'V']).to_string(), url, notes: notes.trim().to_string() })
}

/// The page gets one small object. `available` is false when there is nothing newer or nothing could be read.
pub fn answer(current: &str, fetched: Result<String, String>) -> Value {
    match fetched {
        Err(_) => json!({ "available": false, "current": current, "failed": true }),
        Ok(body) => match parse_release(&body) {
            Some(r) if is_newer(current, &r.version) => json!({ "available": true, "current": current, "latest": r.version, "url": r.url, "notes": r.notes }),
            _ => json!({ "available": false, "current": current }),
        },
    }
}

/// Asks GitHub. Short time limits: this runs at launch and must never make the app wait.
pub fn fetch_latest() -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .tls_config(crate::ai::download::platform_tls())
        .timeout_connect(Some(Duration::from_secs(6)))
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into();
    let res = agent.get(API).header("accept", "application/vnd.github+json").header("user-agent", "Study-Desk-update-check").call().map_err(|e| e.to_string())?;
    if res.status().as_u16() != 200 {
        return Err(format!("status {}", res.status().as_u16()));
    }
    res.into_body().with_config().limit(1_000_000).read_to_string().map_err(|e| e.to_string())
}

pub fn check(current: &str) -> Value {
    answer(current, fetch_latest())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, extra: &str) -> String {
        format!(r#"{{"tag_name":"{tag}","html_url":"{REPO}/releases/tag/{tag}","body":"Notes here"{extra}}}"#)
    }

    #[test]
    fn versions_parse_with_or_without_v_and_suffix() {
        assert_eq!(parse_version("1.1.0"), Some((1, 1, 0)));
        assert_eq!(parse_version("v1.0.4"), Some((1, 0, 4)));
        assert_eq!(parse_version("1.2.0-beta.1"), Some((1, 2, 0)));
        assert_eq!(parse_version("2"), Some((2, 0, 0)));
        assert_eq!(parse_version("one"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(parse_version(""), None);
    }

    #[test]
    fn newer_means_strictly_greater_and_compares_numbers_not_text() {
        assert!(is_newer("1.0.4", "1.1.0"));
        assert!(is_newer("1.9.0", "1.10.0"));
        assert!(!is_newer("1.1.0", "1.1.0"));
        assert!(!is_newer("1.1.0", "1.0.9"));
        assert!(!is_newer("1.1.0", "garbage"));
        assert!(!is_newer("garbage", "1.1.0"));
    }

    #[test]
    fn a_newer_release_is_offered_with_its_link_and_notes() {
        let a = answer("1.0.4", Ok(release("v1.1.0", "")));
        assert_eq!(a["available"], true);
        assert_eq!(a["latest"], "1.1.0");
        assert_eq!(a["url"], format!("{REPO}/releases/tag/v1.1.0"));
        assert_eq!(a["notes"], "Notes here");
    }

    #[test]
    fn the_same_or_an_older_release_offers_nothing() {
        assert_eq!(answer("1.1.0", Ok(release("v1.1.0", "")))["available"], false);
        assert_eq!(answer("1.2.0", Ok(release("v1.1.0", "")))["available"], false);
    }

    #[test]
    fn drafts_and_prereleases_are_never_offered() {
        assert_eq!(answer("1.0.0", Ok(release("v2.0.0", r#","prerelease":true"#)))["available"], false);
        assert_eq!(answer("1.0.0", Ok(release("v2.0.0", r#","draft":true"#)))["available"], false);
    }

    #[test]
    fn a_link_outside_the_project_is_replaced_by_the_project_page() {
        let body = r#"{"tag_name":"v1.1.0","html_url":"https://evil.example/x","body":""}"#;
        assert_eq!(answer("1.0.0", Ok(body.to_string()))["url"], format!("{REPO}/releases/latest"));
    }

    #[test]
    fn notes_are_cut_short() {
        let long = "x".repeat(5000);
        let body = format!(r#"{{"tag_name":"v1.1.0","html_url":"{REPO}/releases/tag/v1.1.0","body":"{long}"}}"#);
        assert_eq!(answer("1.0.0", Ok(body))["notes"].as_str().unwrap().chars().count(), NOTES_MAX);
    }

    #[test]
    fn no_answer_or_nonsense_is_quiet() {
        let a = answer("1.0.0", Err("offline".into()));
        assert_eq!((a["available"].clone(), a["failed"].clone()), (json!(false), json!(true)));
        assert_eq!(answer("1.0.0", Ok("<html>".into()))["available"], false);
        assert_eq!(answer("1.0.0", Ok(r#"{"tag_name":"nightly"}"#.into()))["available"], false);
    }
}
