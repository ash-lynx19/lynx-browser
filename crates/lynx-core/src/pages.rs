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

const STYLE: &str = "\
:root{color-scheme:light dark}\
body{font:15px/1.5 'Segoe UI',system-ui,sans-serif;margin:0;padding:32px 6vw;max-width:880px}\
h1{font-weight:600;font-size:22px;margin:0 0 16px}h2{font-size:14px;opacity:.7;margin:28px 0 8px}\
a{color:#4c8dff;text-decoration:none}a:hover{text-decoration:underline}\
li{margin:2px 0;list-style:none}ul{padding:0;margin:0}\
.note{opacity:.55;font-size:12px;margin-left:8px}.url{opacity:.5;font-size:12px;display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}\
form{margin:24px 0}input{width:100%;box-sizing:border-box;padding:12px 18px;font:inherit;border-radius:24px;border:1px solid #8884;background:transparent;color:inherit}\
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
    let anchor = if is_safe_href(&l.url) {
        format!("<a href=\"{}\">{}</a>", escape(&l.url), escape(label))
    } else {
        escape(label)
    };
    let note = if l.note.is_empty() {
        String::new()
    } else {
        format!("<span class=\"note\">{}</span>", escape(&l.note))
    };
    format!(
        "<li>{anchor}{note}<span class=\"url\">{}</span></li>",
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

pub fn not_found() -> String {
    page("Not found", &format!("<h1>Page not found</h1>{NAV}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str, title: &str) -> Link {
        Link {
            url: url.into(),
            title: title.into(),
            note: String::new(),
        }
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
}
