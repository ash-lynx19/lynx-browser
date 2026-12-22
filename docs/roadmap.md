# Roadmap

## v0.1: first usable browser (implemented, awaiting hands-on testing)

Goal: something you can use for ordinary browsing every day, with the
low-resource tab policy on by default.

In scope:
- Tabs: open, close, switch, reorder-free strip, new tab page, `window.open` as tab
- Address bar with search, back / forward / reload, loading indicator
- Keyboard shortcuts: Ctrl+T, Ctrl+W, Ctrl+L, Ctrl+R / F5, Ctrl+Tab, Ctrl+Shift+Tab,
  Ctrl+1..9, Alt+Left, Alt+Right, Ctrl+D (bookmark), Ctrl+H (history)
- Persistent profile: cookies, logins and site data survive restarts
- Session restore: tabs reopen where you left them (discarded tabs load lazily)
- History and bookmarks (SQLite), shown on internal `lynx://` pages
- Background tab policy (suspend, then discard) on by default
- Downloads, popups, permission prompts, PDF viewer, find-in-page, zoom and
  DevTools through WebView2's built-in behavior
- Windows CI builds and a downloadable `lynx.exe`

Out of scope for v0.1: extensions, sync, private windows, password manager UI,
installer and auto-update, custom settings page, multi-window.

## v0.2
Private windows (InPrivate profile), settings page, installer (signed),
default-browser registration, tab drag-reorder, restore scroll position on
discard, ad/tracker blocking research.

## Later
Auto-update, accessibility audit, startup and memory benchmarks in CI, optional
extension research, localization.
