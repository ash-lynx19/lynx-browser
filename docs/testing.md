# Trying Lynx v0.1 and what to report

Nothing in the app has been run by a human yet; CI only proves it compiles,
lints and passes the unit tests. Please try the list below and report what
fails, with the Windows version and WebView2 Runtime version
(`edge://version` in Edge, or Settings > Apps).

## Get it

GitHub > Actions > latest run on the branch > Artifacts > `lynx-windows-x64`
(contains `lynx.exe`). Requires Windows 10 or later and the WebView2 Runtime.
Windows SmartScreen may warn because the build is unsigned.

Your data lives in `%LOCALAPPDATA%\Lynx` (`lynx.db` for history, bookmarks and
session; `UserData` for cookies and site data). Delete the folder to reset.

## Checklist

**Basics**
1. Launch: does the window show the tab strip and the new tab page with a search box?
2. Search from the address bar and from the page; open a few sites; log in to one
   and confirm the login survives a restart.
3. Back, forward and reload buttons; the loading indicator on tabs; favicons.
4. Links that open new windows (`target=_blank`, `window.open`) open as tabs.
5. Downloads, PDFs, video playback, fullscreen, find in page (Ctrl+F), zoom
   (Ctrl + mouse wheel), DevTools (F12) all behave as in Edge.

**Shortcuts** (also try them while a web page has focus and while the address bar has focus)
Ctrl+T, Ctrl+W, Ctrl+Shift+T, Ctrl+L, Alt+D, F6, Ctrl+R, F5, Ctrl+Tab,
Ctrl+Shift+Tab, Ctrl+PageUp/PageDown, Ctrl+1..9, Alt+Left, Alt+Right, Ctrl+D,
Ctrl+H, Ctrl+Shift+O. Note any that do nothing or do something else.

**History, bookmarks, session**
6. Ctrl+D bookmarks a page (star turns gold); Ctrl+D again removes it.
7. `lynx://history` and `lynx://bookmarks` (type them in the address bar, or use
   the toolbar buttons) list your pages; links open.
8. Close the window with several tabs open and relaunch: the tabs come back,
   with only the active one loaded.

**Resource use** (the project's main goal; please record numbers)
9. Open 10 tabs on varied sites. In Task Manager, note total memory of Lynx and
   all `Microsoft Edge WebView2` processes, and idle CPU after 60 s.
10. Change the "policy" selector at the top right: off, default, aggressive.
    With aggressive, background tabs dim after ~5 s (suspended) and turn italic
    after ~1 min (discarded). Re-record memory. Click a discarded tab: how long
    until it is usable? Does a tab playing music survive?

**Known risks to look for**
- White flashes or stale frames when switching tabs or resizing.
- Google sign-in refusing to continue, and DRM video (Netflix, Disney+) failing.
- Shortcuts fighting with page shortcuts (Google Docs, GitHub, web terminals).
- A crashed page renderer (kill one in Task Manager): what do you see?

## Known limits in v0.1

- Discarded tabs reload their last URL (scroll position and form input are lost).
- Favicons are fetched from `<site>/favicon.ico`, so sites without one show none.
- No private windows, extensions, settings page, installer, or auto-update.
- No single-instance handling: a second copy shares the same data folder.
- The UI is loaded from an inline string, not a locked-down protocol yet.
