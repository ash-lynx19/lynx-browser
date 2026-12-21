//! Background-tab resource policy.
//!
//! A pure function from "what do we know about each tab" to "what should
//! happen to it". It does no I/O and holds no clocks, so it is fully
//! unit-testable; the shell supplies idle times and applies the actions.

use std::time::Duration;

use crate::{TabId, TabState};

/// Tunable thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyConfig {
    /// A background tab idle this long gets the low memory target.
    pub suspend_after: Duration,
    /// A background or suspended tab idle this long is discarded.
    pub discard_after: Duration,
    /// This many most-recently-used non-active tabs are never discarded.
    pub keep_warm: usize,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            suspend_after: Duration::from_secs(60),
            discard_after: Duration::from_secs(30 * 60),
            keep_warm: 3,
        }
    }
}

/// What the shell knows about one tab right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabInfo {
    pub id: TabId,
    pub state: TabState,
    /// Time since the tab was last the active tab.
    pub idle: Duration,
    /// Playing audio, or the shell could not tell. Such tabs are left alone.
    pub audible: bool,
    /// Downloading, in a call, or otherwise must not be touched.
    pub busy: bool,
    pub pinned: bool,
}

/// A lifecycle change the shell should carry out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Hidden tab: apply the low memory target (`Background -> Suspended`).
    Suspend(TabId),
    /// Free the WebView entirely, keeping only metadata.
    Discard(TabId),
}

/// Decides which tabs to suspend or discard.
pub fn evaluate(cfg: &PolicyConfig, tabs: &[TabInfo]) -> Vec<Action> {
    let protected = |t: &TabInfo| t.audible || t.busy || t.pinned;

    // The keep_warm most recently used non-active tabs are exempt from discard.
    let mut recent: Vec<&TabInfo> = tabs
        .iter()
        .filter(|t| t.state != TabState::Active && t.state != TabState::Discarded)
        .collect();
    recent.sort_by_key(|t| t.idle);
    let warm: Vec<TabId> = recent.iter().take(cfg.keep_warm).map(|t| t.id).collect();

    let mut actions = Vec::new();
    for t in tabs {
        if protected(t) {
            continue;
        }
        match t.state {
            TabState::Active | TabState::Discarded => {}
            TabState::Background | TabState::Suspended => {
                if t.idle >= cfg.discard_after && !warm.contains(&t.id) {
                    actions.push(Action::Discard(t.id));
                } else if t.state == TabState::Background && t.idle >= cfg.suspend_after {
                    actions.push(Action::Suspend(t.id));
                }
            }
        }
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: PolicyConfig = PolicyConfig {
        suspend_after: Duration::from_secs(60),
        discard_after: Duration::from_secs(600),
        keep_warm: 1,
    };

    fn tab(id: u64, state: TabState, idle_secs: u64) -> TabInfo {
        TabInfo {
            id: TabId(id),
            state,
            idle: Duration::from_secs(idle_secs),
            audible: false,
            busy: false,
            pinned: false,
        }
    }

    #[test]
    fn active_tab_is_never_touched() {
        assert!(evaluate(&CFG, &[tab(1, TabState::Active, 99_999)]).is_empty());
    }

    #[test]
    fn fresh_background_tab_is_left_alone() {
        assert!(evaluate(&CFG, &[tab(1, TabState::Background, 10)]).is_empty());
    }

    #[test]
    fn idle_background_tab_is_suspended() {
        assert_eq!(
            evaluate(&CFG, &[tab(1, TabState::Background, 61)]),
            vec![Action::Suspend(TabId(1))]
        );
    }

    #[test]
    fn already_suspended_tab_is_not_suspended_again() {
        assert!(evaluate(&CFG, &[tab(1, TabState::Suspended, 120)]).is_empty());
    }

    #[test]
    fn long_idle_tabs_are_discarded_except_the_warmest() {
        let tabs = [
            tab(1, TabState::Suspended, 700),
            tab(2, TabState::Suspended, 900),
            tab(3, TabState::Active, 0),
        ];
        // keep_warm = 1 keeps tab 1 (most recently used non-active tab).
        assert_eq!(evaluate(&CFG, &tabs), vec![Action::Discard(TabId(2))]);
    }

    #[test]
    fn audible_busy_and_pinned_tabs_are_protected() {
        let mut a = tab(1, TabState::Background, 9_999);
        a.audible = true;
        let mut b = tab(2, TabState::Background, 9_999);
        b.busy = true;
        let mut c = tab(3, TabState::Background, 9_999);
        c.pinned = true;
        assert!(evaluate(&CFG, &[a, b, c]).is_empty());
    }

    #[test]
    fn discarded_tabs_are_ignored() {
        assert!(evaluate(&CFG, &[tab(1, TabState::Discarded, 9_999)]).is_empty());
    }

    #[test]
    fn default_config_is_sane() {
        let c = PolicyConfig::default();
        assert!(c.suspend_after < c.discard_after);
    }
}
