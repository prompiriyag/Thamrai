//! The Apps page, per-app detail, and the data inventory shown in Settings.

use crate::categories::CATEGORIES;
use crate::db::{Db, OpenSession, Result};
use crate::insights::{hour_index, DayTotal};
use crate::query::{day_bounds, live_rows, live_segment};
use crate::timeutil::{date_string, Zone};
use chrono::Duration;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Serialize, Clone, Debug)]
pub struct AppRow {
    pub app: String,
    pub name: String,
    pub category: String,
    pub excluded: bool,
    /// All-time tracked seconds.
    pub total: i64,
}

fn fallback_name(app: &str) -> String {
    let lower = app.to_lowercase();
    lower.strip_suffix(".exe").map(str::to_string).unwrap_or_else(|| app.to_string())
}

fn clean_name(name: Option<String>, app: &str) -> String {
    name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| fallback_name(app))
}

/// Every program seen so far, biggest first.
pub fn list_apps(db: &Db, live: &Option<OpenSession>) -> std::result::Result<Vec<AppRow>, String> {
    list(db, live).map_err(|e| e.to_string())
}

fn list(db: &Db, live: &Option<OpenSession>) -> Result<Vec<AppRow>> {
    let mut st = db.conn().prepare_cached(
        "SELECT i.app, i.display_name, i.category, i.excluded, COALESCE(t.total, 0)
         FROM app_info i
         LEFT JOIN (SELECT app, SUM(seconds) AS total FROM daily_app_totals GROUP BY app) t ON t.app = i.app",
    )?;
    let mut rows: Vec<AppRow> = st
        .query_map([], |r| {
            let app: String = r.get(0)?;
            Ok(AppRow {
                name: clean_name(r.get(1)?, &app),
                category: r.get(2)?,
                excluded: r.get::<_, i64>(3)? != 0,
                total: r.get(4)?,
                app,
            })
        })?
        .collect::<Result<_>>()?;
    for (_, app, secs) in live_rows(db.zone(), live) {
        if let Some(row) = rows.iter_mut().find(|r| r.app == app) {
            row.total += secs;
        }
    }
    rows.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(rows)
}

/// Changes a program's category and its "Don't track" flag. The collector reads the flag on every
/// poll, so a change applies from the next tick; categories are read when a page is built.
pub fn update_app(db: &Db, app: &str, category: &str, excluded: bool) -> std::result::Result<(), String> {
    if !CATEGORIES.contains(&category) {
        return Err(format!("unknown category: {category}"));
    }
    let n = db
        .conn()
        .execute("UPDATE app_info SET category=?2, excluded=?3 WHERE app=?1", params![app, category, excluded as i64])
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(format!("unknown program: {app}"));
    }
    Ok(())
}

#[derive(Serialize, Clone, Debug)]
pub struct AppDetail {
    pub app: String,
    pub name: String,
    pub category: String,
    pub excluded: bool,
    pub total: i64,
    pub first_used: Option<String>,
    pub last_used: Option<String>,
    /// The last 30 days, today last, zeros included.
    pub last30: Vec<DayTotal>,
    /// All-time seconds per hour of the day. Index 0 is the hour the day starts at.
    pub hours: Vec<i64>,
}

/// Adds a time span to 24 hour-of-day buckets, counted from the start of the day (the chosen day start hour is bucket 0).
struct HourBinner {
    zone: Zone,
    day_start: i64,
    day_end: i64,
}

impl HourBinner {
    fn add(&mut self, start: i64, end: i64, hours: &mut [i64]) {
        let mut t = start;
        while t < end {
            if t < self.day_start || t >= self.day_end {
                let (a, b) = day_bounds(self.zone, self.zone.date_of(t));
                self.day_start = a;
                self.day_end = b;
            }
            let h = hour_index(self.day_start, t);
            let hour_end = if h == 23 { self.day_end } else { self.day_start + (h as i64 + 1) * 3600 };
            let seg_end = end.min(hour_end).min(self.day_end);
            hours[h] += seg_end - t;
            t = seg_end;
        }
    }
}

pub fn get_app_detail(db: &Db, app: &str, now: i64, live: &Option<OpenSession>) -> std::result::Result<AppDetail, String> {
    detail(db, app, now, live).map_err(|e| e.to_string())?.ok_or_else(|| format!("unknown program: {app}"))
}

fn detail(db: &Db, app: &str, now: i64, live: &Option<OpenSession>) -> Result<Option<AppDetail>> {
    let zone = db.zone();
    let c = db.conn();
    let info = c
        .query_row("SELECT display_name, category, excluded FROM app_info WHERE app=?1", params![app], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? != 0))
        })
        .optional()?;
    let Some((name, category, excluded)) = info else { return Ok(None) };

    let mut per_day: BTreeMap<String, i64> = BTreeMap::new();
    let mut st = c.prepare_cached("SELECT date, seconds FROM daily_app_totals WHERE app=?1 AND seconds > 0")?;
    for r in st.query_map(params![app], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (d, s) = r?;
        per_day.insert(d, s);
    }
    for (d, a, secs) in live_rows(zone, live) {
        if a == app {
            *per_day.entry(d).or_default() += secs;
        }
    }
    let today = zone.date_of(now);
    let last30 = (0..30)
        .rev()
        .map(|back| {
            let date = date_string(today - Duration::days(back));
            let seconds = per_day.get(&date).copied().unwrap_or(0);
            DayTotal { date, seconds }
        })
        .collect();

    let mut hours = [0i64; 24];
    let mut binner = HourBinner { zone, day_start: 0, day_end: 0 };
    let mut st = c.prepare_cached("SELECT start_ts, end_ts FROM sessions WHERE app=?1 ORDER BY start_ts")?;
    for r in st.query_map(params![app], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (s, e) = r?;
        binner.add(s, e, &mut hours);
    }
    if let Some(l) = live_segment(live).filter(|l| l.app == app) {
        binner.add(l.start, l.end, &mut hours);
    }

    Ok(Some(AppDetail {
        app: app.to_string(),
        name: clean_name(name, app),
        category,
        excluded,
        total: per_day.values().sum(),
        first_used: per_day.keys().next().cloned(),
        last_used: per_day.keys().next_back().cloned(),
        last30,
        hours: hours.to_vec(),
    }))
}

// ---- data inventory ---------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
pub struct MonthInventory {
    pub month: u32,
    pub seconds: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct YearInventory {
    pub year: i32,
    pub seconds: i64,
    /// Months that have data, newest first.
    pub months: Vec<MonthInventory>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Inventory {
    /// Years that have data, newest first.
    pub years: Vec<YearInventory>,
    pub total: i64,
    pub file_size: u64,
    pub tracking_start: Option<String>,
}

pub fn get_data_inventory(db: &Db, db_path: &Path, live: &Option<OpenSession>) -> std::result::Result<Inventory, String> {
    inventory(db, db_path, live).map_err(|e| e.to_string())
}

fn inventory(db: &Db, db_path: &Path, live: &Option<OpenSession>) -> Result<Inventory> {
    let mut per_month: BTreeMap<String, i64> = BTreeMap::new();
    let mut st = db.conn().prepare_cached(
        "SELECT substr(date, 1, 7), SUM(seconds) FROM daily_app_totals GROUP BY 1 HAVING SUM(seconds) > 0",
    )?;
    for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (m, s) = r?;
        per_month.insert(m, s);
    }
    for (d, _, secs) in live_rows(db.zone(), live) {
        *per_month.entry(d[..7].to_string()).or_default() += secs;
    }
    let mut years: BTreeMap<i32, YearInventory> = BTreeMap::new();
    for (ym, seconds) in &per_month {
        let (Some(y), Some(m)) = (ym.get(0..4).and_then(|y| y.parse::<i32>().ok()), ym.get(5..7).and_then(|m| m.parse::<u32>().ok()))
        else {
            continue;
        };
        let entry = years.entry(y).or_insert(YearInventory { year: y, seconds: 0, months: Vec::new() });
        entry.seconds += seconds;
        entry.months.push(MonthInventory { month: m, seconds: *seconds });
    }
    let mut years: Vec<YearInventory> = years.into_values().rev().collect();
    for y in &mut years {
        y.months.reverse();
    }
    let first: Option<String> =
        db.conn().query_row("SELECT MIN(date) FROM daily_app_totals WHERE seconds > 0", [], |r| r.get(0))?;
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let wal = std::path::PathBuf::from(format!("{}-wal", db_path.display()));
    Ok(Inventory {
        total: years.iter().map(|y| y.seconds).sum(),
        years,
        file_size: size(db_path) + size(&wal),
        tracking_start: first.or_else(|| live_segment(live).map(|s| date_string(db.zone().date_of(s.start)))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    const D0: i64 = 1_710_028_800; // 2024-03-10 00:00 UTC
    const H: i64 = 3600;
    const DAY: i64 = 86_400;

    fn db() -> Db {
        Db::open_in_memory(Zone::fixed(FixedOffset::east_opt(0).unwrap())).unwrap()
    }

    fn add(db: &mut Db, app: &str, start: i64, end: i64) {
        let mut s = OpenSession::new(app, start);
        s.end_ts = end;
        db.persist_session(&mut s).unwrap();
    }

    #[test]
    fn list_is_sorted_by_total_and_includes_apps_without_time() {
        let mut d = db();
        d.upsert_app_info("a.exe", Some("Alpha"), "Work").unwrap();
        d.upsert_app_info("b.exe", Some("Beta"), "Other").unwrap();
        d.upsert_app_info("c.exe", None, "Other").unwrap();
        add(&mut d, "b.exe", D0, D0 + 2 * H);
        add(&mut d, "a.exe", D0 + 3 * H, D0 + 4 * H);
        let rows = list_apps(&d, &None).unwrap();
        let order: Vec<&str> = rows.iter().map(|r| r.app.as_str()).collect();
        assert_eq!(order, ["b.exe", "a.exe", "c.exe"]);
        assert_eq!(rows[0].total, 2 * H);
        assert_eq!(rows[2].name, "c", "falls back to the file name");
        // the live part counts too
        let mut live = OpenSession::new("c.exe", D0 + 10 * H);
        live.end_ts = D0 + 10 * H + 600;
        assert_eq!(list_apps(&d, &Some(live)).unwrap().iter().find(|r| r.app == "c.exe").unwrap().total, 600);
    }

    #[test]
    fn update_changes_category_and_exclusion_and_validates() {
        let d = db();
        d.upsert_app_info("a.exe", Some("Alpha"), "Work").unwrap();
        update_app(&d, "a.exe", "Study", true).unwrap();
        let (_, cat, ex) = d.app_info("a.exe").unwrap();
        assert_eq!((cat.as_str(), ex), ("Study", true));
        assert!(update_app(&d, "a.exe", "Gaming", false).is_err());
        assert!(update_app(&d, "missing.exe", "Work", false).is_err());
        assert!(d.is_excluded("a.exe").unwrap());
    }

    #[test]
    fn a_category_change_shows_up_in_the_day_page_immediately() {
        let mut d = db();
        d.upsert_app_info("a.exe", Some("Alpha"), "Work").unwrap();
        add(&mut d, "a.exe", D0 + H, D0 + 2 * H);
        let work = |d: &Db| {
            crate::query::get_day(d, "2024-03-10", D0 + DAY, &None).unwrap().categories.iter().find(|c| c.category == "Work").unwrap().seconds
        };
        assert_eq!(work(&d), H);
        update_app(&d, "a.exe", "Social", false).unwrap();
        assert_eq!(work(&d), 0);
    }

    #[test]
    fn detail_reports_days_hours_and_first_last_used() {
        let mut d = db();
        d.upsert_app_info("a.exe", Some("Alpha"), "Work").unwrap();
        add(&mut d, "a.exe", D0 + 9 * H + 1800, D0 + 10 * H + 1800); // Sunday 09:30-10:30
        add(&mut d, "a.exe", D0 + 3 * DAY + 14 * H, D0 + 3 * DAY + 15 * H);
        add(&mut d, "b.exe", D0 + 5 * H, D0 + 6 * H);
        let now = D0 + 5 * DAY;
        let r = get_app_detail(&d, "a.exe", now, &None).unwrap();
        assert_eq!(r.total, 2 * H);
        assert_eq!((r.first_used.as_deref(), r.last_used.as_deref()), (Some("2024-03-10"), Some("2024-03-13")));
        assert_eq!(r.last30.len(), 30);
        assert_eq!(r.last30.last().unwrap().date, "2024-03-15");
        assert_eq!(r.last30.iter().map(|d| d.seconds).sum::<i64>(), 2 * H);
        assert_eq!((r.hours[9], r.hours[10], r.hours[14]), (1800, 1800, H));
        assert_eq!(r.hours.iter().sum::<i64>(), 2 * H, "other programs are not mixed in");
        assert!(get_app_detail(&d, "nope.exe", now, &None).is_err());
    }

    #[test]
    fn inventory_lists_years_and_months_newest_first() {
        let mut d = db();
        add(&mut d, "a.exe", D0, D0 + 2 * H); // 2024-03
        add(&mut d, "a.exe", D0 + 60 * DAY, D0 + 60 * DAY + H); // 2024-05
        add(&mut d, "a.exe", D0 - 400 * DAY, D0 - 400 * DAY + 3 * H); // 2023-02
        let inv = get_data_inventory(&d, Path::new("does-not-exist.db"), &None).unwrap();
        assert_eq!(inv.years.iter().map(|y| y.year).collect::<Vec<_>>(), [2024, 2023]);
        assert_eq!(inv.years[0].seconds, 3 * H);
        assert_eq!(inv.years[0].months.iter().map(|m| m.month).collect::<Vec<_>>(), [5, 3]);
        assert_eq!(inv.total, 6 * H);
        assert_eq!(inv.tracking_start.as_deref(), Some("2023-02-04"));
        assert_eq!(inv.file_size, 0);
    }
}
