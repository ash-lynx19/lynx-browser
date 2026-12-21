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
- "low-mem" checkbox: hidden tabs get WebView2's low memory target, active tab
  goes back to normal. This is the A/B switch for the memory test.
- `window.open` from a page opens a new tab.
- Address bar input goes through `lynx_core::omnibox::normalize`.

## Checklist to record (copy results into an issue or this file)

1. **Startup:** time from launch to the UI strip visible, and to first page paint.
2. **Memory, tabs open:** open 10 tabs on varied sites. In PowerShell:
   `Get-Process msedgewebview2,lynx | Measure-Object WorkingSet64 -Sum`
   (Task Manager's "Memory" per process is a better measure of private memory;
   note which you used.) Record with low-mem off, then on, after ~60 s idle.
3. **Idle CPU:** same 10 tabs, 60 s idle, low-mem off vs on.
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
10. **Crash behavior:** kill a `msedgewebview2` renderer in Task Manager. What
    happens to the tab and the UI?

## Known limits of the spike

- UI is loaded from an inline string, not the planned `lynx://ui/` protocol, so
  the IPC trust boundary is not final.
- No tab suspend or discard yet, only the memory target. No persistence.
- Windows-only; `cargo run` on other systems prints a message and exits.
