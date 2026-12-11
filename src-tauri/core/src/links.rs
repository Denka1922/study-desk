//! Which links the app window may follow. Port of linkAction in desktop/security.js.
//! The app's own page stays in the window; https links go to the user's browser; everything else is refused.

use url::Url;

pub const MAX_URL: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkAction {
    /// the app's own page (hash and query may change)
    Allow,
    /// an https link to open in the user's browser
    External,
    Deny,
}

/// `app_url` is the address the app's own page is served from (for example `tauri://localhost/`).
pub fn link_action(url: &str, app_url: &str) -> LinkAction {
    if url.is_empty() || url.len() > MAX_URL {
        return LinkAction::Deny;
    }
    let Ok(u) = Url::parse(url) else { return LinkAction::Deny };
    if is_https(&u) {
        return if u.username().is_empty() && u.password().is_none() && u.host_str().is_some_and(|h| !h.is_empty()) {
            LinkAction::External
        } else {
            LinkAction::Deny
        };
    }
    match Url::parse(app_url) {
        Ok(app) if same_page(&u, &app) => LinkAction::Allow,
        _ => LinkAction::Deny,
    }
}

fn is_https(u: &Url) -> bool {
    u.scheme() == "https"
}

fn same_page(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
        && norm(a.path()) == norm(b.path())
}

// "/" and "/index.html" are the same page
fn norm(p: &str) -> &str {
    if p == "/" || p.is_empty() { "/index.html" } else { p }
}

/// For an `https` link only: the cleaned-up address to hand to the browser, or None.
pub fn external_target(url: &str) -> Option<String> {
    (link_action(url, "") == LinkAction::External).then(|| Url::parse(url).ok().map(|u| u.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use LinkAction::*;

    const APP: &str = "tauri://localhost/";
    const WIN_APP: &str = "http://tauri.localhost/";

    #[test]
    fn own_page_is_allowed_even_with_hash_and_query() {
        assert_eq!(link_action("tauri://localhost/", APP), Allow);
        assert_eq!(link_action("tauri://localhost/index.html#/grades?x=1", APP), Allow);
        assert_eq!(link_action("http://tauri.localhost/#a", WIN_APP), Allow);
    }

    #[test]
    fn other_pages_of_the_app_origin_and_other_hosts_are_denied() {
        assert_eq!(link_action("tauri://localhost/other.html", APP), Deny);
        assert_eq!(link_action("tauri://evil/", APP), Deny);
        assert_eq!(link_action("http://tauri.localhost/", APP), Deny);
    }

    #[test]
    fn https_goes_to_the_browser() {
        assert_eq!(link_action("https://example.com/a?b=1#c", APP), External);
        assert_eq!(link_action("HTTPS://Example.com", APP), External);
    }

    #[test]
    fn everything_else_is_denied() {
        for u in ["http://example.com", "file:///etc/passwd", "javascript:alert(1)", "data:text/html,hi", "ftp://x.org/", "mailto:a@b.c", "blob:https://x/1", "", "not a url", "https://user:pw@example.com/", "https://user@example.com/", "https://"] {
            assert_eq!(link_action(u, APP), Deny, "{u}");
        }
        assert_eq!(link_action(&format!("https://example.com/{}", "a".repeat(MAX_URL)), APP), Deny);
    }

    #[test]
    fn external_target_is_the_cleaned_address() {
        assert_eq!(external_target("https://Example.com").as_deref(), Some("https://example.com/"));
        assert_eq!(external_target("http://example.com"), None);
        assert_eq!(external_target("javascript:1"), None);
    }
}
