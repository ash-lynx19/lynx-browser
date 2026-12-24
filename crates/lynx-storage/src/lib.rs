//! Lynx's own data: history, bookmarks and the last session.
//!
//! Stored in SQLite under the user's profile directory. This is deliberately
//! separate from WebView2's own user data folder (cookies, cache, site data),
//! which Lynx never reads directly.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};

pub use rusqlite::Error;

pub type Result<T> = std::result::Result<T, Error>;

const SCHEMA_VERSION: i64 = 1;

/// A visited page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub last_visit: i64,
    pub visit_count: i64,
}

/// A saved bookmark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    pub created: i64,
}

/// One tab in a saved session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
}

/// A saved session: tabs in order and which one was active.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    pub active: usize,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            // Best effort; open() reports the real error if the dir is unusable.
            let _ = std::fs::create_dir_all(dir);
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version < 1 {
            conn.execute_batch(
                "CREATE TABLE history (
                     url TEXT PRIMARY KEY,
                     title TEXT NOT NULL DEFAULT '',
                     last_visit INTEGER NOT NULL,
                     visit_count INTEGER NOT NULL DEFAULT 1
                 );
                 CREATE INDEX history_last_visit ON history(last_visit DESC);
                 CREATE TABLE bookmarks (
                     url TEXT PRIMARY KEY,
                     title TEXT NOT NULL DEFAULT '',
                     created INTEGER NOT NULL
                 );
                 CREATE TABLE session_tabs (
                     position INTEGER PRIMARY KEY,
                     url TEXT NOT NULL,
                     title TEXT NOT NULL DEFAULT ''
                 );
                 CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
            )?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Self { conn })
    }

    // ---- history -------------------------------------------------------

    /// Records a visit, updating the title and count if the URL is known.
    pub fn record_visit(&self, url: &str, title: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO history (url, title, last_visit, visit_count) VALUES (?1, ?2, ?3, 1)
             ON CONFLICT(url) DO UPDATE SET
                 title = CASE WHEN excluded.title = '' THEN history.title ELSE excluded.title END,
                 last_visit = excluded.last_visit,
                 visit_count = history.visit_count + 1",
            params![url, title, now],
        )?;
        Ok(())
    }

    /// Updates the title of an already recorded page (titles often arrive
    /// after the load finishes). An empty title never erases a known one.
    pub fn update_title(&self, url: &str, title: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE history SET title = CASE WHEN ?2 = '' THEN title ELSE ?2 END
             WHERE url = ?1",
            params![url, title],
        )?;
        Ok(())
    }

    pub fn recent_history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT url, title, last_visit, visit_count FROM history
             ORDER BY last_visit DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(HistoryEntry {
                url: r.get(0)?,
                title: r.get(1)?,
                last_visit: r.get(2)?,
                visit_count: r.get(3)?,
            })
        })?;
        rows.collect()
    }

    pub fn clear_history(&self) -> Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    /// Removes one page from history. A missing URL is not an error.
    pub fn remove_history(&self, url: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM history WHERE url = ?1", params![url])?;
        Ok(())
    }

    // ---- bookmarks -----------------------------------------------------

    pub fn add_bookmark(&self, url: &str, title: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO bookmarks (url, title, created) VALUES (?1, ?2, ?3)
             ON CONFLICT(url) DO UPDATE SET title = excluded.title",
            params![url, title, now],
        )?;
        Ok(())
    }

    pub fn remove_bookmark(&self, url: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM bookmarks WHERE url = ?1", params![url])?;
        Ok(())
    }

    pub fn is_bookmarked(&self, url: &str) -> Result<bool> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM bookmarks WHERE url = ?1",
                params![url],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    /// Newest first.
    pub fn bookmarks(&self) -> Result<Vec<Bookmark>> {
        let mut stmt = self
            .conn
            .prepare("SELECT url, title, created FROM bookmarks ORDER BY created DESC")?;
        let rows = stmt.query_map([], |r| {
            Ok(Bookmark {
                url: r.get(0)?,
                title: r.get(1)?,
                created: r.get(2)?,
            })
        })?;
        rows.collect()
    }

    // ---- session -------------------------------------------------------

    /// Replaces the saved session atomically.
    pub fn save_session(&mut self, session: &Session) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM session_tabs", [])?;
        for (i, tab) in session.tabs.iter().enumerate() {
            tx.execute(
                "INSERT INTO session_tabs (position, url, title) VALUES (?1, ?2, ?3)",
                params![i as i64, tab.url, tab.title],
            )?;
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('session_active', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![session.active.to_string()],
        )?;
        tx.commit()
    }

    pub fn load_session(&self) -> Result<Session> {
        let mut stmt = self
            .conn
            .prepare("SELECT url, title FROM session_tabs ORDER BY position")?;
        let tabs: Vec<SessionTab> = stmt
            .query_map([], |r| {
                Ok(SessionTab {
                    url: r.get(0)?,
                    title: r.get(1)?,
                })
            })?
            .collect::<Result<_>>()?;
        let active: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'session_active'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let active = active
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&i| i < tabs.len())
            .unwrap_or(0);
        Ok(Session { tabs, active })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn visits_accumulate_and_order_by_recency() {
        let s = store();
        s.record_visit("https://a.dev/", "A", 100).unwrap();
        s.record_visit("https://b.dev/", "B", 200).unwrap();
        s.record_visit("https://a.dev/", "", 300).unwrap();
        let h = s.recent_history(10).unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].url, "https://a.dev/");
        assert_eq!(h[0].visit_count, 2);
        assert_eq!(h[0].title, "A", "an empty title must not erase a known one");
        assert_eq!(h[1].url, "https://b.dev/");
    }

    #[test]
    fn history_limit_and_clear() {
        let s = store();
        for i in 0..5 {
            s.record_visit(&format!("https://x.dev/{i}"), "", i)
                .unwrap();
        }
        assert_eq!(s.recent_history(3).unwrap().len(), 3);
        s.clear_history().unwrap();
        assert!(s.recent_history(10).unwrap().is_empty());
    }

    #[test]
    fn remove_one_history_entry() {
        let s = store();
        s.record_visit("https://a.dev/", "A", 1).unwrap();
        s.record_visit("https://b.dev/", "B", 2).unwrap();
        s.remove_history("https://a.dev/").unwrap();
        s.remove_history("https://missing.dev/").unwrap();
        let h = s.recent_history(10).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].url, "https://b.dev/");
    }

    #[test]
    fn title_update_applies_to_known_url_only() {
        let s = store();
        s.record_visit("https://a.dev/", "", 1).unwrap();
        s.update_title("https://a.dev/", "Late title").unwrap();
        s.update_title("https://unknown.dev/", "x").unwrap();
        let h = s.recent_history(10).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].title, "Late title");
    }

    #[test]
    fn empty_title_update_does_not_erase_a_known_title() {
        let s = store();
        s.record_visit("https://a.dev/", "Known", 1).unwrap();
        s.update_title("https://a.dev/", "").unwrap();
        let h = s.recent_history(10).unwrap();
        assert_eq!(h[0].title, "Known");
    }

    #[test]
    fn bookmarks_add_toggle_and_list() {
        let s = store();
        assert!(!s.is_bookmarked("https://a.dev/").unwrap());
        s.add_bookmark("https://a.dev/", "A", 1).unwrap();
        s.add_bookmark("https://b.dev/", "B", 2).unwrap();
        assert!(s.is_bookmarked("https://a.dev/").unwrap());
        let list = s.bookmarks().unwrap();
        assert_eq!(list[0].url, "https://b.dev/", "newest first");
        s.remove_bookmark("https://a.dev/").unwrap();
        assert!(!s.is_bookmarked("https://a.dev/").unwrap());
        assert_eq!(s.bookmarks().unwrap().len(), 1);
    }

    #[test]
    fn re_adding_a_bookmark_updates_its_title() {
        let s = store();
        s.add_bookmark("https://a.dev/", "Old", 1).unwrap();
        s.add_bookmark("https://a.dev/", "New", 2).unwrap();
        let list = s.bookmarks().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "New");
    }

    #[test]
    fn session_round_trips_and_replaces() {
        let mut s = store();
        assert_eq!(s.load_session().unwrap(), Session::default());
        let first = Session {
            tabs: vec![
                SessionTab {
                    url: "https://a.dev/".into(),
                    title: "A".into(),
                },
                SessionTab {
                    url: "https://b.dev/".into(),
                    title: "B".into(),
                },
            ],
            active: 1,
        };
        s.save_session(&first).unwrap();
        assert_eq!(s.load_session().unwrap(), first);

        let second = Session {
            tabs: vec![SessionTab {
                url: "https://c.dev/".into(),
                title: "C".into(),
            }],
            active: 0,
        };
        s.save_session(&second).unwrap();
        assert_eq!(s.load_session().unwrap(), second);
    }

    #[test]
    fn saving_an_empty_session_clears_saved_tabs() {
        let mut s = store();
        s.save_session(&Session {
            tabs: vec![SessionTab {
                url: "https://a.dev/".into(),
                title: "A".into(),
            }],
            active: 0,
        })
        .unwrap();
        // Closing the final tab saves an empty session.
        s.save_session(&Session::default()).unwrap();
        assert_eq!(s.load_session().unwrap(), Session::default());
    }

    #[test]
    fn out_of_range_active_index_falls_back_to_first_tab() {
        let mut s = store();
        s.save_session(&Session {
            tabs: vec![SessionTab {
                url: "https://a.dev/".into(),
                title: String::new(),
            }],
            active: 7,
        })
        .unwrap();
        assert_eq!(s.load_session().unwrap().active, 0);
    }

    #[test]
    fn file_database_persists_across_opens() {
        let dir = std::env::temp_dir().join(format!("lynx-storage-test-{}", std::process::id()));
        let path = dir.join("lynx.db");
        {
            let s = Store::open(&path).unwrap();
            s.add_bookmark("https://a.dev/", "A", 1).unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert!(s.is_bookmarked("https://a.dev/").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
