//! Platform-independent core of Lynx Browser.
//!
//! This crate must not depend on any windowing or WebView code so that it can
//! be unit-tested on any operating system.

pub mod internal;
pub mod omnibox;
pub mod pages;
pub mod policy;
pub mod shortcuts;

/// Unique identifier of a tab within one browser session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u64);

/// Resource state of a tab's WebView.
///
/// `Active` is visible; `Background` is hidden but fully running;
/// `Suspended` is paused to save memory and CPU; `Discarded` has no WebView
/// at all and keeps only the metadata needed to recreate the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabState {
    Active,
    Background,
    Suspended,
    Discarded,
}

/// A browser tab's metadata (not the WebView itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub state: TabState,
}

impl Tab {
    pub fn new(id: TabId, url: impl Into<String>) -> Self {
        Self {
            id,
            url: url.into(),
            title: String::new(),
            state: TabState::Background,
        }
    }

    /// Whether the tab's lifecycle may move from its current state to `next`.
    pub fn can_transition(&self, next: TabState) -> bool {
        use TabState::*;
        matches!(
            (self.state, next),
            (Active, Background)
                | (Background, Active)
                | (Background, Suspended)
                | (Background, Discarded)
                | (Suspended, Active)
                | (Suspended, Discarded)
                | (Discarded, Active)
        )
    }

    /// Moves to `next` if allowed. Returns whether the transition happened.
    pub fn transition(&mut self, next: TabState) -> bool {
        if self.can_transition(next) {
            self.state = next;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> Tab {
        Tab::new(TabId(1), "https://example.com")
    }

    #[test]
    fn new_tab_starts_in_background() {
        assert_eq!(tab().state, TabState::Background);
    }

    #[test]
    fn background_tab_can_be_suspended_then_resumed() {
        let mut t = tab();
        assert!(t.transition(TabState::Suspended));
        assert!(t.transition(TabState::Active));
    }

    #[test]
    fn active_tab_cannot_be_discarded_directly() {
        let mut t = tab();
        assert!(t.transition(TabState::Active));
        assert!(!t.transition(TabState::Discarded));
        assert_eq!(t.state, TabState::Active);
    }

    #[test]
    fn discarded_tab_only_returns_through_active() {
        let mut t = tab();
        assert!(t.transition(TabState::Discarded));
        assert!(!t.transition(TabState::Background));
        assert!(t.transition(TabState::Active));
    }
}
