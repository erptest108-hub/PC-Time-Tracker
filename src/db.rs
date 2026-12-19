//! SQLite storage in %APPDATA%\PCTimeTracker\usage.db
//!   apps        one row per program, with decoupled launch_path + lossless merged_into support
//!   app_aliases merged launcher/duplicate executable keys mapped to a parent game/app id
//!   usage       seconds per program per day                (kept forever)
//!   hourly      seconds per hour of the day                 (kept forever)
//!   sessions    every continuous run of a program           (kept forever)
//!   contexts    window title / site / project seconds/day   (kept forever)
//!   settings    preferences and one-time migration flags

use rusqlite::{params, Connection, OptionalExtension, Result};
use std::collections::HashMap;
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
    CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS app_aliases (
        alias_key TEXT PRIMARY KEY,
        parent_id INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS contexts (
        day TEXT NOT NULL,
        app_id INTEGER NOT NULL,
        title TEXT NOT NULL,
        seconds INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (day, app_id, title));";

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
    #[allow(dead_code)]
    pub suggested: bool,  // seen fullscreen - might be a game
    pub favorite: bool,
    pub seconds: i64,     // combined with any merged children in range
    pub sessions: i64,    // combined with any merged children in range
    pub longest: i64,     // longest single session in range
    pub last_ts: i64,     // last time it or a merged child ran
    pub note: String,     // "where I left off" objective
    pub status: String,   // "", playing, backlog, completed, dropped
    pub launch_path: String, // optional custom launcher .exe / .lnk / .url / URI
    pub launch_args: String, // optional launch arguments
    pub target_secs: i64,    // completion goal in seconds (0 = none)
    pub tag: String,         // "", "focus", "neutral", "distraction"
    #[allow(dead_code)]
    pub merged_into: i64,    // 0 = top-level, >0 = merged into parent app id
}

impl AppRow {
    pub fn effective_launch(&self) -> &str {
        if !self.launch_path.trim().is_empty() {
            self.launch_path.trim()
        } else {
            self.path.trim()
        }
    }

    pub fn has_launch_target(&self) -> bool {
        !self.effective_launch().is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct MergedPair {
    pub child_id: i64,
    pub child_name: String,
    pub child_exe: String,
    pub child_secs: i64,
    pub child_sessions: i64,
    #[allow(dead_code)]
    pub parent_id: i64,
    pub parent_name: String,
    #[allow(dead_code)]
    pub parent_category: String,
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
        ensure_column(&conn, "apps", "launch_path", "TEXT NOT NULL DEFAULT ''")?;
        ensure_column(&conn, "apps", "launch_args", "TEXT NOT NULL DEFAULT ''")?;
        ensure_column(&conn, "apps", "target_secs", "INTEGER NOT NULL DEFAULT 0")?;
        ensure_column(&conn, "apps", "tag", "TEXT NOT NULL DEFAULT ''")?;
        ensure_column(&conn, "apps", "merged_into", "INTEGER NOT NULL DEFAULT 0")?;
        refresh_names(&conn)?;
        Ok(Self { conn })
    }

    pub fn begin(&self) {
        let _ = self.conn.execute_batch("BEGIN");
    }

    pub fn commit(&self) {
        let _ = self.conn.execute_batch("COMMIT");
    }

    fn alias_target(&self, key: &str, exe: &str) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT a.parent_id FROM app_aliases a
                 JOIN apps p ON p.id = a.parent_id
                 WHERE lower(a.alias_key) IN (lower(?1), lower(?2)) AND p.merged_into = 0
                 LIMIT 1",
                params![key, exe],
                |r| r.get(0),
            )
            .optional()
    }

    /// Find or create a program, routing merged launcher/duplicate aliases to their parent.
    pub fn ensure_app(&self, exe: &str, path: &str) -> Result<i64> {
        let exe = exe.to_lowercase();
        let key = if path.is_empty() { exe.clone() } else { path.to_lowercase() };
        if let Some(parent_id) = self.alias_target(&key, &exe)? {
            return Ok(parent_id);
        }
        if let Some((id, merged_into)) = self
            .conn
            .query_row("SELECT id, merged_into FROM apps WHERE key = ?1", params![key], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .optional()?
        {
            return Ok(if merged_into > 0 { merged_into } else { id });
        }
        if !path.is_empty() {
            if let Some((id, merged_into)) = self
                .conn
                .query_row("SELECT id, merged_into FROM apps WHERE key = ?1", params![exe], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
                })
                .optional()?
            {
                self.conn.execute("UPDATE apps SET key = ?2, path = ?3 WHERE id = ?1", params![id, key, path])?;
                return Ok(if merged_into > 0 { merged_into } else { id });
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

    /// Losslessly merges `source_id` into `target_id`: preserves source_id's own rows & sessions.
    pub fn merge_apps(&self, source_id: i64, target_id: i64) -> Result<()> {
        if source_id == target_id {
            return Ok(());
        }
        let (src_key, src_exe): (String, String) = self.conn.query_row(
            "SELECT key, exe FROM apps WHERE id = ?1",
            params![source_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let target_parent: Option<i64> = self
            .conn
            .query_row("SELECT merged_into FROM apps WHERE id = ?1", params![target_id], |r| r.get(0))
            .optional()?;
        let Some(t_merged) = target_parent else { return Ok(()) };
        let final_target = if t_merged > 0 { t_merged } else { target_id };
        if final_target == source_id {
            return Ok(());
        }

        self.conn.execute_batch("BEGIN")?;
        let step = (|| -> Result<()> {
            self.conn.execute(
                "UPDATE apps SET merged_into = ?2 WHERE merged_into = ?1",
                params![source_id, final_target],
            )?;
            self.conn.execute(
                "UPDATE app_aliases SET parent_id = ?2 WHERE parent_id = ?1",
                params![source_id, final_target],
            )?;
            self.conn.execute(
                "UPDATE apps SET merged_into = ?2 WHERE id = ?1",
                params![source_id, final_target],
            )?;
            self.conn.execute(
                "INSERT OR REPLACE INTO app_aliases (alias_key, parent_id) VALUES (?1, ?2)",
                params![src_key, final_target],
            )?;
            let shared_runtimes = ["javaw.exe", "java.exe", "python.exe", "pythonw.exe", "node.exe", "cmd.exe"];
            if !src_exe.is_empty() && src_exe != src_key && !shared_runtimes.contains(&src_exe.as_str()) {
                self.conn.execute(
                    "INSERT OR REPLACE INTO app_aliases (alias_key, parent_id) VALUES (?1, ?2)",
                    params![src_exe, final_target],
                )?;
            }
            Ok(())
        })();

        match step {
            Ok(()) => self.conn.execute_batch("COMMIT"),
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Transactionally restores a merged child entry back into a standalone game/app
    /// with case-insensitive alias cleanup and exact historical usage & sessions intact.
    pub fn demerge_app(&self, child_id: i64) -> Result<()> {
        let (key, exe, path): (String, String, String) = self.conn.query_row(
            "SELECT key, exe, path FROM apps WHERE id = ?1",
            params![child_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        self.conn.execute_batch("BEGIN")?;
        let step = (|| -> Result<()> {
            self.conn.execute(
                "UPDATE apps SET merged_into = 0, ignored = 0 WHERE id = ?1",
                params![child_id],
            )?;
            self.conn.execute(
                "DELETE FROM app_aliases
                 WHERE lower(alias_key) = lower(?1)
                    OR lower(alias_key) = lower(?2)
                    OR (?3 <> '' AND lower(alias_key) = lower(?3))",
                params![key, exe, path],
            )?;
            Ok(())
        })();

        match step {
            Ok(()) => self.conn.execute_batch("COMMIT"),
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Lists all child entries currently merged into `parent_id`, with their own historical totals.
    pub fn merged_children(&self, parent_id: i64) -> Vec<AppRow> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT a.id, a.key, a.exe, a.name, a.path, a.category, a.suggested, a.favorite,
                    COALESCE((SELECT SUM(u.seconds) FROM usage u WHERE u.app_id = a.id), 0),
                    (SELECT COUNT(*) FROM sessions s WHERE s.app_id = a.id),
                    COALESCE((SELECT MAX(s.end_ts - s.start_ts) FROM sessions s WHERE s.app_id = a.id), 0),
                    COALESCE((SELECT MAX(s.end_ts) FROM sessions s WHERE s.app_id = a.id), 0),
                    a.note, a.status, a.launch_path, a.launch_args, a.target_secs, a.tag, a.merged_into
             FROM apps a
             WHERE a.merged_into = ?1
             ORDER BY a.name COLLATE NOCASE",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![parent_id], map_app_row) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Returns every merged child -> parent relationship across the entire database.
    pub fn all_merged_pairs(&self) -> Vec<MergedPair> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT c.id, c.name, c.exe,
                    COALESCE((SELECT SUM(u.seconds) FROM usage u WHERE u.app_id = c.id), 0),
                    (SELECT COUNT(*) FROM sessions s WHERE s.app_id = c.id),
                    p.id, p.name, p.category
             FROM apps c
             JOIN apps p ON p.id = c.merged_into
             WHERE c.merged_into > 0
             ORDER BY p.name COLLATE NOCASE, c.name COLLATE NOCASE",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok(MergedPair {
                child_id: r.get(0)?,
                child_name: r.get(1)?,
                child_exe: r.get(2)?,
                child_secs: r.get(3)?,
                child_sessions: r.get(4)?,
                parent_id: r.get(5)?,
                parent_name: r.get(6)?,
                parent_category: r.get(7)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn merged_count_map(&self) -> HashMap<i64, usize> {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT merged_into, COUNT(*) FROM apps WHERE merged_into > 0 GROUP BY merged_into",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
                for (pid, cnt) in rows.flatten() {
                    map.insert(pid, cnt as usize);
                }
            }
        }
        map
    }

    #[allow(dead_code)]
    pub fn aliases_for(&self, parent_id: i64) -> Vec<String> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT DISTINCT alias_key FROM app_aliases WHERE parent_id = ?1 ORDER BY alias_key",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![parent_id], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    #[allow(dead_code)]
    pub fn clear_aliases(&self, parent_id: i64) -> Result<()> {
        self.conn.execute("UPDATE apps SET merged_into = 0 WHERE merged_into = ?1", params![parent_id])?;
        self.conn.execute("DELETE FROM app_aliases WHERE parent_id = ?1", params![parent_id])?;
        Ok(())
    }

    pub fn set_launch_target(&self, id: i64, launch_path: &str, launch_args: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE apps SET launch_path = ?2, launch_args = ?3 WHERE id = ?1",
            params![id, launch_path.trim(), launch_args.trim()],
        )?;
        Ok(())
    }

    pub fn set_target_secs(&self, id: i64, target_secs: i64) -> Result<()> {
        self.conn.execute("UPDATE apps SET target_secs = ?2 WHERE id = ?1", params![id, target_secs.max(0)])?;
        Ok(())
    }

    pub fn set_tag(&self, id: i64, tag: &str) -> Result<()> {
        self.conn.execute("UPDATE apps SET tag = ?2 WHERE id = ?1", params![id, tag])?;
        Ok(())
    }

    pub fn add_context(&self, day: &str, app_id: i64, title: &str, seconds: i64) -> Result<()> {
        let clean = title.trim();
        if clean.is_empty() || seconds <= 0 {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO contexts (day, app_id, title, seconds) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(day, app_id, title) DO UPDATE SET seconds = seconds + excluded.seconds",
            params![day, app_id, clean, seconds],
        )?;
        Ok(())
    }

    pub fn top_contexts(&self, app_id: i64, limit: i64) -> Vec<(String, i64)> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT title, SUM(seconds) AS total
             FROM contexts
             WHERE app_id = ?1 OR app_id IN (SELECT id FROM apps WHERE merged_into = ?1)
             GROUP BY title
             ORDER BY total DESC
             LIMIT ?2",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![app_id, limit], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) else {
            return Vec::new();
        };
        rows.flatten().collect()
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

    pub fn ignored_keys(&self) -> Vec<String> {
        let Ok(mut stmt) = self.conn.prepare("SELECT key FROM apps WHERE ignored = 1") else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn delete_app(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE apps SET merged_into = 0 WHERE merged_into = ?1", params![id])?;
        self.conn.execute("DELETE FROM usage WHERE app_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM sessions WHERE app_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM contexts WHERE app_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM app_aliases WHERE parent_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM apps WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn erase_usage(&self) -> Result<()> {
        self.conn.execute("DELETE FROM usage", [])?;
        self.conn.execute("DELETE FROM hourly", [])?;
        self.conn.execute("DELETE FROM sessions", [])?;
        self.conn.execute("DELETE FROM contexts", [])?;
        Ok(())
    }

    fn query_apps(&self, from: &str, to: &str, ignored: bool) -> Result<Vec<AppRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.key, a.exe, a.name, a.path, a.category, a.suggested, a.favorite,
                    COALESCE((SELECT SUM(u.seconds) FROM usage u
                              WHERE (u.app_id = a.id OR u.app_id IN (SELECT id FROM apps c WHERE c.merged_into = a.id))
                                AND u.day BETWEEN ?1 AND ?2), 0) AS secs,
                    (SELECT COUNT(*) FROM sessions s
                     WHERE (s.app_id = a.id OR s.app_id IN (SELECT id FROM apps c WHERE c.merged_into = a.id))
                       AND s.day BETWEEN ?1 AND ?2) AS nsess,
                    COALESCE((SELECT MAX(s.end_ts - s.start_ts) FROM sessions s
                              WHERE (s.app_id = a.id OR s.app_id IN (SELECT id FROM apps c WHERE c.merged_into = a.id))
                                AND s.day BETWEEN ?1 AND ?2), 0) AS longest,
                    COALESCE((SELECT MAX(s.end_ts) FROM sessions s
                              WHERE (s.app_id = a.id OR s.app_id IN (SELECT id FROM apps c WHERE c.merged_into = a.id))), 0) AS last_ts,
                    a.note, a.status, a.launch_path, a.launch_args, a.target_secs, a.tag, a.merged_into
             FROM apps a
             WHERE a.ignored = ?3 AND a.merged_into = 0
             ORDER BY secs DESC, a.name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![from, to, ignored as i64], map_app_row)?;
        rows.collect()
    }

    pub fn list_usage(&self, from: &str, to: &str) -> Result<Vec<AppRow>> {
        self.query_apps(from, to, false)
    }

    pub fn list_ignored(&self) -> Result<Vec<AppRow>> {
        self.query_apps(ALL_FROM, ALL_TO, true)
    }

    pub fn daily_totals(&self, from: &str, to: &str) -> Result<Vec<(String, i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT u.day,
                    COALESCE(SUM(CASE WHEN COALESCE(p.category, a.category) = 'game' THEN u.seconds END), 0),
                    COALESCE(SUM(CASE WHEN COALESCE(p.category, a.category) = 'app' THEN u.seconds END), 0)
             FROM usage u
             JOIN apps a ON a.id = u.app_id
             LEFT JOIN apps p ON p.id = a.merged_into AND a.merged_into > 0
             WHERE COALESCE(p.ignored, a.ignored) = 0 AND u.day BETWEEN ?1 AND ?2
             GROUP BY u.day ORDER BY u.day",
        )?;
        let rows = stmt.query_map(params![from, to], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })?;
        rows.collect()
    }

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

    pub fn recent_sessions(&self, limit: i64) -> Result<Vec<RecentSession>> {
        let mut stmt = self.conn.prepare(
            "SELECT COALESCE(p.name, a.name), COALESCE(p.category, a.category), s.start_ts, s.end_ts
             FROM sessions s
             JOIN apps a ON a.id = s.app_id
             LEFT JOIN apps p ON p.id = a.merged_into AND a.merged_into > 0
             WHERE COALESCE(p.ignored, a.ignored) = 0
             ORDER BY s.start_ts DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(RecentSession { name: r.get(0)?, category: r.get(1)?, start: r.get(2)?, end: r.get(3)? })
        })?;
        rows.collect()
    }

    pub fn export_rows(&self) -> Result<Vec<(String, String, String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT u.day, COALESCE(p.name, a.name), COALESCE(p.category, a.category), SUM(u.seconds)
             FROM usage u
             JOIN apps a ON a.id = u.app_id
             LEFT JOIN apps p ON p.id = a.merged_into AND a.merged_into > 0
             WHERE COALESCE(p.ignored, a.ignored) = 0
             GROUP BY u.day, COALESCE(p.id, a.id)
             ORDER BY u.day, SUM(u.seconds) DESC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    }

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

    pub fn optimize_storage(&self) -> Result<(), String> {
        self.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA optimize; VACUUM;")
            .map_err(|e| e.to_string())
    }
}

fn map_app_row(r: &rusqlite::Row<'_>) -> Result<AppRow> {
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
        launch_path: r.get(14)?,
        launch_args: r.get(15)?,
        target_secs: r.get(16)?,
        tag: r.get(17)?,
        merged_into: r.get(18)?,
    })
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
    fn merge_and_demerge_preserves_exact_history() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let launcher = db.ensure_app("silverpalacelauncher.exe", "").unwrap();
        let main_game = db.ensure_app("silverpalace.exe", "").unwrap();
        db.set_category(main_game, "game").unwrap();
        db.add_usage("2026-12-16", launcher, 120).unwrap();
        db.add_usage("2026-12-16", main_game, 300).unwrap();
        db.add_session(launcher, "2026-12-16", 100, 220).unwrap();
        db.add_session(main_game, "2026-12-16", 300, 600).unwrap();

        db.merge_apps(launcher, main_game).unwrap();
        let rows = db.list_usage(ALL_FROM, ALL_TO).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, main_game);
        assert_eq!(rows[0].seconds, 420);
        assert_eq!(rows[0].sessions, 2);
        assert_eq!(db.ensure_app("silverpalacelauncher.exe", "").unwrap(), main_game);

        db.demerge_app(launcher).unwrap();
        let after = db.list_usage(ALL_FROM, ALL_TO).unwrap();
        assert_eq!(after.len(), 2);
        let g = after.iter().find(|r| r.id == main_game).unwrap();
        let l = after.iter().find(|r| r.id == launcher).unwrap();
        assert_eq!(g.seconds, 300);
        assert_eq!(g.sessions, 1);
        assert_eq!(l.seconds, 120);
        assert_eq!(l.sessions, 1);
    }

    #[test]
    fn demerge_handles_case_mismatch_and_lists_pairs() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let a = db.ensure_app("Hollow Knight Silksong.exe", r"C:\Games\Silksong.exe").unwrap();
        let b = db.ensure_app("SilverPalace.exe", r"C:\Games\SilverPalace.exe").unwrap();
        db.add_usage("2026-12-16", a, 90).unwrap();
        db.add_session(a, "2026-12-16", 10, 100).unwrap();
        db.merge_apps(a, b).unwrap();
        assert_eq!(db.all_merged_pairs().len(), 1);
        assert_eq!(db.merged_count_map().get(&b).copied(), Some(1));

        db.conn
            .execute(
                "INSERT OR REPLACE INTO app_aliases (alias_key, parent_id) VALUES ('HOLLOW KNIGHT SILKSONG.EXE', ?1)",
                params![b],
            )
            .unwrap();

        db.demerge_app(a).unwrap();
        assert!(db.all_merged_pairs().is_empty());
        assert_eq!(db.ensure_app("hollow knight silksong.exe", r"C:\Games\Silksong.exe").unwrap(), a);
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