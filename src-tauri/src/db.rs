//! SQLite storage: schema migrations, sessions, events, the daily rollup, app info and settings.

use crate::timeutil::{split_days, Zone, MAX_DAY_START_HOUR};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub type Result<T> = rusqlite::Result<T>;

/// Settings key for the hour a day starts at (0 to 11; 0 is midnight).
pub const DAY_START_KEY: &str = "day_start_hour";

/// Each entry upgrades the schema by one version. Never edit an old entry; append a new one.
const MIGRATIONS: &[&str] = &[
    // v1: initial schema
    "CREATE TABLE sessions (id INTEGER PRIMARY KEY,
                            start_ts INTEGER NOT NULL,
                            end_ts   INTEGER NOT NULL,
                            app      TEXT NOT NULL);
     CREATE INDEX idx_sessions_start ON sessions(start_ts);
     CREATE TABLE events (id INTEGER PRIMARY KEY,
                          ts   INTEGER NOT NULL,
                          type TEXT NOT NULL);
     CREATE INDEX idx_events_ts ON events(ts);
     CREATE TABLE daily_app_totals (date    TEXT NOT NULL,
                                    app     TEXT NOT NULL,
                                    seconds INTEGER NOT NULL,
                                    PRIMARY KEY (date, app));
     CREATE TABLE app_info (app TEXT PRIMARY KEY,
                            display_name TEXT,
                            category TEXT NOT NULL DEFAULT 'Other',
                            excluded INTEGER NOT NULL DEFAULT 0);
     CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);",
    // v2: lets the Apps page read one program's sessions without scanning the whole table
    "CREATE INDEX idx_sessions_app ON sessions(app, start_ts);",
];

fn is_corrupt(e: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if matches!(f.code, DatabaseCorrupt | NotADatabase))
}

/// `data.db.broken-2026-12-05`, with a counter added if that name is already taken.
fn broken_name(path: &Path) -> std::path::PathBuf {
    let day = chrono::Local::now().format("%Y-%m-%d");
    let base = format!("{}.broken-{day}", path.display());
    let mut candidate = std::path::PathBuf::from(&base);
    let mut n = 2;
    while candidate.exists() {
        candidate = std::path::PathBuf::from(format!("{base}-{n}"));
        n += 1;
    }
    candidate
}

/// A session that is still being extended in memory.
/// `flushed_end_ts` is the end time already written to the database and the rollup.
#[derive(Debug, Clone)]
pub struct OpenSession {
    pub id: Option<i64>,
    pub app: String,
    pub start_ts: i64,
    pub end_ts: i64,
    pub flushed_end_ts: i64,
}

impl OpenSession {
    pub fn new(app: &str, start_ts: i64) -> Self {
        Self { id: None, app: app.to_string(), start_ts, end_ts: start_ts, flushed_end_ts: start_ts }
    }
}

pub struct Db {
    conn: Connection,
    zone: Zone,
}

impl Db {
    pub fn open(path: &Path, zone: Zone) -> Result<Db> {
        let conn = Connection::open(path)?;
        Self::init(conn, zone)
    }

    /// Opens an existing database for reading and light writes (no migrations, no pragmas
    /// beyond a busy timeout). Used by commands while the collector owns the main connection.
    pub fn open_existing(path: &Path, zone: Zone) -> Result<Db> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Db { conn, zone })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// Opens the database. If the file is unreadable (corrupted or not a database at all), it is
    /// renamed to `data.db.broken-<date>` together with its WAL files and a fresh database is
    /// created. Returns the new name of the broken file in that case. Any other error (a locked
    /// file, no permission) is returned as is, without touching the data.
    pub fn open_or_recover(path: &Path, zone: Zone) -> std::result::Result<(Db, Option<std::path::PathBuf>), String> {
        match Db::open(path, zone) {
            Ok(db) => Ok((db, None)),
            Err(e) if is_corrupt(&e) => {
                log::error!("database cannot be opened ({e}); moving it aside and starting a new one");
                let broken = broken_name(path);
                std::fs::rename(path, &broken).map_err(|e| format!("could not move the broken database: {e}"))?;
                for ext in ["-wal", "-shm"] {
                    let from = std::path::PathBuf::from(format!("{}{ext}", path.display()));
                    if from.exists() {
                        let _ = std::fs::rename(&from, format!("{}{ext}", broken.display()));
                    }
                }
                let db = Db::open(path, zone).map_err(|e| format!("could not create a new database: {e}"))?;
                Ok((db, Some(broken)))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn zone(&self) -> Zone {
        self.zone
    }

    pub fn set_zone(&mut self, zone: Zone) {
        self.zone = zone;
    }

    /// The saved hour a day starts at; midnight when none was chosen.
    pub fn saved_day_start_hour(&self) -> Result<u32> {
        let v = self.get_setting(DAY_START_KEY)?;
        Ok(v.and_then(|v| v.parse::<u32>().ok()).unwrap_or(0).min(MAX_DAY_START_HOUR))
    }

    /// Moves the start of the day to `hour`, saves it, and rebuilds `daily_app_totals` from
    /// `sessions` so every stored day is split the new way. One transaction: if it fails,
    /// nothing changes.
    pub fn set_day_start_hour(&mut self, hour: u32) -> Result<()> {
        use std::collections::HashMap;
        let zone = self.zone.with_start_hour(hour);
        let tx = self.conn.transaction()?;
        let mut totals: HashMap<(String, String), i64> = HashMap::new();
        {
            let mut st = tx.prepare("SELECT start_ts, end_ts, app FROM sessions")?;
            let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
            for row in rows {
                let (start, end, app) = row?;
                for (date, secs) in split_days(zone, start, end) {
                    *totals.entry((date, app.clone())).or_default() += secs;
                }
            }
        }
        tx.execute("DELETE FROM daily_app_totals", [])?;
        {
            let mut ins = tx.prepare("INSERT INTO daily_app_totals(date,app,seconds) VALUES(?1,?2,?3)")?;
            for ((date, app), secs) in totals.into_iter().filter(|(_, s)| *s > 0) {
                ins.execute(params![date, app, secs])?;
            }
        }
        tx.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![DAY_START_KEY, zone.start_hour().to_string()],
        )?;
        tx.commit()?;
        self.zone = zone;
        // The rebuild rewrote the whole table into the write-ahead log.
        self.truncate_wal();
        Ok(())
    }

    #[cfg(test)]
    pub fn open_in_memory(zone: Zone) -> Result<Db> {
        Self::init(Connection::open_in_memory()?, zone)
    }

    fn init(conn: Connection, zone: Zone) -> Result<Db> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // journal_mode returns a row, so it has to be read as a query.
        let _mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);")?;
        let mut db = Db { conn, zone };
        db.migrate()?;
        Ok(db)
    }

    pub fn schema_version(&self) -> Result<usize> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key='schema_version'", [], |r| r.get(0))
            .optional()?;
        Ok(v.and_then(|s| s.parse().ok()).unwrap_or(0))
    }

    fn migrate(&mut self) -> Result<()> {
        let current = self.schema_version()?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO meta(key,value) VALUES('schema_version',?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![(i + 1).to_string()],
            )?;
            tx.commit()?;
            log::info!("database migrated to schema v{}", i + 1);
        }
        Ok(())
    }

    /// Writes the open session (insert on first call, update afterwards) and adds only the newly
    /// covered seconds to `daily_app_totals`, all in one transaction so the rollup always matches.
    pub fn persist_session(&mut self, s: &mut OpenSession) -> Result<()> {
        if s.id.is_none() && s.end_ts <= s.start_ts {
            return Ok(()); // zero-length: nothing to store
        }
        if s.id.is_some() && s.end_ts == s.flushed_end_ts {
            return Ok(());
        }
        let parts = split_days(self.zone, s.flushed_end_ts, s.end_ts);
        let tx = self.conn.transaction()?;
        let id = match s.id {
            Some(id) => {
                tx.execute("UPDATE sessions SET end_ts=?1 WHERE id=?2", params![s.end_ts, id])?;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO sessions(start_ts,end_ts,app) VALUES(?1,?2,?3)",
                    params![s.start_ts, s.end_ts, s.app],
                )?;
                tx.last_insert_rowid()
            }
        };
        for (date, secs) in parts {
            tx.execute(
                "INSERT INTO daily_app_totals(date,app,seconds) VALUES(?1,?2,?3)
                 ON CONFLICT(date,app) DO UPDATE SET seconds = seconds + excluded.seconds",
                params![date, s.app, secs],
            )?;
        }
        tx.commit()?;
        s.id = Some(id);
        s.flushed_end_ts = s.end_ts;
        Ok(())
    }

    /// End of the most recent stored session. Sessions never overlap, so the latest start has it.
    pub fn latest_session_end(&self) -> Result<Option<i64>> {
        self.conn.query_row("SELECT end_ts FROM sessions ORDER BY start_ts DESC LIMIT 1", [], |r| r.get(0)).optional()
    }

    pub fn insert_event(&self, ts: i64, kind: &str) -> Result<()> {
        self.conn.execute("INSERT INTO events(ts,type) VALUES(?1,?2)", params![ts, kind])?;
        Ok(())
    }

    /// Records an app the first time it is seen. The category is only set on insert,
    /// so a category chosen by the user is never overwritten by the default mapping.
    pub fn upsert_app_info(&self, app: &str, display_name: Option<&str>, default_category: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO app_info(app,display_name,category) VALUES(?1,?2,?3)
             ON CONFLICT(app) DO UPDATE SET display_name = COALESCE(excluded.display_name, display_name)",
            params![app, display_name, default_category],
        )?;
        Ok(())
    }

    pub fn is_excluded(&self, app: &str) -> Result<bool> {
        let v: Option<i64> = self
            .conn
            .prepare_cached("SELECT excluded FROM app_info WHERE app=?1")?
            .query_row(params![app], |r| r.get(0))
            .optional()?;
        Ok(v.unwrap_or(0) != 0)
    }

    /// Folds the write-ahead log into the database and empties it, so a one-off change (a
    /// setting, a rebuild, a deletion) does not leave the log file larger than it needs to be.
    /// If another connection is reading at that moment, SQLite skips it; nothing is lost.
    pub fn truncate_wal(&self) {
        if let Err(e) = self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())) {
            log::warn!("could not truncate the write-ahead log: {e}");
        }
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key=?1", params![key], |r| r.get(0))
            .optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---- test helpers -------------------------------------------------------------------

    #[cfg(test)]
    pub fn sessions(&self) -> Vec<(i64, i64, String)> {
        let mut st = self.conn.prepare("SELECT start_ts,end_ts,app FROM sessions ORDER BY start_ts,id").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(|r| r.unwrap()).collect()
    }

    #[cfg(test)]
    pub fn events(&self) -> Vec<(i64, String)> {
        let mut st = self.conn.prepare("SELECT ts,type FROM events ORDER BY id").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect()
    }

    #[cfg(test)]
    pub fn rollup(&self) -> Vec<(String, String, i64)> {
        let mut st = self.conn.prepare("SELECT date,app,seconds FROM daily_app_totals ORDER BY date,app").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(|r| r.unwrap()).collect()
    }

    /// Recomputes the rollup from `sessions` alone. Must always equal `rollup()`.
    #[cfg(test)]
    pub fn rollup_from_sessions(&self) -> Vec<(String, String, i64)> {
        use std::collections::BTreeMap;
        let mut m: BTreeMap<(String, String), i64> = BTreeMap::new();
        for (s, e, app) in self.sessions() {
            for (date, secs) in split_days(self.zone, s, e) {
                *m.entry((date, app.clone())).or_default() += secs;
            }
        }
        m.into_iter().filter(|(_, v)| *v > 0).map(|((d, a), v)| (d, a, v)).collect()
    }

    #[cfg(test)]
    pub fn app_info(&self, app: &str) -> Option<(Option<String>, String, bool)> {
        self.conn
            .query_row("SELECT display_name,category,excluded FROM app_info WHERE app=?1", params![app], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0))
            })
            .optional()
            .unwrap()
    }

    #[cfg(test)]
    pub fn set_excluded(&self, app: &str, excluded: bool) {
        self.conn.execute("UPDATE app_info SET excluded=?2 WHERE app=?1", params![app, excluded as i64]).unwrap();
    }

    #[cfg(test)]
    pub fn set_category(&self, app: &str, category: &str) {
        self.conn.execute("UPDATE app_info SET category=?2 WHERE app=?1", params![app, category]).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn db() -> Db {
        Db::open_in_memory(Zone::fixed(FixedOffset::east_opt(0).unwrap())).unwrap()
    }

    #[test]
    fn migrates_to_latest_and_is_idempotent() {
        let mut d = db();
        assert_eq!(d.schema_version().unwrap(), MIGRATIONS.len());
        d.migrate().unwrap();
        assert_eq!(d.schema_version().unwrap(), MIGRATIONS.len());
    }

    #[test]
    fn persist_inserts_then_updates_and_rollup_matches() {
        let mut d = db();
        let mut s = OpenSession::new("a.exe", 1_710_064_800);
        s.end_ts += 60;
        d.persist_session(&mut s).unwrap();
        s.end_ts += 120;
        d.persist_session(&mut s).unwrap();
        d.persist_session(&mut s).unwrap(); // no-op
        assert_eq!(d.sessions(), vec![(1_710_064_800, 1_710_064_980, "a.exe".to_string())]);
        assert_eq!(d.rollup(), d.rollup_from_sessions());
        assert_eq!(d.rollup()[0].2, 180);
    }

    #[test]
    fn zero_length_session_is_not_stored() {
        let mut d = db();
        let mut s = OpenSession::new("a.exe", 100);
        d.persist_session(&mut s).unwrap();
        assert!(d.sessions().is_empty());
        assert!(d.rollup().is_empty());
    }

    #[test]
    fn changing_the_day_start_rebuilds_the_rollup() {
        let mut d = db();
        // 2024-03-10 22:00 -> 2024-03-11 02:00 UTC
        let mut s = OpenSession::new("a.exe", 1_710_108_000);
        s.end_ts = s.start_ts + 4 * 3600;
        d.persist_session(&mut s).unwrap();
        assert_eq!(d.rollup().len(), 2, "split at midnight");

        d.set_day_start_hour(4).unwrap();
        assert_eq!(d.saved_day_start_hour().unwrap(), 4);
        assert_eq!(d.rollup(), vec![("2024-03-10".into(), "a.exe".into(), 4 * 3600)]);
        assert_eq!(d.rollup(), d.rollup_from_sessions());

        // A session still being extended goes on matching after the switch.
        s.end_ts += 3 * 3600; // to 05:00, past the new start of the 11th
        d.persist_session(&mut s).unwrap();
        assert_eq!(d.rollup(), d.rollup_from_sessions());
        assert_eq!(d.rollup()[1], ("2024-03-11".into(), "a.exe".into(), 3600));

        d.set_day_start_hour(0).unwrap();
        assert_eq!(d.rollup(), d.rollup_from_sessions());
    }

    #[test]
    fn midnight_crossing_is_split_in_rollup_only() {
        let mut d = db();
        let mut s = OpenSession::new("a.exe", 1_710_113_400); // 23:30 UTC
        s.end_ts += 1800;
        d.persist_session(&mut s).unwrap(); // flush before midnight
        s.end_ts += 2700;
        d.persist_session(&mut s).unwrap(); // flush after midnight
        assert_eq!(d.sessions().len(), 1);
        assert_eq!(
            d.rollup(),
            vec![
                ("2024-03-10".into(), "a.exe".into(), 1800),
                ("2024-03-11".into(), "a.exe".into(), 2700),
            ]
        );
        assert_eq!(d.rollup(), d.rollup_from_sessions());
    }

    #[test]
    fn app_info_never_overwrites_user_category() {
        let d = db();
        d.upsert_app_info("code.exe", Some("Code"), "Work").unwrap();
        d.set_category("code.exe", "Study");
        d.upsert_app_info("code.exe", Some("Visual Studio Code"), "Work").unwrap();
        let (name, cat, _) = d.app_info("code.exe").unwrap();
        assert_eq!(name.as_deref(), Some("Visual Studio Code"));
        assert_eq!(cat, "Study");
    }

    #[test]
    fn migration_from_v1_keeps_existing_data() {
        let dir = std::env::temp_dir().join(format!("thamrai-mig-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("data.db");
        let _ = std::fs::remove_file(&path);
        {
            // a database as the first version left it
            let c = Connection::open(&path).unwrap();
            c.execute_batch("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);").unwrap();
            c.execute_batch(MIGRATIONS[0]).unwrap();
            c.execute("INSERT INTO meta VALUES('schema_version','1')", []).unwrap();
            c.execute("INSERT INTO sessions(start_ts,end_ts,app) VALUES(100,200,'a.exe')", []).unwrap();
            c.execute("INSERT INTO daily_app_totals VALUES('2024-03-10','a.exe',100)", []).unwrap();
        }
        let db = Db::open(&path, Zone::local(0)).unwrap();
        assert_eq!(db.schema_version().unwrap(), 2);
        assert_eq!(db.sessions(), vec![(100, 200, "a.exe".to_string())]);
        assert_eq!(db.rollup(), vec![("2024-03-10".into(), "a.exe".into(), 100)]);
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn a_broken_database_is_moved_aside_and_replaced() {
        let dir = std::env::temp_dir().join(format!("thamrai-broken-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("data.db");
        let garbage = b"this is definitely not a sqlite database file ".repeat(200);
        std::fs::write(&path, &garbage).unwrap();
        let (db, broken) = Db::open_or_recover(&path, Zone::local(0)).unwrap();
        let broken = broken.expect("should report the moved file");
        assert!(broken.file_name().unwrap().to_string_lossy().starts_with("data.db.broken-"));
        assert_eq!(std::fs::read(&broken).unwrap(), garbage, "the old file is kept untouched");
        assert_eq!(db.schema_version().unwrap(), MIGRATIONS.len());
        db.set_setting("k", "v").unwrap();
        // a healthy database is not touched
        drop(db);
        let (again, none) = Db::open_or_recover(&path, Zone::local(0)).unwrap();
        assert!(none.is_none());
        assert_eq!(again.get_setting("k").unwrap().as_deref(), Some("v"));
        drop(again);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_round_trip() {
        let d = db();
        assert_eq!(d.get_setting("afk_enabled").unwrap(), None);
        d.set_setting("afk_enabled", "1").unwrap();
        d.set_setting("afk_enabled", "0").unwrap();
        assert_eq!(d.get_setting("afk_enabled").unwrap().as_deref(), Some("0"));
    }
}
