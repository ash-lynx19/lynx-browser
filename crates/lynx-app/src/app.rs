//! The Lynx browser shell (Windows only).
//!
//! One tao window holds a browser-UI WebView (tabs, address bar) and one child
//! WebView per tab. All WebViews share one WebView2 environment, with separate
//! profiles for the UI and for web pages. History, bookmarks and the session
//! live in SQLite (`lynx-storage`); internal `lynx://` pages are served by a
//! custom protocol.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lynx_core::internal;
use lynx_core::omnibox;
use lynx_core::pages::{self, Link};
use lynx_core::policy::{self, Action, PolicyConfig, TabInfo};
use lynx_core::shortcuts::{self, Modifiers, Shortcut};
use lynx_core::{TabId, TabState};
use lynx_storage::{Session, SessionTab, Store};
use tao::dpi::LogicalSize as WindowSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::WindowExtWindows;
use tao::window::{Fullscreen, Window, WindowBuilder};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2DownloadOperation, ICoreWebView2NavigationStartingEventArgs3, ICoreWebView2_4,
    ICoreWebView2_8, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
    COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
    COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
    COREWEBVIEW2_NAVIGATION_KIND_BACK_OR_FORWARD, COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT,
    COREWEBVIEW2_NAVIGATION_KIND_RELOAD,
};
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, BytesReceivedChangedEventHandler,
    ContainsFullScreenElementChangedEventHandler, DownloadStartingEventHandler,
    NavigationStartingEventHandler, SourceChangedEventHandler, StateChangedEventHandler,
};
use windows::Win32::Foundation::{HWND, SYSTEMTIME};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows_core::{Interface, BOOL, PWSTR};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

const UI_PROFILE: &str = "lynx-ui";
const CONTENT_PROFILE: &str = "lynx-default";
const UI_HEIGHT: f64 = 96.0;
/// Extra height of the browser UI while the downloads panel is open.
const DOWNLOAD_PANEL_HEIGHT: f64 = 150.0;
const TICK: Duration = Duration::from_secs(5);
const MAX_CLOSED_TABS: usize = 20;
const HISTORY_PAGE_LIMIT: usize = 500;

type SharedStore = Arc<Mutex<Store>>;

#[derive(Debug)]
enum UserEvent {
    /// Raw JSON message from the browser UI.
    Ui(String),
    Title(u64, String),
    /// Page load started (`true`) or finished (`false`) for a tab.
    Page(u64, bool, String),
    /// The page URL changed without a full load (single-page-app navigation).
    Source(u64, String),
    /// The page entered (`true`) or left (`false`) fullscreen.
    Fullscreen(u64, bool),
    /// A navigation started: `true` for a new page, `false` for a reload or a
    /// Back/Forward move (those do not count as new visits).
    VisitKind(u64, bool),
    /// A download started or changed its progress or state.
    Download(DownloadUpdate),
    NewTab(String),
    Shortcut(Shortcut),
}

/// One download, as tracked by the browser UI.
struct Download {
    id: u64,
    name: String,
    path: String,
    received: i64,
    /// `-1` when the server did not send a size.
    total: i64,
    /// `"progress"`, `"done"` or `"interrupted"`.
    state: &'static str,
}

/// A download update sent from a WebView2 event handler to the event loop.
#[derive(Debug, Clone)]
struct DownloadUpdate {
    id: u64,
    path: String,
    received: i64,
    total: i64,
    state: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PolicyMode {
    Off,
    Default,
    Aggressive,
}

impl PolicyMode {
    fn parse(s: &str) -> Self {
        match s {
            "off" => Self::Off,
            "aggressive" => Self::Aggressive,
            _ => Self::Default,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Default => "default",
            Self::Aggressive => "aggressive",
        }
    }

    fn config(self) -> Option<PolicyConfig> {
        match self {
            Self::Off => None,
            Self::Default => Some(PolicyConfig::default()),
            Self::Aggressive => Some(PolicyConfig {
                suspend_after: Duration::from_secs(5),
                discard_after: Duration::from_secs(60),
                keep_warm: 1,
            }),
        }
    }
}

struct Tab {
    id: u64,
    /// `None` while the tab is discarded.
    view: Option<WebView>,
    state: TabState,
    title: String,
    url: String,
    loading: bool,
    fullscreen: bool,
    /// Whether the load now running counts as a new history visit.
    count_visit: bool,
    /// The next load is a Reload, Back or Forward started by the browser UI;
    /// it must not add a history visit.
    skip_visit: bool,
    last_active: Instant,
}

/// A tab closed by the user, kept so Ctrl+Shift+T can reopen it.
struct ClosedTab {
    url: String,
    title: String,
    /// Position in the tab strip when it was closed.
    index: usize,
}

struct Browser {
    window: Window,
    ui: WebView,
    store: SharedStore,
    tabs: Vec<Tab>,
    active: Option<u64>,
    next_id: u64,
    policy: PolicyMode,
    /// Whether the OS window is in borderless fullscreen for a page.
    window_fullscreen: bool,
    downloads: Vec<Download>,
    downloads_open: bool,
    /// Last user-visible error, shown as a small banner in the browser UI.
    error: Option<String>,
    /// Recently closed tabs, newest last.
    closed: Vec<ClosedTab>,
    /// Set when the user closes the last tab: the window must exit instead of
    /// opening a replacement tab.
    quit: bool,
    proxy: EventLoopProxy<UserEvent>,
    // Kept alive for the lifetime of the UI webview.
    _context: WebContext,
}

fn warn<T, E: std::fmt::Display>(what: &str, result: Result<T, E>) {
    if let Err(e) = result {
        eprintln!("lynx: {what} failed: {e}");
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn lynx_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Lynx")
}

fn content_size(window: &Window) -> (f64, f64) {
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    (size.width, size.height)
}

/// Formats a Unix time as local date and time, e.g. `2026-12-23 20:32`.
fn format_local_time(unix: i64) -> String {
    let (year, month, day, hour, minute, second) = pages::utc_parts(unix);
    let utc = SYSTEMTIME {
        wYear: year as u16,
        wMonth: month,
        wDayOfWeek: 0,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        wSecond: second,
        wMilliseconds: 0,
    };
    // SAFETY: `local` is a valid out-pointer for the call.
    let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let converted = unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) };
    if converted.is_ok() {
        pages::format_time((
            local.wYear as i32,
            local.wMonth,
            local.wDay,
            local.wHour,
            local.wMinute,
            local.wSecond,
        ))
    } else {
        pages::format_time((year, month, day, hour, minute, second))
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(w.max(1.0), h.max(1.0)).into(),
    }
}

fn state_name(state: TabState) -> &'static str {
    match state {
        TabState::Active => "active",
        TabState::Background => "background",
        TabState::Suspended => "suspended",
        TabState::Discarded => "discarded",
    }
}

/// Runs `f` against the shared store, logging (not propagating) failures.
fn with_store<T>(
    store: &SharedStore,
    f: impl FnOnce(&mut Store) -> lynx_storage::Result<T>,
) -> Option<T> {
    let mut guard = store.lock().ok()?;
    match f(&mut guard) {
        Ok(value) => Some(value),
        Err(e) => {
            eprintln!("lynx: storage error: {e}");
            None
        }
    }
}

/// Whether the page is playing audio. Errs on the side of "yes" so a tab we
/// cannot inspect (older runtime) is never discarded by mistake.
fn is_audible(view: &WebView) -> bool {
    let Ok(webview8) = view.webview().cast::<ICoreWebView2_8>() else {
        return true;
    };
    let mut playing = BOOL(0);
    // SAFETY: `playing` is a valid out-pointer for the duration of the call.
    match unsafe { webview8.IsDocumentPlayingAudio(&mut playing) } {
        Ok(()) => playing.as_bool(),
        Err(_) => true,
    }
}

fn key_down(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    // SAFETY: GetKeyState has no preconditions.
    (unsafe { GetKeyState(i32::from(vk.0)) } as u16 & 0x8000) != 0
}

/// Routes browser shortcuts to the app even while a web page has keyboard
/// focus. Runs in the trusted host, so pages cannot fake or observe it.
fn install_shortcuts(view: &WebView, proxy: EventLoopProxy<UserEvent>) {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
        // SAFETY: valid out-pointers for the duration of each call.
        unsafe { args.KeyEventKind(&mut kind)? };
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
            && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
        {
            return Ok(());
        }
        let mut vk = 0u32;
        unsafe { args.VirtualKey(&mut vk)? };
        let mods = Modifiers {
            ctrl: key_down(VK_CONTROL),
            shift: key_down(VK_SHIFT),
            alt: key_down(VK_MENU),
        };
        if let Some(shortcut) = shortcuts::from_key(vk, mods) {
            unsafe { args.SetHandled(true)? };
            let _ = proxy.send_event(UserEvent::Shortcut(shortcut));
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler and token outlive the call; the controller is alive.
    warn("install shortcuts", unsafe {
        view.controller()
            .add_AcceleratorKeyPressed(&handler, &mut token)
    });
}

/// Subscribes to WebView2 events that wry does not expose: URL changes made
/// without a page load (single-page apps) and fullscreen element changes.
fn install_page_hooks(view: &WebView, id: u64, proxy: EventLoopProxy<UserEvent>) {
    let webview = view.webview();

    let p_source = proxy.clone();
    let source_handler = SourceChangedEventHandler::create(Box::new(move |webview, args| {
        let Some(webview) = webview else {
            return Ok(());
        };
        // A new-document source change is a normal page load: the page-load
        // events update the URL and record the visit. Only same-document
        // changes (single-page apps) are handled here.
        if let Some(args) = args {
            let mut new_document = BOOL(0);
            // SAFETY: `new_document` is a valid out-pointer for the call.
            if unsafe { args.IsNewDocument(&mut new_document) }.is_ok() && new_document.as_bool() {
                return Ok(());
            }
        }
        let mut uri = PWSTR::null();
        // SAFETY: `uri` is a valid out-pointer for the duration of the call.
        unsafe { webview.Source(&mut uri)? };
        let url = take_pwstr(uri);
        if !url.is_empty() {
            let _ = p_source.send_event(UserEvent::Source(id, url));
        }
        Ok(())
    }));
    let mut token = 0i64;
    warn("install source handler", unsafe {
        webview.add_SourceChanged(&source_handler, &mut token)
    });

    let p_fullscreen = proxy.clone();
    let fullscreen_handler =
        ContainsFullScreenElementChangedEventHandler::create(Box::new(move |webview, _args| {
            let Some(webview) = webview else {
                return Ok(());
            };
            let mut fullscreen = BOOL(0);
            // SAFETY: `fullscreen` is a valid out-pointer for the call.
            unsafe { webview.ContainsFullScreenElement(&mut fullscreen)? };
            let _ = p_fullscreen.send_event(UserEvent::Fullscreen(id, fullscreen.as_bool()));
            Ok(())
        }));
    let mut token = 0i64;
    warn("install fullscreen handler", unsafe {
        webview.add_ContainsFullScreenElementChanged(&fullscreen_handler, &mut token)
    });

    // Only a new document counts as a history visit; reloads and Back/Forward
    // moves do not increase the visit count.
    let starting_handler =
        NavigationStartingEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut count = true;
            if let Ok(args3) = args.cast::<ICoreWebView2NavigationStartingEventArgs3>() {
                let mut kind = COREWEBVIEW2_NAVIGATION_KIND_NEW_DOCUMENT;
                // SAFETY: `kind` is a valid out-pointer for the call.
                if unsafe { args3.NavigationKind(&mut kind) }.is_ok() {
                    count = kind.0 != COREWEBVIEW2_NAVIGATION_KIND_RELOAD.0
                        && kind.0 != COREWEBVIEW2_NAVIGATION_KIND_BACK_OR_FORWARD.0;
                }
            }
            let _ = proxy.send_event(UserEvent::VisitKind(id, count));
            Ok(())
        }));
    let mut token = 0i64;
    warn("install navigation starting handler", unsafe {
        webview.add_NavigationStarting(&starting_handler, &mut token)
    });
}

/// Subscribes to WebView2 download events so the browser UI can show progress
/// and a way to open the folder of a finished download.
fn install_download_handler(view: &WebView, proxy: EventLoopProxy<UserEvent>) {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    let Ok(webview4) = view.webview().cast::<ICoreWebView2_4>() else {
        return;
    };
    let handler = DownloadStartingEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: the event arguments belong to this callback; the operation
        // outlives it and is kept alive by the handlers below.
        let operation = unsafe { args.DownloadOperation()? };
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let _ = proxy.send_event(UserEvent::Download(read_download(id, &operation)));

        let p_bytes = proxy.clone();
        let bytes_handler =
            BytesReceivedChangedEventHandler::create(Box::new(move |operation, _| {
                let Some(operation) = operation else {
                    return Ok(());
                };
                let _ = p_bytes.send_event(UserEvent::Download(read_download(id, &operation)));
                Ok(())
            }));
        let mut token = 0i64;
        warn("download progress handler", unsafe {
            operation.add_BytesReceivedChanged(&bytes_handler, &mut token)
        });

        let p_state = proxy.clone();
        let state_handler = StateChangedEventHandler::create(Box::new(move |operation, _| {
            let Some(operation) = operation else {
                return Ok(());
            };
            let _ = p_state.send_event(UserEvent::Download(read_download(id, &operation)));
            Ok(())
        }));
        let mut token = 0i64;
        warn("download state handler", unsafe {
            operation.add_StateChanged(&state_handler, &mut token)
        });
        Ok(())
    }));
    let mut token = 0i64;
    warn("install download handler", unsafe {
        webview4.add_DownloadStarting(&handler, &mut token)
    });
}

fn read_download(id: u64, operation: &ICoreWebView2DownloadOperation) -> DownloadUpdate {
    let mut path = PWSTR::null();
    // SAFETY: `path` is a valid out-pointer for the call.
    let path = match unsafe { operation.ResultFilePath(&mut path) } {
        Ok(()) => take_pwstr(path),
        Err(_) => String::new(),
    };
    let mut received = 0i64;
    let mut total = -1i64;
    let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
    // SAFETY: all three are valid out-pointers for the calls.
    unsafe {
        let _ = operation.BytesReceived(&mut received);
        let _ = operation.TotalBytesToReceive(&mut total);
        let _ = operation.State(&mut state);
    }
    let state = if state.0 == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED.0 {
        "done"
    } else if state.0 == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED.0 {
        "interrupted"
    } else {
        "progress"
    };
    DownloadUpdate {
        id,
        path,
        received,
        total,
        state,
    }
}

fn serve_internal(
    store: &SharedStore,
    uri: &wry::http::Uri,
) -> wry::http::Response<Cow<'static, [u8]>> {
    let path = uri.path();
    let query = uri.query().unwrap_or_default();

    let history_links = |limit: usize, with_actions: bool| -> Vec<Link> {
        with_store(store, |s| s.recent_history(limit))
            .unwrap_or_default()
            .into_iter()
            .map(|h| {
                let mut link =
                    Link::new(h.url.clone(), h.title).with_time(format_local_time(h.last_visit));
                if h.visit_count > 1 {
                    link = link.with_note(format!("{} visits", h.visit_count));
                }
                if with_actions {
                    link = link.with_delete(pages::action_url("history/delete", &h.url));
                }
                link
            })
            .collect()
    };
    let bookmark_links = |with_actions: bool| -> Vec<Link> {
        with_store(store, |s| s.bookmarks())
            .unwrap_or_default()
            .into_iter()
            .map(|b| {
                let mut link = Link::new(b.url.clone(), b.title);
                if with_actions {
                    link = link.with_delete(pages::action_url("bookmarks/delete", &b.url));
                }
                link
            })
            .collect()
    };

    let (status, html) = match path {
        "/" | "/newtab" => {
            let mut bookmarks = bookmark_links(false);
            bookmarks.truncate(8);
            (200, pages::new_tab(&bookmarks, &history_links(8, false)))
        }
        "/history" => (
            200,
            pages::history(&history_links(HISTORY_PAGE_LIMIT, true)),
        ),
        "/bookmarks" => (200, pages::bookmarks(&bookmark_links(true))),
        "/history/delete" | "/bookmarks/delete" => {
            let target = query
                .split('&')
                .find_map(|pair| pair.strip_prefix("url="))
                .and_then(pages::decode_query);
            if let Some(url) = target {
                if path == "/history/delete" {
                    with_store(store, |s| s.remove_history(&url));
                } else {
                    with_store(store, |s| s.remove_bookmark(&url));
                }
            }
            let back = if path == "/history/delete" {
                "history"
            } else {
                "bookmarks"
            };
            (200, pages::redirect_back(back))
        }
        _ => (404, pages::not_found()),
    };
    wry::http::Response::builder()
        .status(status)
        .header("Content-Type", "text/html; charset=utf-8")
        .header("Content-Security-Policy", pages::CSP)
        .header("X-Frame-Options", "DENY")
        .header("Cache-Control", "no-store")
        .body(Cow::Owned(html.into_bytes()))
        .unwrap_or_default()
}

impl Browser {
    /// Height of the browser UI: the toolbar always, plus the downloads panel
    /// while it is open. The page area starts below it.
    fn ui_height(&self) -> f64 {
        UI_HEIGHT
            + if self.downloads_open {
                DOWNLOAD_PANEL_HEIGHT
            } else {
                0.0
            }
    }

    fn layout(&mut self) {
        let (w, h) = content_size(&self.window);
        // A fullscreen page takes the whole screen and covers the browser UI.
        let fullscreen = self.active_tab().is_some_and(|t| t.fullscreen);
        if fullscreen != self.window_fullscreen {
            self.window_fullscreen = fullscreen;
            if fullscreen {
                self.window
                    .set_fullscreen(Some(Fullscreen::Borderless(None)));
            } else {
                self.window.set_fullscreen(None);
            }
        }
        if fullscreen {
            warn("hide ui", self.ui.set_visible(false));
            if let Some(view) = self.active_view() {
                warn("tab bounds", view.set_bounds(rect(0.0, 0.0, w, h)));
            }
            return;
        }
        warn("show ui", self.ui.set_visible(true));
        let ui_height = self.ui_height();
        warn(
            "ui bounds",
            self.ui.set_bounds(rect(0.0, 0.0, w, ui_height)),
        );
        if let Some(view) = self.active_view() {
            warn(
                "tab bounds",
                view.set_bounds(rect(0.0, ui_height, w, h - ui_height)),
            );
        }
    }

    fn create_view(&self, id: u64, url: &str) -> wry::Result<WebView> {
        let (w, h) = content_size(&self.window);
        let ui_height = self.ui_height();
        let (p_window, p_title, p_load) =
            (self.proxy.clone(), self.proxy.clone(), self.proxy.clone());
        let store = Arc::clone(&self.store);
        let view = WebViewBuilder::new()
            // Share the UI webview's environment: one browser process group.
            .with_environment(self.ui.environment())
            .with_profile_name(CONTENT_PROFILE)
            .with_bounds(rect(0.0, ui_height, w, h - ui_height))
            .with_custom_protocol("lynx".to_string(), move |_id, request| {
                serve_internal(&store, request.uri())
            })
            .with_url(url)
            .with_new_window_req_handler(move |target, _features| {
                let _ = p_window.send_event(UserEvent::NewTab(target));
                NewWindowResponse::Deny
            })
            .with_document_title_changed_handler(move |title| {
                let _ = p_title.send_event(UserEvent::Title(id, title));
            })
            .with_on_page_load_handler(move |event, url| {
                let started = matches!(event, PageLoadEvent::Started);
                let _ = p_load.send_event(UserEvent::Page(id, started, url));
            })
            .build_as_child(&self.window)?;
        install_shortcuts(&view, self.proxy.clone());
        install_page_hooks(&view, id, self.proxy.clone());
        install_download_handler(&view, self.proxy.clone());
        Ok(view)
    }

    fn new_tab(&mut self, input: &str) {
        let id = self.next_id;
        self.next_id += 1;
        let url = omnibox::normalize(input);
        match self.create_view(id, &url) {
            Ok(view) => {
                self.tabs.push(Tab {
                    id,
                    view: Some(view),
                    state: TabState::Background,
                    title: String::new(),
                    url,
                    loading: true,
                    fullscreen: false,
                    count_visit: true,
                    skip_visit: false,
                    last_active: Instant::now(),
                });
                self.activate(id);
            }
            Err(e) => eprintln!("lynx: creating tab failed: {e}"),
        }
    }

    /// Reopens a closed tab at the position it had in the tab strip.
    fn reopen_tab(&mut self, closed: ClosedTab) {
        let id = self.next_id;
        self.next_id += 1;
        let url = omnibox::normalize(&closed.url);
        match self.create_view(id, &url) {
            Ok(view) => {
                let index = closed.index.min(self.tabs.len());
                self.tabs.insert(
                    index,
                    Tab {
                        id,
                        view: Some(view),
                        state: TabState::Background,
                        title: closed.title,
                        url,
                        loading: true,
                        fullscreen: false,
                        count_visit: true,
                        skip_visit: false,
                        last_active: Instant::now(),
                    },
                );
                self.activate(id);
            }
            Err(e) => {
                eprintln!("lynx: reopening tab failed: {e}");
                self.error = Some(format!("Could not reopen the tab: {e}"));
                // Keep it so the user can try again.
                self.closed.push(closed);
                self.push_state();
            }
        }
    }

    /// Adds a tab without creating its WebView; it loads when first selected.
    fn add_discarded_tab(&mut self, url: String, title: String) {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab {
            id,
            view: None,
            state: TabState::Discarded,
            title,
            url,
            loading: false,
            fullscreen: false,
            count_visit: true,
            skip_visit: false,
            last_active: Instant::now(),
        });
    }

    fn activate(&mut self, id: u64) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        // Recreate the WebView of a discarded tab on demand.
        if self.tabs[pos].view.is_none() {
            let url = self.tabs[pos].url.clone();
            match self.create_view(id, &url) {
                Ok(view) => {
                    self.tabs[pos].view = Some(view);
                    self.tabs[pos].loading = true;
                }
                Err(e) => {
                    eprintln!("lynx: restoring tab failed: {e}");
                    // Tell the user instead of leaving the tab dimmed with no
                    // explanation.
                    self.error = Some(format!("Could not reopen the tab: {e}"));
                    self.push_state();
                    return;
                }
            }
        }
        self.active = Some(id);
        self.error = None;
        let now = Instant::now();
        let (w, h) = content_size(&self.window);
        let ui_height = self.ui_height();
        for tab in &mut self.tabs {
            if tab.id == id {
                tab.state = TabState::Active;
                if let Some(view) = &tab.view {
                    warn("show", view.set_visible(true));
                    warn(
                        "bounds",
                        view.set_bounds(rect(0.0, ui_height, w, h - ui_height)),
                    );
                    warn(
                        "memory level",
                        view.set_memory_usage_level(MemoryUsageLevel::Normal),
                    );
                    warn("focus", view.focus());
                }
            } else {
                if tab.state == TabState::Active {
                    tab.state = TabState::Background;
                    tab.last_active = now;
                }
                // A hidden page leaves fullscreen; do not keep a stale flag.
                tab.fullscreen = false;
                if let Some(view) = &tab.view {
                    warn("hide", view.set_visible(false));
                }
            }
        }
        self.layout();
        self.update_window_title();
        self.push_state();
        self.save_session();
    }

    fn close_tab(&mut self, id: u64) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        // Dropping the WebView closes its controller.
        let tab = self.tabs.remove(pos);
        if self.tabs.is_empty() {
            // Closing the final tab closes the window. The empty session is
            // saved so the next launch starts with a fresh new tab page.
            self.active = None;
            self.quit = true;
            self.save_session();
            return;
        }
        if !tab.url.is_empty() && tab.url != "about:blank" {
            self.closed.push(ClosedTab {
                url: tab.url,
                title: tab.title,
                index: pos,
            });
            if self.closed.len() > MAX_CLOSED_TABS {
                self.closed.remove(0);
            }
        }
        if self.active == Some(id) {
            let next = self.tabs[pos.min(self.tabs.len() - 1)].id;
            self.activate(next);
        } else {
            self.push_state();
            self.save_session();
        }
    }

    fn active_tab(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| Some(t.id) == self.active)
    }

    fn active_view(&self) -> Option<&WebView> {
        self.active_tab().and_then(|t| t.view.as_ref())
    }

    fn update_window_title(&self) {
        let title = match self.active_tab() {
            Some(t) if !t.title.is_empty() => format!("{} - Lynx", t.title),
            _ => "Lynx".to_string(),
        };
        self.window.set_title(&title);
    }

    fn save_session(&self) {
        let mut active = 0;
        let mut tabs = Vec::new();
        for tab in &self.tabs {
            if tab.url.is_empty() || tab.url == "about:blank" {
                continue;
            }
            if Some(tab.id) == self.active {
                active = tabs.len();
            }
            tabs.push(SessionTab {
                url: tab.url.clone(),
                title: tab.title.clone(),
            });
        }
        with_store(&self.store, |s| s.save_session(&Session { tabs, active }));
    }

    /// Opens the saved session (lazily: only the active tab gets a WebView),
    /// or a new tab page on first run.
    fn restore_session(&mut self) {
        let session = with_store(&self.store, |s| s.load_session()).unwrap_or_default();
        if session.tabs.is_empty() {
            self.new_tab(&internal::internal_url("newtab"));
            return;
        }
        for (i, tab) in session.tabs.into_iter().enumerate() {
            if i == session.active {
                self.new_tab(&tab.url);
            } else {
                self.add_discarded_tab(tab.url, tab.title);
            }
        }
        // The active tab was created mid-loop; make sure it is selected.
        if let Some(id) = self.active {
            self.activate(id);
        }
    }

    /// Runs the background-tab policy and applies its decisions.
    fn tick(&mut self) {
        let Some(cfg) = self.policy.config() else {
            return;
        };
        let now = Instant::now();
        let infos: Vec<TabInfo> = self
            .tabs
            .iter()
            .map(|t| TabInfo {
                id: TabId(t.id),
                state: t.state,
                idle: now.saturating_duration_since(t.last_active),
                audible: t.view.as_ref().is_some_and(is_audible),
                busy: t.loading,
                pinned: false,
            })
            .collect();

        let actions = policy::evaluate(&cfg, &infos);
        if actions.is_empty() {
            return;
        }
        for action in actions {
            match action {
                Action::Suspend(TabId(id)) => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                        if let Some(view) = &tab.view {
                            warn(
                                "suspend",
                                view.set_memory_usage_level(MemoryUsageLevel::Low),
                            );
                        }
                        tab.state = TabState::Suspended;
                    }
                }
                Action::Discard(TabId(id)) => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                        // Dropping the WebView frees its renderer resources.
                        tab.view = None;
                        tab.state = TabState::Discarded;
                    }
                }
            }
        }
        self.push_state();
    }

    /// Whether the periodic tick has any work to look at.
    fn needs_tick(&self) -> bool {
        self.policy != PolicyMode::Off
            && self
                .tabs
                .iter()
                .any(|t| matches!(t.state, TabState::Background | TabState::Suspended))
    }

    fn set_policy(&mut self, mode: PolicyMode) {
        self.policy = mode;
        if mode == PolicyMode::Off {
            // Undo suspension; discarded tabs come back when next activated.
            for tab in &mut self.tabs {
                if tab.state == TabState::Suspended {
                    if let Some(view) = &tab.view {
                        warn(
                            "memory level",
                            view.set_memory_usage_level(MemoryUsageLevel::Normal),
                        );
                    }
                    tab.state = TabState::Background;
                }
            }
        }
        self.push_state();
    }

    fn toggle_bookmark(&mut self) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if !internal::is_recordable(&tab.url) {
            return;
        }
        let (url, title) = (tab.url.clone(), tab.title.clone());
        with_store(&self.store, |s| {
            if s.is_bookmarked(&url)? {
                s.remove_bookmark(&url)
            } else {
                s.add_bookmark(&url, &title, now_unix())
            }
        });
        self.push_state();
    }

    fn focus_address(&self) {
        warn("focus ui", self.ui.focus());
        warn(
            "focus address",
            self.ui
                .evaluate_script("window.lynxFocusAddress && window.lynxFocusAddress()"),
        );
    }

    /// Marks the next load of the active tab as a Reload, Back or Forward move
    /// so it does not add a history visit.
    fn skip_active_visit(&mut self) {
        if let Some(tab) = self
            .active
            .and_then(|id| self.tabs.iter_mut().find(|t| t.id == id))
        {
            tab.skip_visit = true;
        }
    }

    fn cycle_tab(&mut self, step: isize) {
        let Some(pos) = self.tabs.iter().position(|t| Some(t.id) == self.active) else {
            return;
        };
        let len = self.tabs.len() as isize;
        let next = (pos as isize + step).rem_euclid(len) as usize;
        let id = self.tabs[next].id;
        self.activate(id);
    }

    fn goto_tab(&mut self, index: usize) {
        if let Some(tab) = self.tabs.get(index) {
            let id = tab.id;
            self.activate(id);
        }
    }

    fn handle_shortcut(&mut self, shortcut: Shortcut) {
        match shortcut {
            Shortcut::NewTab => {
                self.new_tab(&internal::internal_url("newtab"));
                self.focus_address();
            }
            Shortcut::CloseTab => {
                if let Some(id) = self.active {
                    self.close_tab(id);
                }
            }
            Shortcut::ReopenClosedTab => {
                if let Some(closed) = self.closed.pop() {
                    self.reopen_tab(closed);
                }
            }
            Shortcut::OpenDownloads => {
                self.downloads_open = !self.downloads_open;
                self.layout();
                self.push_state();
            }
            Shortcut::FocusAddress => self.focus_address(),
            Shortcut::Reload => {
                self.skip_active_visit();
                if let Some(view) = self.active_view() {
                    warn("reload", view.reload());
                }
            }
            Shortcut::NextTab => self.cycle_tab(1),
            Shortcut::PrevTab => self.cycle_tab(-1),
            Shortcut::GoToTab(n) => self.goto_tab(usize::from(n).saturating_sub(1)),
            Shortcut::LastTab => self.goto_tab(self.tabs.len().saturating_sub(1)),
            Shortcut::Back => {
                // WebView2 reports a script history.back() as a normal new page,
                // so the app marks the move itself.
                self.skip_active_visit();
                if let Some(view) = self.active_view() {
                    warn("back", view.evaluate_script("history.back()"));
                }
            }
            Shortcut::Forward => {
                self.skip_active_visit();
                if let Some(view) = self.active_view() {
                    warn("forward", view.evaluate_script("history.forward()"));
                }
            }
            Shortcut::ToggleBookmark => self.toggle_bookmark(),
            Shortcut::ShowHistory => self.new_tab(&internal::internal_url("history")),
            Shortcut::ShowBookmarks => self.new_tab(&internal::internal_url("bookmarks")),
        }
    }

    fn push_state(&self) {
        let active_url = self.active_tab().map(|t| t.url.clone()).unwrap_or_default();
        let can_bookmark = internal::is_recordable(&active_url);
        let bookmarked = can_bookmark
            && with_store(&self.store, |s| s.is_bookmarked(&active_url)).unwrap_or(false);

        let tabs: Vec<_> = self
            .tabs
            .iter()
            .map(|t| {
                let url = internal::to_display(&t.url);
                let title = if t.title.is_empty() { &url } else { &t.title };
                serde_json::json!({
                    "id": t.id,
                    "title": title,
                    "url": url,
                    "icon": internal::favicon_url(&t.url),
                    "state": state_name(t.state),
                    "loading": t.loading,
                })
            })
            .collect();
        let downloads: Vec<_> = self
            .downloads
            .iter()
            .map(|d| {
                serde_json::json!({
                    "id": d.id,
                    "name": d.name,
                    "path": d.path,
                    "received": d.received,
                    "total": d.total,
                    "state": d.state,
                })
            })
            .collect();
        let state = serde_json::json!({
            "tabs": tabs,
            "active": self.active,
            "policy": self.policy.name(),
            "bookmarked": bookmarked,
            "canBookmark": can_bookmark,
            "downloads": downloads,
            "downloadsOpen": self.downloads_open,
            "error": self.error.clone().unwrap_or_default(),
        });
        warn(
            "ui update",
            self.ui
                .evaluate_script(&format!("window.lynxState({state})")),
        );
    }

    fn handle_ui_message(&mut self, raw: &str) {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(raw) else {
            return;
        };
        let id = msg["id"].as_u64();
        match msg["cmd"].as_str().unwrap_or_default() {
            "ready" => {
                if self.tabs.is_empty() {
                    self.restore_session();
                } else {
                    self.push_state();
                }
            }
            "new" => self.new_tab(msg["url"].as_str().unwrap_or("lynx://newtab")),
            "switch" => {
                if let Some(id) = id {
                    self.activate(id);
                }
            }
            "close" => {
                if let Some(id) = id {
                    self.close_tab(id);
                }
            }
            "nav" => {
                let Some(input) = msg["url"].as_str() else {
                    return;
                };
                let url = omnibox::normalize(input);
                // Show the new URL right away only for schemes that WebView2
                // does not report in its page events (data:, about:). Other
                // URLs come back from the load events; a URL that turns out to
                // be a download never loads, so the old page stays shown.
                let opaque = url.starts_with("data:") || url.starts_with("about:");
                if let Some(tab) = self
                    .active
                    .and_then(|id| self.tabs.iter_mut().find(|t| t.id == id))
                {
                    if opaque {
                        tab.url = url.clone();
                    }
                    tab.loading = true;
                    tab.skip_visit = false;
                }
                self.error = None;
                if let Some(view) = self.active_view() {
                    if let Err(e) = view.load_url(&url) {
                        eprintln!("lynx: navigate failed: {e}");
                        self.error = Some(format!("Could not open {input}: {e}"));
                        if let Some(tab) = self
                            .active
                            .and_then(|id| self.tabs.iter_mut().find(|t| t.id == id))
                        {
                            tab.loading = false;
                        }
                    }
                }
                self.push_state();
                self.save_session();
            }
            "downloads" => {
                self.downloads_open = msg["open"].as_bool().unwrap_or(!self.downloads_open);
                self.layout();
                self.push_state();
            }
            "reveal" => {
                let Some(download) = id.and_then(|id| self.downloads.iter().find(|d| d.id == id))
                else {
                    return;
                };
                let folder = Path::new(&download.path)
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default();
                if !folder.as_os_str().is_empty() {
                    if let Err(e) = std::process::Command::new("explorer.exe")
                        .arg(&folder)
                        .spawn()
                    {
                        eprintln!("lynx: opening download folder failed: {e}");
                    }
                }
            }
            "back" => self.handle_shortcut(Shortcut::Back),
            "forward" => self.handle_shortcut(Shortcut::Forward),
            "reload" => self.handle_shortcut(Shortcut::Reload),
            "bookmark" => self.toggle_bookmark(),
            "policy" => {
                self.set_policy(PolicyMode::parse(msg["mode"].as_str().unwrap_or("default")));
            }
            _ => {}
        }
    }

    fn handle_user_event(&mut self, event: UserEvent) {
        match event {
            UserEvent::Ui(raw) => self.handle_ui_message(&raw),
            UserEvent::NewTab(url) => self.new_tab(&url),
            UserEvent::Shortcut(shortcut) => self.handle_shortcut(shortcut),
            UserEvent::Title(id, title) => {
                // WebView2 does not fire a title event when the title stays the
                // same, and an empty title must never erase a known one.
                if title.trim().is_empty() {
                    return;
                }
                let mut url = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.title = title.clone();
                    url = Some(tab.url.clone());
                }
                if let Some(url) = url {
                    if internal::is_recordable(&url) {
                        with_store(&self.store, |s| s.update_title(&url, &title));
                    }
                    self.update_window_title();
                    self.push_state();
                    self.save_session();
                }
            }
            UserEvent::Page(id, started, url) => {
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
                    return;
                };
                // Some schemes (data:, about:) give no URL in these events;
                // keep the URL we already know then.
                if !url.is_empty() {
                    tab.url = url;
                }
                let url = tab.url.clone();
                tab.loading = started;
                // Keep the old title while the new page loads. WebView2 does
                // not fire DocumentTitleChanged when the title does not change,
                // so the title is read again when the load finishes.
                let title = tab.title.clone();
                if !started {
                    // Reloads and Back/Forward moves are not new visits.
                    if tab.count_visit && !tab.skip_visit && internal::is_recordable(&url) {
                        with_store(&self.store, |s| s.record_visit(&url, &title, now_unix()));
                    }
                    tab.count_visit = true;
                    tab.skip_visit = false;
                }
                let view = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| t.view.as_ref());
                if !started {
                    if let Some(view) = view {
                        let proxy = self.proxy.clone();
                        warn(
                            "read title",
                            view.evaluate_script_with_callback("document.title", move |json| {
                                if let Ok(title) = serde_json::from_str::<String>(&json) {
                                    if !title.trim().is_empty() {
                                        let _ = proxy.send_event(UserEvent::Title(id, title));
                                    }
                                }
                            }),
                        );
                    }
                }
                self.update_window_title();
                self.push_state();
                if !started {
                    self.save_session();
                }
            }
            UserEvent::Source(id, url) => {
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
                    return;
                };
                if tab.url == url || url.is_empty() {
                    return;
                }
                tab.url = url.clone();
                // Only same-document changes reach here, so this is a
                // single-page app navigation and counts as a new visit.
                if internal::is_recordable(&url) {
                    let title = tab.title.clone();
                    with_store(&self.store, |s| s.record_visit(&url, &title, now_unix()));
                }
                self.update_window_title();
                self.push_state();
                self.save_session();
            }
            UserEvent::Fullscreen(id, fullscreen) => {
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
                    return;
                };
                tab.fullscreen = fullscreen;
                if self.active == Some(id) {
                    self.layout();
                }
            }
            UserEvent::VisitKind(id, count) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.count_visit = count;
                }
            }
            UserEvent::Download(update) => self.handle_download(update),
        }
    }

    fn handle_download(&mut self, update: DownloadUpdate) {
        let path = update.path.clone();
        let name = Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| path.clone());
        let download = Download {
            id: update.id,
            name,
            path,
            received: update.received,
            total: update.total,
            state: update.state,
        };
        let is_new = !self.downloads.iter().any(|d| d.id == download.id);
        if let Some(existing) = self.downloads.iter_mut().find(|d| d.id == download.id) {
            *existing = download;
        } else {
            self.downloads.push(download);
        }
        if is_new {
            // Show the panel so a new download is visible right away.
            self.downloads_open = true;
            self.layout();
        }
        self.push_state();
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let dir = lynx_dir();
    let store: SharedStore = Arc::new(Mutex::new(Store::open(&dir.join("lynx.db"))?));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Lynx")
        .with_inner_size(WindowSize::new(1280.0, 800.0))
        .build(&event_loop)?;

    // Keep the native title bar dark so it matches the dark browser chrome,
    // whatever the Windows app theme is.
    let dark = BOOL(1);
    // SAFETY: the window handle is valid and `dark` outlives the call.
    warn("dark title bar", unsafe {
        DwmSetWindowAttribute(
            HWND(window.hwnd() as *mut std::ffi::c_void),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast(),
            std::mem::size_of::<BOOL>() as u32,
        )
    });

    let mut context = WebContext::new(Some(dir.join("UserData")));
    let (w, _) = content_size(&window);
    let ui_proxy = proxy.clone();
    let ui = WebViewBuilder::new_with_web_context(&mut context)
        .with_profile_name(UI_PROFILE)
        .with_bounds(rect(0.0, 0.0, w, UI_HEIGHT))
        .with_html(include_str!("ui.html"))
        .with_ipc_handler(move |request| {
            let _ = ui_proxy.send_event(UserEvent::Ui(request.into_body()));
        })
        .build_as_child(&window)?;
    install_shortcuts(&ui, proxy.clone());

    let mut browser = Browser {
        window,
        ui,
        store,
        tabs: Vec::new(),
        active: None,
        next_id: 1,
        policy: PolicyMode::Default,
        window_fullscreen: false,
        downloads: Vec::new(),
        downloads_open: false,
        error: None,
        closed: Vec::new(),
        quit: false,
        proxy,
        _context: context,
    };

    let mut next_tick = Instant::now() + TICK;
    event_loop.run(move |event, _, control_flow| {
        match event {
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => browser.layout(),
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                browser.save_session();
                *control_flow = ControlFlow::Exit;
                return;
            }
            Event::UserEvent(user_event) => {
                browser.handle_user_event(user_event);
                if browser.quit {
                    *control_flow = ControlFlow::Exit;
                    return;
                }
            }
            _ => {}
        }

        // Only wake periodically while there is something for the policy to do.
        if browser.needs_tick() {
            let now = Instant::now();
            if now >= next_tick {
                browser.tick();
                next_tick = now + TICK;
            }
            *control_flow = ControlFlow::WaitUntil(next_tick);
        } else {
            *control_flow = ControlFlow::Wait;
        }
    })
}
