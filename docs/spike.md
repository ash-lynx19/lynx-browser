# WebView2 spike: how to run and what to record

The spike (`crates/lynx-app/src/spike.rs`) opens one window with a UI strip
(tabs, address bar) and content tabs as child WebViews. It exists to answer the
open questions from `docs/architecture.md` on real hardware before more is
built. It is throwaway code.

## Run

```
cargo run --release -p lynx-app
```

Requires Windows 10 or later and the WebView2 Runtime. User data goes to
`%LOCALAPPDATA%\Lynx\UserData`. Delete that folder to reset.

## What the spike does

- One shared WebView2 environment, so all WebViews use one browser process group.
- Two profiles in it: `lynx-ui` (browser UI) and `lynx-default` (web pages).
- Each tab is a child WebView; only the active tab is visible.
- "policy" selector (off / default / aggressive) runs `lynx_core::policy` every
  5 s. Hidden tabs first get WebView2's low memory target (shown dimmed), then
  are discarded (WebView dropped, shown dimmed and italic) and recreated when
  you click them. Tabs playing audio, or still loading, are never touched.
  - default: suspend after 1 min idle, discard after 30 min, keep 3 warm.
  - aggressive: suspend after 5 s, discard after 1 min, keep 1 warm. For testing.
  - off: nothing happens (the baseline for the memory test).
- `window.open` from a page opens a new tab.
- Address bar input goes through `lynx_core::omnibox::normalize`.

## Checklist to record (copy results into an issue or this file)

1. **Startup:** time from launch to the UI strip visible, and to first page paint.
2. **Memory, tabs open:** open 10 tabs on varied sites. In PowerShell:
   `Get-Process msedgewebview2,lynx | Measure-Object WorkingSet64 -Sum`
   (Task Manager's "Memory" per process is a better measure of private memory;
   note which you used.) Record with policy off, then aggressive, after ~90 s
   idle with 10 tabs open and one active.
3. **Idle CPU:** same 10 tabs, 60 s idle, policy off vs aggressive.
4. **Flicker:** switch between tabs quickly. Note any white flash, stale frame
   or mis-sized content. Resize the window while a tab is loading.
5. **Process count:** how many `msedgewebview2` processes exist for 1, 5 and 10 tabs.
6. **Google sign-in:** use the "Google sign-in" test page with a real account.
   Does it work, show a "browser not secure" error, or loop?
7. **DRM:** use the Widevine demo, then Netflix and YouTube (HD). Note which
   resolutions play and any DRM error.
8. **Keyboard:** Ctrl+T, Ctrl+W, Ctrl+L, F5, Ctrl+F do not yet work through the
   shell. Note what the page itself handles and what is missing.
9. **Popups and downloads:** `window.open`, a file download, a PDF.
10. **Discard and restore:** with aggressive policy, wait until background tabs
    are italic, then click one. How long until it is usable? Is scroll position
    or form input lost (expected for now)? Does a tab playing music survive?
11. **Crash behavior:** kill a `msedgewebview2` renderer in Task Manager. What
    happens to the tab and the UI?

## Known limits of the spike

- UI is loaded from an inline string, not the planned `lynx://ui/` protocol, so
  the IPC trust boundary is not final.
- A discarded tab reloads its last URL; scroll position, form input and
  history are lost. No persistence across restarts.
- WebView2's TrySuspend is not used yet, only the memory target and discard.
- Audio detection needs a recent WebView2 runtime; if it cannot be queried the
  tab is treated as audible and never discarded.
- Windows-only; `cargo run` on other systems prints a message and exits.
