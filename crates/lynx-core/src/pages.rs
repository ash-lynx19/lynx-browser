//! HTML for Lynx's internal pages. Everything that comes from the web (page
//! titles, URLs) is untrusted and escaped here.

/// Content-Security-Policy sent with every internal page: no scripts at all.
pub const CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; \
form-action https://duckduckgo.com; frame-ancestors 'none'";

/// One row on an internal page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub title: String,
    pub note: String,
    /// Already formatted visit time, e.g. `2026-12-23 20:32`.
    pub time: String,
    /// Internal URL that deletes this row (history and bookmarks pages only).
    pub delete_url: Option<String>,
}

impl Link {
    pub fn new(url: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            title: title.into(),
            note: String::new(),
            time: String::new(),
            delete_url: None,
        }
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    pub fn with_time(mut self, time: impl Into<String>) -> Self {
        self.time = time.into();
        self
    }

    pub fn with_delete(mut self, delete_url: impl Into<String>) -> Self {
        self.delete_url = Some(delete_url.into());
        self
    }
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Percent-encodes a value for use in a query string.
pub fn encode_query(s: &str) -> String {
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

/// Decodes a query-string value made by [`encode_query`]. Returns `None` for
/// malformed percent escapes or non-UTF-8 data.
pub fn decode_query(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Internal link that performs `action` (e.g. `history/delete`) for `url`.
pub fn action_url(action: &str, url: &str) -> String {
    format!("http://lynx.localhost/{action}?url={}", encode_query(url))
}

/// Converts Unix seconds to UTC calendar parts:
/// `(year, month, day, hour, minute, second)`.
pub fn utc_parts(unix: i64) -> (i32, u16, u16, u16, u16, u16) {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    // Days since 1970-01-01 to civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let (hour, minute, second) = (secs / 3_600, (secs % 3_600) / 60, secs % 60);
    (
        y as i32,
        m as u16,
        d as u16,
        hour as u16,
        minute as u16,
        second as u16,
    )
}

/// Formats calendar parts as `YYYY-MM-DD HH:MM`.
pub fn format_time(parts: (i32, u16, u16, u16, u16, u16)) -> String {
    let (y, m, d, h, min, _) = parts;
    format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}")
}

/// The UI and the internal pages are both dark, whatever the Windows theme is.
const STYLE: &str = "\
:root{color-scheme:dark}\
html{background:#1b1d23}\
body{font:15px/1.5 'Segoe UI',system-ui,sans-serif;margin:0;padding:32px 6vw;max-width:880px;color:#e6e8ee}\
h1{font-weight:600;font-size:22px;margin:0 0 16px}h2{font-size:14px;opacity:.7;margin:28px 0 8px}\
a{color:#6ea8fe;text-decoration:none}a:hover{text-decoration:underline}\
li{margin:2px 0;list-style:none}ul{padding:0;margin:0}\
.row{display:flex;align-items:baseline;gap:8px}\
.ttl{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}\
.note{opacity:.55;font-size:12px;white-space:nowrap}.time{opacity:.5;font-size:12px;white-space:nowrap}\
.del{margin-left:auto;font-size:12px;color:#ff8a80;white-space:nowrap}\
.url{opacity:.5;font-size:12px;display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}\
form{margin:24px 0}input{width:100%;box-sizing:border-box;padding:12px 18px;font:inherit;border-radius:24px;border:1px solid #ffffff33;background:#11131a;color:inherit}\
nav{margin-top:28px;padding-top:14px;border-top:1px solid #ffffff1f}\
nav a{margin-right:16px}.empty{opacity:.6}";

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title>\
<meta name=\"referrer\" content=\"no-referrer\"><style>{STYLE}</style></head><body>{body}</body></html>",
        escape(title)
    )
}

/// A link is clickable only for web URLs, so a stored `javascript:` or `file:`
/// URL can never become a live link.
fn is_safe_href(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn row(l: &Link) -> String {
    let label = if l.title.trim().is_empty() {
        &l.url
    } else {
        &l.title
    };
    let title = if is_safe_href(&l.url) {
        format!(
            "<a class=\"ttl\" href=\"{}\">{}</a>",
            escape(&l.url),
            escape(label)
        )
    } else {
        format!("<span class=\"ttl\">{}</span>", escape(label))
    };
    let note = if l.note.is_empty() {
        String::new()
    } else {
        format!("<span class=\"note\">{}</span>", escape(&l.note))
    };
    let time = if l.time.is_empty() {
        String::new()
    } else {
        format!("<span class=\"time\">{}</span>", escape(&l.time))
    };
    let delete = match &l.delete_url {
        // Only internal action links are allowed here.
        Some(url) if url.starts_with("http://lynx.localhost/") => {
            format!("<a class=\"del\" href=\"{}\">Delete</a>", escape(url))
        }
        _ => String::new(),
    };
    format!(
        "<li><div class=\"row\">{title}{note}{time}{delete}</div><span class=\"url\">{}</span></li>",
        escape(&l.url)
    )
}

fn list(items: &[Link], empty: &str) -> String {
    if items.is_empty() {
        return format!("<p class=\"empty\">{}</p>", escape(empty));
    }
    let rows: String = items.iter().map(row).collect();
    format!("<ul>{rows}</ul>")
}

const NAV: &str = "<nav><a href=\"http://lynx.localhost/newtab\">New tab</a>\
<a href=\"http://lynx.localhost/bookmarks\">Bookmarks</a>\
<a href=\"http://lynx.localhost/history\">History</a></nav>";

pub fn new_tab(bookmarks: &[Link], recent: &[Link]) -> String {
    let body = format!(
        "<h1>Lynx</h1>\
<form action=\"https://duckduckgo.com/\" method=\"get\"><input name=\"q\" placeholder=\"Search the web\" autofocus autocomplete=\"off\"></form>\
<h2>Bookmarks</h2>{}<h2>Recently visited</h2>{}{NAV}",
        list(bookmarks, "No bookmarks yet. Press Ctrl+D on a page to add one."),
        list(recent, "Nothing visited yet.")
    );
    page("New tab", &body)
}

pub fn history(items: &[Link]) -> String {
    page(
        "History",
        &format!("<h1>History</h1>{}{NAV}", list(items, "No history yet.")),
    )
}

pub fn bookmarks(items: &[Link]) -> String {
    page(
        "Bookmarks",
        &format!(
            "<h1>Bookmarks</h1>{}{NAV}",
            list(
                items,
                "No bookmarks yet. Press Ctrl+D on a page to add one."
            )
        ),
    )
}

/// A small page that sends the browser back to an internal page. The CSP
/// forbids scripts, so this uses a meta refresh.
pub fn redirect_back(page_name: &str) -> String {
    let target = format!("http://lynx.localhost/{page_name}");
    let label = match page_name {
        "history" => "History",
        "bookmarks" => "Bookmarks",
        _ => "start page",
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Lynx</title>\
<meta http-equiv=\"refresh\" content=\"0;url={0}\"><style>{STYLE}</style></head>\
<body><p>Done. <a href=\"{0}\">Back to {1}</a></p></body></html>",
        escape(&target),
        escape(label)
    )
}

pub fn not_found() -> String {
    page("Not found", &format!("<h1>Page not found</h1>{NAV}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str, title: &str) -> Link {
        Link::new(url, title)
    }

    #[test]
    fn escapes_html_in_titles_and_urls() {
        let html = history(&[link(
            "https://a.dev/?x=\"1\"&y=2",
            "<script>alert(1)</script>",
        )]);
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("&quot;1&quot;&amp;y=2"));
    }

    #[test]
    fn javascript_urls_never_become_links() {
        let html = bookmarks(&[link("javascript:alert(1)", "evil")]);
        assert!(!html.contains("href=\"javascript"));
        assert!(html.contains("evil"));
    }

    #[test]
    fn empty_title_falls_back_to_url() {
        let html = history(&[link("https://a.dev/", "  ")]);
        assert!(html.contains(">https://a.dev/</a>"));
    }

    #[test]
    fn empty_lists_show_a_message() {
        assert!(history(&[]).contains("No history yet."));
        assert!(new_tab(&[], &[]).contains("Nothing visited yet."));
    }

    #[test]
    fn new_tab_has_a_search_box_and_no_script() {
        let html = new_tab(&[], &[]);
        assert!(html.contains("name=\"q\""));
        assert!(!html.contains("<script"));
    }

    #[test]
    fn csp_forbids_scripts() {
        assert!(CSP.contains("default-src 'none'"));
        assert!(!CSP.contains("script-src"));
    }

    #[test]
    fn rows_show_time_and_delete_action() {
        let item = link("https://a.dev/?a=1&b=2", "A")
            .with_note("3 visits")
            .with_time("2026-12-23 20:32")
            .with_delete(action_url("history/delete", "https://a.dev/?a=1&b=2"));
        let html = history(&[item]);
        assert!(html.contains("2026-12-23 20:32"));
        assert!(html.contains("3 visits"));
        assert!(html.contains("class=\"del\" href=\"http://lynx.localhost/history/delete?url=https%3A%2F%2Fa.dev%2F%3Fa%3D1%26b%3D2\">Delete</a>"));
    }

    #[test]
    fn delete_links_only_allow_internal_actions() {
        let html = bookmarks(&[
            link("https://a.dev/", "A").with_delete("javascript:alert(1)"),
            link("https://b.dev/", "B").with_delete("https://evil.dev/delete"),
        ]);
        assert!(!html.contains("javascript:alert"));
        assert!(!html.contains("evil.dev"));
        assert!(!html.contains("Delete"));
    }

    #[test]
    fn query_encoding_round_trips() {
        let url = "https://a.dev/?q=hello world&x=%25#frag";
        let encoded = encode_query(url);
        assert!(!encoded.contains('&'));
        assert!(!encoded.contains(' '));
        assert_eq!(decode_query(&encoded).as_deref(), Some(url));
        assert_eq!(decode_query("%ZZ"), None);
        assert_eq!(decode_query("%FF"), None);
        assert_eq!(decode_query("abc%"), None);
    }

    #[test]
    fn unix_time_formats_as_utc_date() {
        assert_eq!(format_time(utc_parts(0)), "1970-01-01 00:00", "epoch");
        assert_eq!(format_time(utc_parts(1_700_000_000)), "2023-11-14 22:13");
        assert_eq!(format_time(utc_parts(-86_400)), "1969-12-31 00:00");
        assert_eq!(format_time(utc_parts(1_790_000_000)), "2026-09-21 14:13");
    }

    #[test]
    fn internal_pages_use_the_dark_theme_and_a_spaced_footer() {
        let html = new_tab(&[], &[]);
        assert!(html.contains("color-scheme:dark"));
        assert!(html.contains("background:#1b1d23"));
        assert!(html.contains("nav{margin-top:28px"));
    }

    #[test]
    fn redirect_back_page_targets_the_internal_page() {
        let html = redirect_back("bookmarks");
        assert!(html.contains("url=http://lynx.localhost/bookmarks"));
        assert!(!html.contains("<script"));
    }
}
