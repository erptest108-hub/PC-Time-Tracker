//! SQLite storage in %APPDATA%\PCTimeTracker\usage.db
//!   apps      one row per program, keyed by full path (or file name when added by typing)
//!   usage     seconds per program per day                (kept forever)
//!   hourly    seconds per hour of the day                 (kept forever)
//!   sessions  every continuous run of a program           (kept forever)
//!   settings  preferences and one-time migration flags
//! History is never deleted automatically.

use rusqlite::{params, Connection, OptionalExtension, Result};
use std::path::Path;

use crate::detect;

pub const ALL_FROM: &str = "0000-01-01";
pub const ALL_TO: &str = "9999-12-31";

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS usage (
        day TEXT NOT NULL, app_id INTEGER NOT NULL, seconds INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (day, app_id));
    CREATE TABLE IF NOT EXISTS hourly (
        day TEXT NOT NULL, hour INTEGER NOT NULL, seconds INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (day, hour));
    CREATE TABLE IF NOT EXISTS sessions (
        id INTEGER PRIMARY KEY, app_id INTEGER NOT NULL, day TEXT NOT NULL,
        start_ts INTEGER NOT NULL, end_ts INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS sessions_app ON sessions (app_id, day);
    CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);";

const APPS_SCHEMA: &str = "CREATE TABLE apps (
    id INTEGER PRIMARY KEY, key TEXT UNIQUE NOT NULL, exe TEXT NOT NULL,
    path TEXT NOT NULL DEFAULT '', name TEXT NOT NULL, category TEXT NOT NULL DEFAULT 'app',
    category_locked INTEGER NOT NULL DEFAULT 0, suggested INTEGER NOT NULL DEFAULT 0,
    ignored INTEGER NOT NULL DEFAULT 0, favorite INTEGER NOT NULL DEFAULT 0,
    name_locked INTEGER NOT NULL DEFAULT 0);";

#[derive(Clone, Debug)]
pub struct AppRow {
    pub id: i64,
    pub key: String,
    pub exe: String,
    pub name: String,
    pub path: String,
    pub category: String, // "game" or "app"
    pub suggested: bool,  // seen fullscreen - might be a game
    pub favorite: bool,
    pub seconds: i64,     // within the queried range
    pub sessions: i64,    // within the queried range
    pub longest: i64,     // longest single session in the range (seconds)
    pub last_ts: i64,     // last time it ran, all time (unix seconds, 0 = never)
    pub note: String,     // "where I left off" objective (one line)
    pub status: String,   // "", playing, backlog, on_hold, completed, endless, dropped
}

#[derive(Clone, Debug)]
pub struct RecentSession {
    pub name: String,
    pub category: String,
    pub start: i64,
    pub end: i64,
}

pub struct Db {
    conn: Connection,
}

/// Rebuild the v1 apps table (exe-keyed) into the v2 layout (path-keyed). Runs once.
fn migrate(conn: &Connection) -> Result<()> {
    let has_apps: bool = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'apps'",
        [],
        |r| r.get::<_, i64>(0),
    )? > 0;
    if !has_apps {
        return conn.execute_batch(APPS_SCHEMA);
    }
    let cols: Vec<String> = {
        let mut s = conn.prepare("PRAGMA table_info(apps)")?;
        let v: Vec<String> = s.query_map([], |r| r.get::<_, String>(1))?.flatten().collect();
        v
    };
    if cols.iter().any(|c| c == "key") {
        return Ok(());
    }
    if !cols.iter().any(|c| c == "ignored") {
        conn.execute("ALTER TABLE apps ADD COLUMN ignored INTEGER NOT NULL DEFAULT 0", [])?;
    }
    conn.execute_batch(&format!(
        "BEGIN;
         ALTER TABLE apps RENAME TO apps_old;
         {}
         INSERT INTO apps (id, key, exe, path, name, category, category_locked, suggested, ignored)
           SELECT id, CASE WHEN path <> '' THEN lower(path) ELSE lower(exe) END, lower(exe), path,
                  name, category, category_locked, suggested, ignored FROM apps_old;
         DROP TABLE apps_old;
         COMMIT;",
        APPS_SCHEMA
    ))
}

/// Adds a column to an existing table if it is missing (safe to run on every start).
fn ensure_column(conn: &Connection, table: &str, col: &str, decl: &str) -> Result<()> {
    let exists = {
        let mut s = conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let names: Vec<String> = s.query_map([], |r| r.get::<_, String>(1))?.flatten().collect();
        names.iter().any(|n| n == col)
    };
    if !exists {
        conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} {decl}"), [])?;
    }
    Ok(())
}

/// Recompute friendly names for programs the user has not renamed (one time, after upgrade).
fn refresh_names(conn: &Connection) -> Result<()> {
    let done: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = 'names_v2'", [], |r| r.get(0))
        .optional()?;
    if done.is_some() {
        return Ok(());
    }
    let rows: Vec<(i64, String, String, i64)> = {
        let mut s = conn.prepare("SELECT id, path, exe, category_locked FROM apps WHERE path <> '' AND name_locked = 0")?;
        let v: Vec<(i64, String, String, i64)> = s
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .flatten()
            .collect();
        v
    };
    for (id, path, exe, locked) in rows {
        let name = detect::quick_name(&path, &exe);
        conn.execute("UPDATE apps SET name = ?2 WHERE id = ?1", params![id, name])?;
        if locked == 0 {
            let cat = if detect::is_game_path(&path) { "game" } else { "app" };
            conn.execute("UPDATE apps SET category = ?2 WHERE id = ?1", params![id, cat])?;
        }
    }
    conn.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('names_v2', '1')", [])?;
    Ok(())
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        ensure_column(&conn, "apps", "note", "TEXT NOT NULL DEFAULT ''")?;
        ensure_column(&conn, "apps", "status", "TEXT NOT NULL DEFAULT ''")?;
        refresh_names(&conn)?;
        Ok(Self { conn })
    }

    pub fn begin(&self) {
        let _ = self.conn.execute_batch("BEGIN");
    }

    pub fn commit(&self) {
        let _ = self.conn.execute_batch("COMMIT");
    }

    fn id_for_key(&self, key: &str) -> Result<Option<i64>> {
        self.conn
            .query_row("SELECT id FROM apps WHERE key = ?1", params![key], |r| r.get(0))
            .optional()
    }

    /// Find or create a program. `path` is the full exe path when known.
    pub fn ensure_app(&self, exe: &str, path: &str) -> Result<i64> {
        let exe = exe.to_lowercase();
        let key = if path.is_empty() { exe.clone() } else { path.to_lowercase() };
        if let Some(id) = self.id_for_key(&key)? {
            return Ok(id);
        }
        if !path.is_empty() {
            // Promote a name-only entry (typed as "x.exe") once its full path is known.
            if let Some(id) = self.id_for_key(&exe)? {
                self.conn.execute("UPDATE apps SET key = ?2, path = ?3 WHERE id = ?1", params![id, key, path])?;
                return Ok(id);
            }
        }
        let name = detect::resolve_name(path, &exe);
        let category = if detect::is_game_path(path) { "game" } else { "app" };
        self.conn.execute(
            "INSERT INTO apps (key, exe, path, name, category) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![key, exe, path, name, category],
        )?;
        Ok(self.conn.last_insert_rowid())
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

    pub fn add_session(&self, app_id: i64, day: &str, start: i64, end: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO sessions (app_id, day, start_ts, end_ts) VALUES (?1, ?2, ?3, ?4)",
            params![app_id, day, start, end],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn end_session(&self, id: i64, end: i64) -> Result<()> {
        self.conn.execute("UPDATE sessions SET end_ts = ?2 WHERE id = ?1", params![id, end])?;
        Ok(())
    }

    pub fn set_category(&self, id: i64, category: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE apps SET category = ?2, category_locked = 1, suggested = 0, ignored = 0 WHERE id = ?1",
            params![id, category],
        )?;
        Ok(())
    }

    pub fn rename_app(&self, id: i64, name: &str) -> Result<()> {
        self.conn.execute("UPDATE apps SET name = ?2, name_locked = 1 WHERE id = ?1", params![id, name])?;
        Ok(())
    }

    /// Sets a name found automatically. Ignored for programs the user renamed.
    pub fn set_auto_name(&self, id: i64, name: &str) -> Result<()> {
        self.conn.execute("UPDATE apps SET name = ?2 WHERE id = ?1 AND name_locked = 0", params![id, name])?;
        Ok(())
    }

    pub fn set_note(&self, id: i64, note: &str) -> Result<()> {
        self.conn.execute("UPDATE apps SET note = ?2 WHERE id = ?1", params![id, note])?;
        Ok(())
    }

    pub fn set_status(&self, id: i64, status: &str) -> Result<()> {
        self.conn.execute("UPDATE apps SET status = ?2 WHERE id = ?1", params![id, status])?;
        Ok(())
    }

    pub fn set_favorite(&self, id: i64, on: bool) -> Result<()> {
        self.conn.execute("UPDATE apps SET favorite = ?2 WHERE id = ?1", params![id, on as i64])?;
        Ok(())
    }

    pub fn set_ignored(&self, id: i64, ignored: bool) -> Result<()> {
        self.conn.execute("UPDATE apps SET ignored = ?2 WHERE id = ?1", params![id, ignored as i64])?;
        Ok(())
    }

    /// Keys of programs the user does not want tracked.
    pub fn ignored_keys(&self) -> Vec<String> {
        let Ok(mut stmt) = self.conn.prepare("SELECT key FROM apps WHERE ignored = 1") else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Removes a program and ALL of its history.
    pub fn delete_app(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM usage WHERE app_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM sessions WHERE app_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM apps WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn erase_usage(&self) -> Result<()> {
        self.conn.execute("DELETE FROM usage", [])?;
        self.conn.execute("DELETE FROM hourly", [])?;
        self.conn.execute("DELETE FROM sessions", [])?;
        Ok(())
    }

    fn query_apps(&self, from: &str, to: &str, ignored: bool) -> Result<Vec<AppRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.key, a.exe, a.name, a.path, a.category, a.suggested, a.favorite,
                    COALESCE((SELECT SUM(u.seconds) FROM usage u
                              WHERE u.app_id = a.id AND u.day BETWEEN ?1 AND ?2), 0) AS secs,
                    (SELECT COUNT(*) FROM sessions s
                     WHERE s.app_id = a.id AND s.day BETWEEN ?1 AND ?2) AS nsess,
                    COALESCE((SELECT MAX(s.end_ts - s.start_ts) FROM sessions s
                              WHERE s.app_id = a.id AND s.day BETWEEN ?1 AND ?2), 0) AS longest,
                    COALESCE((SELECT MAX(s.end_ts) FROM sessions s WHERE s.app_id = a.id), 0) AS last_ts, a.note AS note, a.status AS status
             FROM apps a
             WHERE a.ignored = ?3
             ORDER BY secs DESC, a.name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![from, to, ignored as i64], |r| {
            Ok(AppRow {
                id: r.get(0)?,
                key: r.get(1)?,
                exe: r.get(2)?,
                name: r.get(3)?,
                path: r.get(4)?,
                category: r.get(5)?,
                suggested: r.get::<_, i64>(6)? != 0,
                favorite: r.get::<_, i64>(7)? != 0,
                seconds: r.get(8)?,
                sessions: r.get(9)?,
                longest: r.get(10)?,
                last_ts: r.get(11)?,
                note: r.get(12)?,
                status: r.get(13)?,
            })
        })?;
        rows.collect()
    }

    /// Every tracked program with its numbers between `from` and `to` (inclusive, YYYY-MM-DD).
    pub fn list_usage(&self, from: &str, to: &str) -> Result<Vec<AppRow>> {
        self.query_apps(from, to, false)
    }

    pub fn list_ignored(&self) -> Result<Vec<AppRow>> {
        self.query_apps(ALL_FROM, ALL_TO, true)
    }

    /// Per-day totals (day, game_seconds, app_seconds) for ignored=0 programs.
    pub fn daily_totals(&self, from: &str, to: &str) -> Result<Vec<(String, i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT u.day,
                    COALESCE(SUM(CASE WHEN a.category = 'game' THEN u.seconds END), 0),
                    COALESCE(SUM(CASE WHEN a.category = 'app' THEN u.seconds END), 0)
             FROM usage u JOIN apps a ON a.id = u.app_id
             WHERE a.ignored = 0 AND u.day BETWEEN ?1 AND ?2
             GROUP BY u.day ORDER BY u.day",
        )?;
        let rows = stmt.query_map(params![from, to], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })?;
        rows.collect()
    }

    /// (game_seconds, total_seconds) for one day.
    pub fn day_split(&self, day: &str) -> (i64, i64) {
        self.daily_totals(day, day)
            .ok()
            .and_then(|v| v.into_iter().next())
            .map(|(_, g, a)| (g, g + a))
            .unwrap_or((0, 0))
    }

    pub fn total_seconds(&self, from: &str, to: &str) -> i64 {
        self.daily_totals(from, to).map(|v| v.iter().map(|(_, g, a)| g + a).sum()).unwrap_or(0)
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

    /// Most recent sessions across all programs (for the Overview).
    pub fn recent_sessions(&self, limit: i64) -> Result<Vec<RecentSession>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.name, a.category, s.start_ts, s.end_ts
             FROM sessions s JOIN apps a ON a.id = s.app_id
             WHERE a.ignored = 0
             ORDER BY s.start_ts DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(RecentSession { name: r.get(0)?, category: r.get(1)?, start: r.get(2)?, end: r.get(3)? })
        })?;
        rows.collect()
    }

    /// Flat rows for CSV export: (day, program name, category, seconds).
    pub fn export_rows(&self) -> Result<Vec<(String, String, String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT u.day, a.name, a.category, u.seconds
             FROM usage u JOIN apps a ON a.id = u.app_id
             WHERE a.ignored = 0 ORDER BY u.day, u.seconds DESC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    }

    /// Consistent copy of the whole database (safe while tracking runs).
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
        let id = db.ensure_app("hades.exe", "").unwrap();
        db.set_category(id, "game").unwrap();
        db.add_usage("2020-01-01", id, 60).unwrap();
        db.add_usage("2020-01-01", id, 40).unwrap();
        db.add_usage("2026-12-16", id, 10).unwrap();
        assert_eq!(db.total_seconds(ALL_FROM, ALL_TO), 110);
        assert_eq!(db.day_split("2020-01-01"), (100, 100));
    }

    #[test]
    fn ensure_app_is_idempotent_for_name_only_entries() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let a = db.ensure_app("eldenring.exe", "").unwrap();
        let b = db.ensure_app("eldenring.exe", "").unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn sessions_are_counted_and_listed() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let id = db.ensure_app("x.exe", "").unwrap();
        db.add_session(id, "2026-12-16", 1000, 1600).unwrap();
        db.add_session(id, "2026-12-16", 2000, 2300).unwrap();
        let rows = db.list_usage(ALL_FROM, ALL_TO).unwrap();
        assert_eq!(rows[0].sessions, 2);
        assert_eq!(rows[0].longest, 600);
        assert_eq!(db.recent_sessions(10).unwrap().len(), 2);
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

impl Db {
    pub fn optimize_storage(&self) -> Result<(), String> {
        self.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA optimize; VACUUM;")
            .map_err(|e| e.to_string())
    }
}