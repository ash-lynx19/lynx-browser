//! Browser keyboard shortcuts, as a pure mapping from Windows virtual-key
//! codes and modifier state.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    ReopenClosedTab,
    FocusAddress,
    Reload,
    NextTab,
    PrevTab,
    /// Ctrl+1 .. Ctrl+8: 1-based tab position.
    GoToTab(u8),
    /// Ctrl+9: the last tab.
    LastTab,
    Back,
    Forward,
    ToggleBookmark,
    ShowHistory,
    ShowBookmarks,
    OpenDownloads,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

const VK_TAB: u32 = 0x09;
const VK_PRIOR: u32 = 0x21; // Page Up
const VK_NEXT: u32 = 0x22; // Page Down
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_F4: u32 = 0x73;
const VK_F5: u32 = 0x74;
const VK_F6: u32 = 0x75;

/// Maps a key press to a browser shortcut, if it is one.
pub fn from_key(vk: u32, m: Modifiers) -> Option<Shortcut> {
    use Shortcut::*;
    let letter = |c: char| vk == c as u32;

    if m.ctrl && !m.alt {
        return match vk {
            _ if letter('T') => Some(if m.shift { ReopenClosedTab } else { NewTab }),
            _ if letter('W') && !m.shift => Some(CloseTab),
            VK_F4 => Some(CloseTab),
            _ if letter('L') => Some(FocusAddress),
            _ if letter('R') => Some(Reload),
            VK_F5 => Some(Reload),
            _ if letter('D') && !m.shift => Some(ToggleBookmark),
            _ if letter('H') && !m.shift => Some(ShowHistory),
            _ if letter('J') && !m.shift => Some(OpenDownloads),
            _ if letter('O') && m.shift => Some(ShowBookmarks),
            VK_TAB => Some(if m.shift { PrevTab } else { NextTab }),
            VK_NEXT => Some(NextTab),
            VK_PRIOR => Some(PrevTab),
            0x31..=0x38 if !m.shift => Some(GoToTab((vk - 0x30) as u8)),
            0x39 if !m.shift => Some(LastTab),
            _ => None,
        };
    }
    if m.alt && !m.ctrl && !m.shift {
        return match vk {
            VK_LEFT => Some(Back),
            VK_RIGHT => Some(Forward),
            _ if letter('D') => Some(FocusAddress),
            _ => None,
        };
    }
    if !m.ctrl && !m.alt {
        return match vk {
            VK_F5 => Some(Reload),
            VK_F6 => Some(FocusAddress),
            _ => None,
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        shift: false,
        alt: false,
    };
    const CTRL_SHIFT: Modifiers = Modifiers {
        ctrl: true,
        shift: true,
        alt: false,
    };
    const ALT: Modifiers = Modifiers {
        ctrl: false,
        shift: false,
        alt: true,
    };
    const NONE: Modifiers = Modifiers {
        ctrl: false,
        shift: false,
        alt: false,
    };

    #[test]
    fn tab_management() {
        assert_eq!(from_key('T' as u32, CTRL), Some(Shortcut::NewTab));
        assert_eq!(
            from_key('T' as u32, CTRL_SHIFT),
            Some(Shortcut::ReopenClosedTab)
        );
        assert_eq!(from_key('W' as u32, CTRL), Some(Shortcut::CloseTab));
        assert_eq!(from_key(VK_TAB, CTRL), Some(Shortcut::NextTab));
        assert_eq!(from_key(VK_TAB, CTRL_SHIFT), Some(Shortcut::PrevTab));
        assert_eq!(from_key(0x31, CTRL), Some(Shortcut::GoToTab(1)));
        assert_eq!(from_key(0x38, CTRL), Some(Shortcut::GoToTab(8)));
        assert_eq!(from_key(0x39, CTRL), Some(Shortcut::LastTab));
    }

    #[test]
    fn navigation() {
        assert_eq!(from_key('L' as u32, CTRL), Some(Shortcut::FocusAddress));
        assert_eq!(from_key('D' as u32, ALT), Some(Shortcut::FocusAddress));
        assert_eq!(from_key(VK_F6, NONE), Some(Shortcut::FocusAddress));
        assert_eq!(from_key(VK_F5, NONE), Some(Shortcut::Reload));
        assert_eq!(from_key('R' as u32, CTRL), Some(Shortcut::Reload));
        assert_eq!(from_key(VK_LEFT, ALT), Some(Shortcut::Back));
        assert_eq!(from_key(VK_RIGHT, ALT), Some(Shortcut::Forward));
    }

    #[test]
    fn bookmarks_and_history() {
        assert_eq!(from_key('D' as u32, CTRL), Some(Shortcut::ToggleBookmark));
        assert_eq!(from_key('H' as u32, CTRL), Some(Shortcut::ShowHistory));
        assert_eq!(
            from_key('O' as u32, CTRL_SHIFT),
            Some(Shortcut::ShowBookmarks)
        );
        assert_eq!(from_key('J' as u32, CTRL), Some(Shortcut::OpenDownloads));
    }

    #[test]
    fn plain_typing_and_page_shortcuts_are_not_captured() {
        assert_eq!(from_key('T' as u32, NONE), None);
        assert_eq!(
            from_key('F' as u32, CTRL),
            None,
            "find-in-page stays with WebView2"
        );
        assert_eq!(
            from_key('P' as u32, CTRL),
            None,
            "print stays with WebView2"
        );
        assert_eq!(from_key('C' as u32, CTRL), None);
        assert_eq!(from_key(VK_LEFT, NONE), None);
        assert_eq!(
            from_key(VK_LEFT, CTRL),
            None,
            "word navigation in text fields"
        );
    }

    #[test]
    fn altgr_style_ctrl_alt_is_ignored() {
        let both = Modifiers {
            ctrl: true,
            shift: false,
            alt: true,
        };
        assert_eq!(from_key('T' as u32, both), None);
    }
}
