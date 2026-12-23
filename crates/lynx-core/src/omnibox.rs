//! Turns whatever the user typed in the address bar into a URL to load.

const SEARCH_URL: &str = "https://duckduckgo.com/?q=";

/// Converts address-bar input into a loadable URL.
///
/// - Empty input becomes `about:blank`.
/// - Input that already has a scheme (`https://`, `file://`, `about:`...) is kept.
/// - A single token that looks like a host (`example.com`, `localhost:3000`)
///   gets `https://` (or `http://` for localhost and IP addresses).
/// - Anything else becomes a web search.
pub fn normalize(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return "about:blank".to_string();
    }
    if let Some(internal) = crate::internal::from_input(s) {
        return internal;
    }
    if has_scheme(s) {
        return s.to_string();
    }
    if !s.contains(char::is_whitespace) && looks_like_host(s) {
        let host = s.split(['/', '?', '#']).next().unwrap_or(s);
        let local =
            host.starts_with("localhost") || is_ipv4(host.split(':').next().unwrap_or(host));
        let scheme = if local { "http" } else { "https" };
        return format!("{scheme}://{s}");
    }
    format!("{SEARCH_URL}{}", percent_encode(s))
}

fn has_scheme(s: &str) -> bool {
    s.contains("://") || s.starts_with("about:") || s.starts_with("data:")
}

fn looks_like_host(s: &str) -> bool {
    let host = s.split(['/', '?', '#']).next().unwrap_or(s);
    let name = host.split(':').next().unwrap_or(host);
    name == "localhost" || (name.contains('.') && !name.starts_with('.') && !name.ends_with('.'))
}

fn is_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.parse::<u8>().is_ok())
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_blank() {
        assert_eq!(normalize("   "), "about:blank");
    }

    #[test]
    fn lynx_scheme_maps_to_internal_pages() {
        assert_eq!(normalize("lynx://history"), "http://lynx.localhost/history");
    }

    #[test]
    fn keeps_existing_scheme() {
        assert_eq!(normalize("https://a.dev/x"), "https://a.dev/x");
        assert_eq!(normalize("about:blank"), "about:blank");
        assert_eq!(
            normalize("data:text/html,<h1>hi</h1>"),
            "data:text/html,<h1>hi</h1>"
        );
    }

    #[test]
    fn bare_host_gets_https() {
        assert_eq!(normalize("example.com"), "https://example.com");
        assert_eq!(normalize("example.com/a?b=1"), "https://example.com/a?b=1");
    }

    #[test]
    fn localhost_and_ip_get_http() {
        assert_eq!(normalize("localhost:3000"), "http://localhost:3000");
        assert_eq!(normalize("192.168.0.1:8080/x"), "http://192.168.0.1:8080/x");
    }

    #[test]
    fn phrases_become_searches() {
        assert_eq!(
            normalize("rust webview2 memory"),
            "https://duckduckgo.com/?q=rust%20webview2%20memory"
        );
        assert_eq!(normalize("hello"), "https://duckduckgo.com/?q=hello");
    }

    #[test]
    fn search_text_with_dots_and_spaces_is_a_search() {
        assert!(normalize("what is example.com").starts_with("https://duckduckgo.com/?q="));
    }
}
