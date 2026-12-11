//! Deleting a period or everything (section 10).
//!
//! A period is cut where days start. Sessions that cross a boundary are trimmed so the
//! part outside the period stays; events inside are removed; the daily rollup rows of those dates
//! go. Programs' categories and "Don't track" flags are kept. The file is then compacted.

use crate::db::Db;
use crate::query::{state_periods, StateKind};
use crate::timeutil::{date_string, Zone};
use chrono::NaiveDate;
use rusqlite::params;

/// `[from, to)` as unix seconds, plus the first date inside and the first date after.
pub struct PeriodBounds {
    pub from: i64,
    pub to: i64,
    pub from_date: String,
    pub to_date: String,
}

pub fn period_bounds(zone: Zone, year: i32, month: Option<u32>) -> Result<PeriodBounds, String> {
    let bad = || format!("invalid period: {year}-{month:?}");
    let (first, next) = match month {
        Some(m) => {
            let first = NaiveDate::from_ymd_opt(year, m, 1).ok_or_else(bad)?;
            let next = if m == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1) } else { NaiveDate::from_ymd_opt(year, m + 1, 1) };
            (first, next.ok_or_else(bad)?)
        }
        None => (NaiveDate::from_ymd_opt(year, 1, 1).ok_or_else(bad)?, NaiveDate::from_ymd_opt(year + 1, 1, 1).ok_or_else(bad)?),
    };
    Ok(PeriodBounds { from: zone.day_start(first), to: zone.day_start(next), from_date: date_string(first), to_date: date_string(next) })
}

impl Db {
    /// Removes a year (`month` = `None`) or one month. Returns the tracked seconds removed.
    pub fn delete_period(&mut self, year: i32, month: Option<u32>, now: i64) -> Result<i64, String> {
        let b = period_bounds(self.zone(), year, month)?;
        self.delete_range(&b, now)
    }

    /// Removes every session, event and daily total. Program settings are kept.
    pub fn delete_all(&mut self, now: i64) -> Result<i64, String> {
        let removed: i64 = self
            .conn()
            .query_row("SELECT COALESCE(SUM(end_ts - start_ts), 0) FROM sessions", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let tx = self.conn_mut().transaction().map_err(|e| e.to_string())?;
        for table in ["sessions", "events", "daily_app_totals"] {
            tx.execute(&format!("DELETE FROM {table}"), []).map_err(|e| e.to_string())?;
        }
        // The tracker is still running, so say so for the timeline.
        tx.execute("INSERT INTO events(ts,type) VALUES(?1,'tracker_start')", params![now]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        self.compact();
        Ok(removed)
    }

    /// States (lock, sleep, ...) in force at `ts`; with `began_before` only those that started earlier.
    fn states_open_at(&self, ts: i64, began_before: bool) -> Result<Vec<StateKind>, String> {
        // Looking one second back keeps a state's real start visible: periods are clipped to the window.
        let periods = state_periods(self, ts - 1, ts + 1, ts + 1).map_err(|e| e.to_string())?;
        Ok(periods
            .iter()
            .filter(|p| p.start <= ts && p.end > ts && (!began_before || p.start < ts))
            .map(|p| p.kind)
            .collect())
    }

    fn delete_range(&mut self, b: &PeriodBounds, now: i64) -> Result<i64, String> {
        let (from, to) = (b.from, b.to);
        let err = |e: rusqlite::Error| e.to_string();
        let removed: i64 = self
            .conn()
            .query_row(
                "SELECT COALESCE(SUM(MIN(end_ts, ?2) - MAX(start_ts, ?1)), 0) FROM sessions WHERE start_ts < ?2 AND end_ts > ?1",
                params![from, to],
                |r| r.get(0),
            )
            .map_err(err)?;

        // A lock that began before the period and ends inside it must not run on into later time
        // once its closing event is gone, and one still open after the period must stay open.
        let reopen_ts = to.min(now);
        let open_at_from = self.states_open_at(from, true)?;
        let open_at_end = if reopen_ts > from { self.states_open_at(reopen_ts, false)? } else { Vec::new() };

        let tx = self.conn_mut().transaction().map_err(err)?;
        // A session covering the whole period becomes two: the part before and the part after.
        let spanning: Vec<(i64, i64, String)> = {
            let mut st = tx.prepare("SELECT id, end_ts, app FROM sessions WHERE start_ts < ?1 AND end_ts > ?2").map_err(err)?;
            let rows = st
                .query_map(params![from, to], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))
                .map_err(err)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(err)?;
            rows
        };
        for (id, end, app) in spanning {
            tx.execute("UPDATE sessions SET end_ts = ?1 WHERE id = ?2", params![from, id]).map_err(err)?;
            tx.execute("INSERT INTO sessions(start_ts,end_ts,app) VALUES(?1,?2,?3)", params![to, end, app]).map_err(err)?;
        }
        // Crossing the start boundary: keep the part before it.
        tx.execute("UPDATE sessions SET end_ts = ?1 WHERE start_ts < ?1 AND end_ts > ?1 AND end_ts <= ?2", params![from, to]).map_err(err)?;
        // Crossing the end boundary: keep the part after it.
        tx.execute("UPDATE sessions SET start_ts = ?2 WHERE start_ts >= ?1 AND start_ts < ?2 AND end_ts > ?2", params![from, to]).map_err(err)?;
        tx.execute("DELETE FROM sessions WHERE start_ts >= ?1 AND end_ts <= ?2", params![from, to]).map_err(err)?;

        tx.execute("DELETE FROM events WHERE ts >= ?1 AND ts < ?2", params![from, to]).map_err(err)?;
        for kind in open_at_from {
            tx.execute("INSERT INTO events(ts,type) VALUES(?1,?2)", params![from - 1, kind.event_names().1]).map_err(err)?;
        }
        for kind in open_at_end {
            tx.execute("INSERT INTO events(ts,type) VALUES(?1,?2)", params![reopen_ts, kind.event_names().0]).map_err(err)?;
        }

        tx.execute("DELETE FROM daily_app_totals WHERE date >= ?1 AND date < ?2", params![b.from_date, b.to_date]).map_err(err)?;
        tx.commit().map_err(err)?;
        self.compact();
        Ok(removed)
    }

    /// Compacts the file so deleted data frees disk space. Failure here is not fatal: the
    /// deletion itself has already been committed.
    fn compact(&mut self) {
        if let Err(e) = self.conn().execute_batch("VACUUM;") {
            log::warn!("could not compact the database: {e}");
        }
        self.truncate_wal();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::OpenSession;
    use chrono::FixedOffset;

    const MAR1: i64 = 1_709_251_200; // 2024-03-01 00:00 UTC
    const APR1: i64 = 1_711_929_600; // 2024-04-01 00:00 UTC
    const H: i64 = 3600;
    const DAY: i64 = 86_400;

    fn zone() -> Zone {
        Zone::fixed(FixedOffset::east_opt(0).unwrap())
    }

    fn db() -> Db {
        Db::open_in_memory(zone()).unwrap()
    }

    fn add(db: &mut Db, app: &str, start: i64, end: i64) {
        let mut s = OpenSession::new(app, start);
        s.end_ts = end;
        db.persist_session(&mut s).unwrap();
    }

    fn consistent(d: &Db) {
        assert_eq!(d.rollup(), d.rollup_from_sessions(), "daily_app_totals must match sessions");
    }

    #[test]
    fn bounds_cover_exactly_the_month_or_year() {
        let m = period_bounds(zone(), 2024, Some(3)).unwrap();
        assert_eq!((m.from, m.to), (MAR1, APR1));
        assert_eq!((m.from_date.as_str(), m.to_date.as_str()), ("2024-03-01", "2024-04-01"));
        let dec = period_bounds(zone(), 2024, Some(12)).unwrap();
        assert_eq!(dec.to_date, "2025-01-01");
        let y = period_bounds(zone(), 2024, None).unwrap();
        assert_eq!((y.from_date.as_str(), y.to_date.as_str()), ("2024-01-01", "2025-01-01"));
        assert!(period_bounds(zone(), 2024, Some(13)).is_err());
    }

    #[test]
    fn deleting_a_month_removes_exactly_that_month() {
        let mut d = db();
        d.upsert_app_info("a.exe", Some("Alpha"), "Study").unwrap();
        add(&mut d, "a.exe", MAR1 - 5 * DAY, MAR1 - 5 * DAY + H); // February: stays
        add(&mut d, "a.exe", MAR1 + 3 * DAY, MAR1 + 3 * DAY + 2 * H); // March: goes
        add(&mut d, "b.exe", MAR1 + 20 * DAY, MAR1 + 20 * DAY + H); // March: goes
        add(&mut d, "a.exe", APR1 + 2 * DAY, APR1 + 2 * DAY + 3 * H); // April: stays
        d.insert_event(MAR1 + DAY, "lock").unwrap();
        d.insert_event(MAR1 + DAY + 60, "unlock").unwrap();
        d.insert_event(MAR1 - DAY, "tracker_start").unwrap();
        let removed = d.delete_period(2024, Some(3), APR1 + 10 * DAY).unwrap();
        assert_eq!(removed, 3 * H);
        let left: Vec<_> = d.sessions().into_iter().map(|s| (s.1 - s.0, s.2)).collect();
        assert_eq!(left, vec![(H, "a.exe".to_string()), (3 * H, "a.exe".to_string())]);
        assert_eq!(d.events().len(), 1, "only the event outside March remains");
        assert!(d.rollup().iter().all(|r| !r.0.starts_with("2024-03")));
        assert_eq!(d.app_info("a.exe").unwrap().1, "Study", "categories are kept");
        consistent(&d);
    }

    #[test]
    fn a_session_crossing_the_end_boundary_keeps_the_part_after_it() {
        let mut d = db();
        add(&mut d, "a.exe", APR1 - 2 * H, APR1 + 3 * H); // 22:00 on Mar 31 to 03:00 on Apr 1
        let removed = d.delete_period(2024, Some(3), APR1 + 5 * DAY).unwrap();
        assert_eq!(removed, 2 * H);
        assert_eq!(d.sessions(), vec![(APR1, APR1 + 3 * H, "a.exe".to_string())]);
        assert_eq!(d.rollup(), vec![("2024-04-01".into(), "a.exe".into(), 3 * H)]);
        consistent(&d);
    }

    #[test]
    fn a_session_crossing_the_start_boundary_keeps_the_part_before_it() {
        let mut d = db();
        add(&mut d, "a.exe", MAR1 - 2 * H, MAR1 + 3 * H);
        let removed = d.delete_period(2024, Some(3), APR1 + 5 * DAY).unwrap();
        assert_eq!(removed, 3 * H);
        assert_eq!(d.sessions(), vec![(MAR1 - 2 * H, MAR1, "a.exe".to_string())]);
        assert_eq!(d.rollup(), vec![("2024-02-29".into(), "a.exe".into(), 2 * H)]);
        consistent(&d);
    }

    #[test]
    fn a_session_covering_the_whole_period_is_split_in_two() {
        let mut d = db();
        add(&mut d, "a.exe", MAR1 - H, APR1 + H);
        let removed = d.delete_period(2024, Some(3), APR1 + 5 * DAY).unwrap();
        assert_eq!(removed, APR1 - MAR1);
        assert_eq!(d.sessions(), vec![(MAR1 - H, MAR1, "a.exe".to_string()), (APR1, APR1 + H, "a.exe".to_string())]);
        consistent(&d);
    }

    #[test]
    fn deleting_a_year_removes_all_twelve_months_only() {
        let mut d = db();
        let y2023 = MAR1 - 300 * DAY;
        add(&mut d, "a.exe", y2023, y2023 + H);
        add(&mut d, "a.exe", MAR1, MAR1 + 2 * H);
        add(&mut d, "a.exe", MAR1 + 300 * DAY, MAR1 + 300 * DAY + 4 * H); // 2024-12-26
        let jan2025 = period_bounds(zone(), 2025, None).unwrap().from;
        add(&mut d, "a.exe", jan2025 + DAY, jan2025 + DAY + 8 * H);
        assert_eq!(d.delete_period(2024, None, jan2025 + 30 * DAY).unwrap(), 6 * H);
        let secs: Vec<i64> = d.sessions().iter().map(|s| s.1 - s.0).collect();
        assert_eq!(secs, vec![H, 8 * H]);
        consistent(&d);
    }

    #[test]
    fn a_lock_spanning_the_start_does_not_run_on_after_its_unlock_is_deleted() {
        let mut d = db();
        d.insert_event(MAR1 - 10 * H, "tracker_start").unwrap();
        d.insert_event(MAR1 - H, "lock").unwrap(); // locked at 23:00 on Feb 29
        d.insert_event(MAR1 + 2 * H, "unlock").unwrap(); // unlocked inside March
        d.delete_period(2024, Some(3), APR1 + 2 * DAY).unwrap();
        let p = state_periods(&d, MAR1 - DAY, APR1 + DAY, APR1 + DAY).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].start, p[0].end), (MAR1 - H, MAR1 - 1), "the lock ends where the data ends");
    }

    #[test]
    fn a_lock_still_open_after_the_period_stays_open() {
        let mut d = db();
        d.insert_event(MAR1 - 10 * H, "tracker_start").unwrap();
        d.insert_event(MAR1 + DAY, "lock").unwrap(); // locked in March ...
        d.insert_event(APR1 + 2 * H, "unlock").unwrap(); // ... and unlocked in April
        d.delete_period(2024, Some(3), APR1 + DAY).unwrap();
        let p = state_periods(&d, APR1 - DAY, APR1 + DAY, APR1 + DAY).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].start, p[0].end), (APR1, APR1 + 2 * H), "the part after the period remains locked");
    }

    #[test]
    fn deleting_the_current_period_reopens_a_lock_at_now() {
        let mut d = db();
        d.insert_event(MAR1 + DAY, "lock").unwrap();
        let now = MAR1 + 10 * DAY;
        d.delete_period(2024, Some(3), now).unwrap();
        let events = d.events();
        assert_eq!(events, vec![(now, "lock".to_string())]);
    }

    #[test]
    fn delete_all_empties_the_data_but_keeps_program_settings() {
        let mut d = db();
        d.upsert_app_info("a.exe", Some("Alpha"), "Social").unwrap();
        d.set_excluded("a.exe", true);
        add(&mut d, "a.exe", MAR1, MAR1 + 5 * H);
        d.insert_event(MAR1, "lock").unwrap();
        d.set_setting("afk_enabled", "1").unwrap();
        assert_eq!(d.delete_all(APR1).unwrap(), 5 * H);
        assert!(d.sessions().is_empty() && d.rollup().is_empty());
        assert_eq!(d.events(), vec![(APR1, "tracker_start".to_string())]);
        assert_eq!(d.app_info("a.exe").unwrap(), (Some("Alpha".into()), "Social".into(), true));
        assert_eq!(d.get_setting("afk_enabled").unwrap().as_deref(), Some("1"));
    }

    #[test]
    fn the_file_shrinks_after_a_delete() {
        let dir = std::env::temp_dir().join(format!("thamrai-shrink-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("data.db");
        let mut d = Db::open(&path, zone()).unwrap();
        {
            let tx = d.conn_mut().transaction().unwrap();
            for i in 0..30_000 {
                let s = MAR1 + i * 60;
                tx.execute("INSERT INTO sessions(start_ts,end_ts,app) VALUES(?1,?2,'a.exe')", params![s, s + 50]).unwrap();
            }
            tx.execute("INSERT INTO daily_app_totals VALUES('2024-03-01','a.exe',1000)", []).unwrap();
            tx.commit().unwrap();
        }
        let size = |p: &std::path::Path| std::fs::metadata(p).unwrap().len();
        let wal = dir.join("data.db-wal");
        let before = size(&path) + std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
        d.delete_period(2024, Some(3), APR1 + DAY).unwrap();
        let after = size(&path) + std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
        assert!(after < before / 4, "file should shrink: {before} -> {after}");
        drop(d);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
