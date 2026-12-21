//! WebView2 architecture spike (Windows only).
//!
//! Validates: one shared environment, a locked-down UI profile plus a content
//! profile, tabs as child WebViews, and the background-tab policy from
//! `lynx_core::policy` (low memory target, then discard and lazy recreate).
//! Not production code: the UI is loaded from an inline string rather than the
//! planned `lynx://ui/` protocol.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use lynx_core::omnibox;
use lynx_core::policy::{self, Action, PolicyConfig, TabInfo};
use lynx_core::{TabId, TabState};
use tao::dpi::LogicalSize as WindowSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
use windows_core::{Interface, BOOL};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

const UI_PROFILE: &str = "lynx-ui";
const CONTENT_PROFILE: &str = "lynx-default";
const UI_HEIGHT: f64 = 96.0;
const START_PAGE: &str = "https://duckduckgo.com/";
const TICK: Duration = Duration::from_secs(5);

#[derive(Debug)]
enum UserEvent {
    /// Raw JSON message from the browser UI.
    Ui(String),
    Title(u64, String),
    /// Page load started (`true`) or finished (`false`) for a tab.
    Page(u64, bool, String),
    NewTab(String),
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
            "default" => Self::Default,
            "aggressive" => Self::Aggressive,
            _ => Self::Off,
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
    last_active: Instant,
}

struct Browser {
    window: Window,
    ui: WebView,
    tabs: Vec<Tab>,
    active: Option<u64>,
    next_id: u64,
    policy: PolicyMode,
    proxy: EventLoopProxy<UserEvent>,
    // Kept alive for the lifetime of the UI webview.
    _context: WebContext,
}

fn warn<T, E: std::fmt::Display>(what: &str, result: Result<T, E>) {
    if let Err(e) = result {
        eprintln!("lynx spike: {what} failed: {e}");
    }
}

fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Lynx")
        .join("UserData")
}

fn content_size(window: &Window) -> (f64, f64) {
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    (size.width, size.height)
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

impl Browser {
    fn layout(&self) {
        let (w, h) = content_size(&self.window);
        warn(
            "ui bounds",
            self.ui.set_bounds(rect(0.0, 0.0, w, UI_HEIGHT)),
        );
        if let Some(view) = self.active_view() {
            warn(
                "tab bounds",
                view.set_bounds(rect(0.0, UI_HEIGHT, w, h - UI_HEIGHT)),
            );
        }
    }

    fn create_view(&self, id: u64, url: &str) -> wry::Result<WebView> {
        let (w, h) = content_size(&self.window);
        let (p_window, p_title, p_load) =
            (self.proxy.clone(), self.proxy.clone(), self.proxy.clone());
        WebViewBuilder::new()
            // Share the UI webview's environment: one browser process group.
            .with_environment(self.ui.environment())
            .with_profile_name(CONTENT_PROFILE)
            .with_bounds(rect(0.0, UI_HEIGHT, w, h - UI_HEIGHT))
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
            .build_as_child(&self.window)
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
                    last_active: Instant::now(),
                });
                self.activate(id);
            }
            Err(e) => eprintln!("lynx spike: creating tab failed: {e}"),
        }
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
                    eprintln!("lynx spike: restoring tab failed: {e}");
                    return;
                }
            }
        }
        self.active = Some(id);
        let now = Instant::now();
        let (w, h) = content_size(&self.window);
        for tab in &mut self.tabs {
            if tab.id == id {
                tab.state = TabState::Active;
                if let Some(view) = &tab.view {
                    warn("show", view.set_visible(true));
                    warn(
                        "bounds",
                        view.set_bounds(rect(0.0, UI_HEIGHT, w, h - UI_HEIGHT)),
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
                if let Some(view) = &tab.view {
                    warn("hide", view.set_visible(false));
                }
            }
        }
        self.push_state();
    }

    fn close_tab(&mut self, id: u64) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        // Dropping the WebView closes its controller.
        self.tabs.remove(pos);
        if self.tabs.is_empty() {
            self.active = None;
            self.new_tab(START_PAGE);
        } else if self.active == Some(id) {
            let next = self.tabs[pos.min(self.tabs.len() - 1)].id;
            self.activate(next);
        } else {
            self.push_state();
        }
    }

    fn active_view(&self) -> Option<&WebView> {
        self.tabs
            .iter()
            .find(|t| Some(t.id) == self.active)
            .and_then(|t| t.view.as_ref())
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

    fn push_state(&self) {
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .map(|t| {
                let title = if t.title.is_empty() { &t.url } else { &t.title };
                serde_json::json!({
                    "id": t.id,
                    "title": title,
                    "url": t.url,
                    "state": state_name(t.state),
                })
            })
            .collect();
        let state = serde_json::json!({
            "tabs": tabs,
            "active": self.active,
            "policy": self.policy.name(),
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
                    self.new_tab(START_PAGE);
                } else {
                    self.push_state();
                }
            }
            "new" => self.new_tab(msg["url"].as_str().unwrap_or(START_PAGE)),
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
                if let (Some(view), Some(input)) = (self.active_view(), msg["url"].as_str()) {
                    warn("navigate", view.load_url(&omnibox::normalize(input)));
                }
            }
            "back" => {
                if let Some(view) = self.active_view() {
                    warn("back", view.evaluate_script("history.back()"));
                }
            }
            "forward" => {
                if let Some(view) = self.active_view() {
                    warn("forward", view.evaluate_script("history.forward()"));
                }
            }
            "reload" => {
                if let Some(view) = self.active_view() {
                    warn("reload", view.reload());
                }
            }
            "policy" => {
                self.set_policy(PolicyMode::parse(msg["mode"].as_str().unwrap_or("off")));
            }
            _ => {}
        }
    }

    fn handle_user_event(&mut self, event: UserEvent) {
        match event {
            UserEvent::Ui(raw) => self.handle_ui_message(&raw),
            UserEvent::NewTab(url) => self.new_tab(&url),
            UserEvent::Title(id, title) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.title = title;
                    self.push_state();
                }
            }
            UserEvent::Page(id, started, url) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.url = url;
                    tab.loading = started;
                    self.push_state();
                }
            }
        }
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Lynx (WebView2 spike)")
        .with_inner_size(WindowSize::new(1280.0, 800.0))
        .build(&event_loop)?;

    let mut context = WebContext::new(Some(data_dir()));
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

    let mut browser = Browser {
        window,
        ui,
        tabs: Vec::new(),
        active: None,
        next_id: 1,
        policy: PolicyMode::Off,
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
                *control_flow = ControlFlow::Exit;
                return;
            }
            Event::UserEvent(user_event) => browser.handle_user_event(user_event),
            _ => {}
        }

        // Only wake periodically while a policy is active.
        if browser.policy == PolicyMode::Off {
            *control_flow = ControlFlow::Wait;
        } else {
            let now = Instant::now();
            if now >= next_tick {
                browser.tick();
                next_tick = now + TICK;
            }
            *control_flow = ControlFlow::WaitUntil(next_tick);
        }
    })
}
