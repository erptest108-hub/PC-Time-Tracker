//! SQLite storage in %APPDATA%\PCTimeTracker\usage.db
//!
//! History is NEVER deleted automatically: every day you use the PC stays in the
//! `usage` table forever, so the History calendar can go back as far as you like.
//!   apps     - one row per program (identified by its exe file name)
//!   usage    - seconds per app per day
//!   hourly   - seconds per hour of each day (for "when do I use my PC" charts)
//!   settings - key/value preferences

use rusqlite::{params, Connection, Result};
use std::path::Path;

use crate::detect::{display_name, is_game_path};

pub const ALL_FROM: &str = "0000-01-01";
pub const ALL_TO: &str = "9999-12-31";

#[derive(Clone, Debug)]
pub struct AppRow {
    pub id: i64,
    pub exe: String,
    pub name: String,
    pub path: String,
    pub category: String, // "game" or "app"
    pub locked: bool,     // category set by hand
    pub suggested: bool,  // seen fullscreen - might be a game
    pub seconds: i64,     // total within the queried date range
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
             CREATE TABLE IF NOT EXISTS hourly (
                 day      TEXT NOT NULL,
                 hour     INTEGER NOT NULL,
                 seconds  INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (day, hour)
             );
             CREATE TABLE IF NOT EXISTS settings (
                 key   TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );",
        )?;
        // Migration for databases created by v0.1 (error just means the column exists)
        let _ = conn.execute("ALTER TABLE apps ADD COLUMN ignored INTEGER NOT NULL DEFAULT 0", []);
        Ok(Self { conn })
    }

    pub fn begin(&self) {
        let _ = self.conn.execute_batch("BEGIN");
    }
    pub fn commit(&self) {
        let _ = self.conn.execute_batch("COMMIT");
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

    pub fn add_hourly(&self, day: &str, hour: u32, seconds: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO hourly (day, hour, seconds) VALUES (?1, ?2, ?3)
             ON CONFLICT(day, hour) DO UPDATE SET seconds = seconds + excluded.seconds",
            params![day, hour, seconds],
        )?;
        Ok(())
    }

    /// Set category manually. Locked so auto-detection never overrides it.
    pub fn set_category(&self, id: i64, category: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE apps SET category = ?2, category_locked = 1, suggested = 0, ignored = 0 WHERE id = ?1",
            params![id, category],
        )?;
        Ok(())
    }

    pub fn rename_app(&self, id: i64, name: &str) -> Result<()> {
        self.conn.execute("UPDATE apps SET name = ?2 WHERE id = ?1", params![id, name])?;
        Ok(())
    }

    pub fn set_ignored(&self, id: i64, ignored: bool) -> Result<()> {
        self.conn.execute("UPDATE apps SET ignored = ?2 WHERE id = ?1", params![id, ignored as i64])?;
        Ok(())
    }

    pub fn ignored_exes(&self) -> Vec<String> {
        let Ok(mut stmt) = self.conn.prepare("SELECT exe FROM apps WHERE ignored = 1") else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn delete_app(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM usage WHERE app_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM apps WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn erase_usage(&self) -> Result<()> {
        self.conn.execute("DELETE FROM usage", [])?;
        self.conn.execute("DELETE FROM hourly", [])?;
        Ok(())
    }

    fn query_rows(&self, from: &str, to: &str, ignored: bool) -> Result<Vec<AppRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.exe, a.name, a.path, a.category, a.category_locked, a.suggested,
                    COALESCE(SUM(u.seconds), 0) AS total
             FROM apps a
             LEFT JOIN usage u ON u.app_id = a.id AND u.day BETWEEN ?1 AND ?2
             WHERE a.ignored = ?3
             GROUP BY a.id
             ORDER BY total DESC, a.name ASC",
        )?;
        let rows = stmt.query_map(params![from, to, ignored as i64], |r| {
            Ok(AppRow {
                id: r.get(0)?,
                exe: r.get(1)?,
                name: r.get(2)?,
                path: r.get(3)?,
                category: r.get(4)?,
                locked: r.get::<_, i64>(5)? != 0,
                suggested: r.get::<_, i64>(6)? != 0,
                seconds: r.get(7)?,
            })
        })?;
        rows.collect()
    }

    /// Every tracked app with its seconds between `from` and `to` (inclusive, YYYY-MM-DD).
    pub fn list_usage(&self, from: &str, to: &str) -> Result<Vec<AppRow>> {
        self.query_rows(from, to, false)
    }

    pub fn list_ignored(&self) -> Result<Vec<AppRow>> {
        self.query_rows(ALL_FROM, ALL_TO, true)
    }

    /// Per-day totals (day, game_seconds, app_seconds). Pass ALL_FROM/ALL_TO for the full history.
    pub fn daily_totals(&self, from: &str, to: &str) -> Result<Vec<(String, i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT u.day,
                    COALESCE(SUM(CASE WHEN a.category = 'game' THEN u.seconds END), 0),
                    COALESCE(SUM(CASE WHEN a.category = 'app'  THEN u.seconds END), 0)
             FROM usage u JOIN apps a ON a.id = u.app_id
             WHERE a.ignored = 0 AND u.day BETWEEN ?1 AND ?2
             GROUP BY u.day ORDER BY u.day",
        )?;
        let rows = stmt.query_map(params![from, to], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })?;
        rows.collect()
    }

    /// (game_seconds, total_seconds) for a single day.
    pub fn day_split(&self, day: &str) -> (i64, i64) {
        self.daily_totals(day, day)
            .ok()
            .and_then(|v| v.into_iter().next())
            .map(|(_, g, a)| (g, g + a))
            .unwrap_or((0, 0))
    }

    pub fn total_seconds(&self, from: &str, to: &str) -> i64 {
        self.daily_totals(from, to)
            .map(|v| v.iter().map(|(_, g, a)| g + a).sum())
            .unwrap_or(0)
    }

    /// Seconds for each hour of the day (0..23) summed over a date range.
    pub fn hourly(&self, from: &str, to: &str) -> [i64; 24] {
        let mut out = [0i64; 24];
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT hour, SUM(seconds) FROM hourly WHERE day BETWEEN ?1 AND ?2 GROUP BY hour")
        {
            if let Ok(rows) = stmt.query_map(params![from, to], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
                for (h, s) in rows.flatten() {
                    if (0..24).contains(&h) {
                        out[h as usize] = s;
                    }
                }
            }
        }
        out
    }

    /// Flat rows for CSV export: (day, app name, category, seconds).
    pub fn export_rows(&self) -> Result<Vec<(String, String, String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT u.day, a.name, a.category, u.seconds
             FROM usage u JOIN apps a ON a.id = u.app_id
             WHERE a.ignored = 0 ORDER BY u.day, u.seconds DESC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    }

    /// Consistent copy of the whole database (safe while tracking is running).
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        let _ = std::fs::remove_file(dest);
        self.conn.execute("VACUUM INTO ?1", params![dest.to_string_lossy().to_string()])?;
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_accumulates_and_history_is_kept() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let id = db.ensure_app("hades.exe", r"D:\steamapps\common\Hades\Hades.exe").unwrap();
        db.add_usage("2020-01-01", id, 60).unwrap();
        db.add_usage("2020-01-01", id, 40).unwrap();
        db.add_usage("2026-12-16", id, 10).unwrap();
        assert_eq!(db.total_seconds(ALL_FROM, ALL_TO), 110);
        assert_eq!(db.day_split("2020-01-01"), (100, 100));
    }

    #[test]
    fn ignored_apps_are_hidden() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let id = db.ensure_app("x.exe", "").unwrap();
        db.add_usage("2026-01-01", id, 5).unwrap();
        db.set_ignored(id, true).unwrap();
        assert_eq!(db.total_seconds(ALL_FROM, ALL_TO), 0);
        assert_eq!(db.list_ignored().unwrap().len(), 1);
    }
}
