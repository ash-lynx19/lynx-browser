# Lynx Browser architecture

Lynx is a browser shell on top of Microsoft WebView2 (Edge/Chromium). Page
rendering and compatibility are inherited from the runtime; the shell's job is
to keep memory and CPU low through tab policy and a lean UI.

## Decisions

| Topic | Decision |
|---|---|
| Language / stack | Rust, WebView2, `wry` + `tao` behind an internal `Engine` trait so raw `webview2-com` can replace `wry` where it lacks APIs |
| Browser UI | HTML/CSS UI in one dedicated WebView in the same environment, under a locked-down profile, served from an embedded `lynx://ui/` protocol |
| Minimum OS | Windows 10 or later (Windows 7/8 are unsupported by WebView2) |
| Extensions | Out of scope for v1 (WebView2 has extensions off by default) |
| Runtime | Evergreen WebView2 Runtime; no bundled Fixed Version |
| Instances | Single instance |
| Private windows | After v1 core (InPrivate profile) |
| License | MIT OR Apache-2.0 |
| Early risk spikes | Google sign-in and Widevine streaming are tested on Windows before the UI is built out |

## Tabs

One tab is one WebView2 controller. Only the active tab is visible. Tabs move
through `Active -> Background -> Suspended -> Discarded`; a discarded tab keeps
only its URL, title, favicon and scroll position. Chromium decides how many
renderer processes exist; they are not one per tab.

## Profiles and storage

One WebView2 environment (one user data folder, one browser process group) with
multiple profiles inside it: `default`, user profiles, a private (InPrivate)
profile and a locked-down `lynx-ui` profile. The folder lives under
`%LOCALAPPDATA%\Lynx\UserData`. Lynx's own data (history, bookmarks, settings,
session) is stored in SQLite, never in Chromium's files.

## Planned crates

- `lynx-core`: platform-free tab model and lifecycle state machine
- `lynx-app`: executable
- later: `lynx-engine`, `lynx-shell`, `lynx-policy`, `lynx-storage`,
  `lynx-profiles`, `lynx-update`

## Performance plan

Background tabs get a lower memory target, then idle tabs are suspended, then
the oldest or memory-pressured tabs are discarded. Microsoft advises using
either suspend/resume or the memory target per tab, not both. Session restore
is lazy. The native window appears before the WebView environment finishes
creating. Budgets and a benchmark harness come before tuning.

## Licensing notes

`wry`/`tao` are MIT/Apache-2.0; the WebView2 SDK is BSD-style; the WebView2
Runtime is a separate Microsoft redistributable whose license terms must be
reviewed before the first public release.
