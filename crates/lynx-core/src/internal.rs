//! Internal `lynx://` pages and URL helpers.
//!
//! WebView2 on Windows cannot load a custom scheme directly, so internal pages
//! are served from `http://lynx.localhost/<page>` by a wry custom protocol
//! named `lynx`. Users and the address bar see the friendlier `lynx://<page>`.

/// Host that the `lynx` custom protocol is served from on Windows.
pub const HOST: &str = "lynx.localhost";

const PREFIX: &str = "http://lynx.localhost/";

/// URL of an internal page, e.g. `internal_url("history")`.
pub fn internal_url(page: &str) -> String {
    format!("{PREFIX}{page}")
}

pub fn is_internal(url: &str) -> bool {
    url.starts_with(PREFIX)
}

/// Maps a stored URL to what the address bar should show.
pub fn to_display(url: &str) -> String {
    match url.strip_prefix(PREFIX) {
        Some(page) => format!("lynx://{page}"),
        None => url.to_string(),
    }
}

/// Maps typed `lynx://page` input to the loadable internal URL.
pub fn from_input(input: &str) -> Option<String> {
    let page = input.strip_prefix("lynx://")?;
    if page.is_empty() || page.contains(char::is_whitespace) {
        return None;
    }
    Some(internal_url(page))
}

/// Pages worth remembering in history: real web pages only.
pub fn is_recordable(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && !is_internal(url)
}

/// Best-effort favicon location for a page: `<origin>/favicon.ico`.
pub fn favicon_url(url: &str) -> Option<String> {
    if !is_recordable(url) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    if host.is_empty() || host.contains('@') {
        return None;
    }
    Some(format!("{scheme}://{host}/favicon.ico"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_between_display_and_internal() {
        let url = internal_url("history");
        assert_eq!(url, "http://lynx.localhost/history");
        assert!(is_internal(&url));
        assert_eq!(to_display(&url), "lynx://history");
        assert_eq!(from_input("lynx://history").as_deref(), Some(url.as_str()));
    }

    #[test]
    fn external_urls_are_untouched() {
        assert_eq!(to_display("https://a.dev/x"), "https://a.dev/x");
        assert!(!is_internal("https://lynx.localhost.evil.dev/"));
        assert!(!is_internal("https://lynx.localhost/"));
    }

    #[test]
    fn bad_internal_input_is_rejected() {
        assert_eq!(from_input("lynx://"), None);
        assert_eq!(from_input("lynx://two words"), None);
        assert_eq!(from_input("https://a.dev"), None);
    }

    #[test]
    fn only_web_pages_are_recordable() {
        assert!(is_recordable("https://a.dev/"));
        assert!(is_recordable("http://a.dev/"));
        assert!(!is_recordable("about:blank"));
        assert!(!is_recordable("javascript:alert(1)"));
        assert!(!is_recordable("file:///c:/x.html"));
        assert!(!is_recordable(&internal_url("history")));
    }

    #[test]
    fn favicon_urls() {
        assert_eq!(
            favicon_url("https://a.dev/p?q=1").as_deref(),
            Some("https://a.dev/favicon.ico")
        );
        assert_eq!(
            favicon_url("http://localhost:3000/x").as_deref(),
            Some("http://localhost:3000/favicon.ico")
        );
        assert_eq!(favicon_url("https://user@a.dev/"), None);
        assert_eq!(favicon_url("about:blank"), None);
        assert_eq!(favicon_url(&internal_url("history")), None);
    }
}
