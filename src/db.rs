//! SQLite storage. One small file in %APPDATA%\PCTimeTracker\usage.db
//! Tables:
//!   apps     - one row per program (identified by its exe file name)
//!   usage    - seconds spent per app per day
//!   settings - key/value preferences

use rusqlite::{params, Connection, Result};
use std::path::Path;

use crate::detect::{display_name, is_game_path};

#[derive(Clone, Debug)]
pub struct AppRow {
    pub id: i64,
    pub exe: String,
    pub name: String,
    pub category: String, // "game" or "app"
    pub locked: bool,     // true if the user set the category by hand
    pub suggested: bool,  // seen fullscreen - might be a game
    pub seconds: i64,     // total within the selected date range
}

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS apps (
                 id               INTEGER PRIMARY KEY,
                 exe              TEXT UNIQUE NOT NULL,
                 path             TEXT NOT NULL DEFAULT '',
                 name             TEXT NOT NULL,
                 category         TEXT NOT NULL DEFAULT 'app',
                 category_locked  INTEGER NOT NULL DEFAULT 0,
                 suggested        INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS usage (
                 day      TEXT NOT NULL,
                 app_id   INTEGER NOT NULL,
                 seconds  INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (day, app_id)
             );
             CREATE TABLE IF NOT EXISTS settings (
                 key   TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );",
        )?;
        Ok(Self { conn })
    }

    /// Make sure an app row exists and return its id.
    pub fn ensure_app(&self, exe: &str, path: &str) -> Result<i64> {
        let category = if is_game_path(path) { "game" } else { "app" };
        let name = display_name(path, exe);
        self.conn.execute(
            "INSERT OR IGNORE INTO apps (exe, path, name, category) VALUES (?1, ?2, ?3, ?4)",
            params![exe, path, name, category],
        )?;
        if !path.is_empty() {
            // Fill in the full path the first time we learn it
            self.conn.execute(
                "UPDATE apps SET path = ?2 WHERE exe = ?1 AND path = ''",
                params![exe, path],
            )?;
        }
        self.conn
            .query_row("SELECT id FROM apps WHERE exe = ?1", params![exe], |r| r.get(0))
    }

    pub fn mark_suggested(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE apps SET suggested = 1 WHERE id = ?1 AND category_locked = 0 AND category = 'app'",
            params![id],
        )?;
        Ok(())
    }

    pub fn add_usage(&self, day: &str, app_id: i64, seconds: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO usage (day, app_id, seconds) VALUES (?1, ?2, ?3)
             ON CONFLICT(day, app_id) DO UPDATE SET seconds = seconds + excluded.seconds",
            params![day, app_id, seconds],
        )?;
        Ok(())
    }

    /// Set category manually. Locked so auto-detection never overrides it.
    pub fn set_category(&self, id: i64, category: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE apps SET category = ?2, category_locked = 1, suggested = 0 WHERE id = ?1",
            params![id, category],
        )?;
        Ok(())
    }

    pub fn delete_app(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM usage WHERE app_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM apps WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn erase_usage(&self) -> Result<()> {
        self.conn.execute("DELETE FROM usage", [])?;
        Ok(())
    }

    /// Every known app with its total seconds between `from` and `to` (inclusive, YYYY-MM-DD).
    pub fn list_usage(&self, from: &str, to: &str) -> Result<Vec<AppRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.exe, a.name, a.category, a.category_locked, a.suggested,
                    COALESCE(SUM(u.seconds), 0) AS total
             FROM apps a
             LEFT JOIN usage u ON u.app_id = a.id AND u.day BETWEEN ?1 AND ?2
             GROUP BY a.id
             ORDER BY total DESC, a.name ASC",
        )?;
        let rows = stmt.query_map(params![from, to], |r| {
            Ok(AppRow {
                id: r.get(0)?,
                exe: r.get(1)?,
                name: r.get(2)?,
                category: r.get(3)?,
                locked: r.get::<_, i64>(4)? != 0,
                suggested: r.get::<_, i64>(5)? != 0,
                seconds: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    /// Per-day totals (day, game_seconds, app_seconds) for the chart.
    pub fn daily_totals(&self, from: &str, to: &str) -> Result<Vec<(String, i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT u.day,
                    COALESCE(SUM(CASE WHEN a.category = 'game' THEN u.seconds END), 0),
                    COALESCE(SUM(CASE WHEN a.category = 'app'  THEN u.seconds END), 0)
             FROM usage u JOIN apps a ON a.id = u.app_id
             WHERE u.day BETWEEN ?1 AND ?2
             GROUP BY u.day ORDER BY u.day",
        )?;
        let rows = stmt.query_map(params![from, to], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })?;
        rows.collect()
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
