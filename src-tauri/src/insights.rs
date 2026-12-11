//! Year view, Year in Review and Patterns. These read whole ranges of sessions in one pass,
//! split them into local days, and work out the same per-day figures the Today page shows.

use crate::db::{Db, OpenSession, Result};
use crate::query::{
    category_totals, count_switches, day_bounds, display_name, focus_sessions, live_rows, live_segment, load_info,
    state_periods, AppTotal, CategoryTotal, Focus, FocusRun, Period, Seg,
};
use crate::timeutil::{date_string, Zone};
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;

/// A day with less than this tracked does not count as an active day.
const ACTIVE_DAY_SECS: i64 = 60;

// ---- scanning ---------------------------------------------------------------------------

/// One local day's sessions, clipped to that day.
pub struct DayChunk {
    pub date: NaiveDate,
    pub start: i64,
    pub end: i64,
    pub segs: Vec<Seg>,
}

struct DayScanner<'a> {
    zone: Zone,
    from: i64,
    to: i64,
    last_end: i64,
    cur: Option<DayChunk>,
    f: &'a mut dyn FnMut(&DayChunk),
}

impl DayScanner<'_> {
    fn new_chunk(&self, ts: i64) -> DayChunk {
        let date = self.zone.date_of(ts);
        let (start, end) = day_bounds(self.zone, date);
        DayChunk { date, start, end, segs: Vec::new() }
    }

    /// Takes sessions in start order. Clips them to the range, drops overlaps, splits where days start.
    fn push(&mut self, mut s: Seg) {
        s.start = s.start.max(self.from).max(self.last_end);
        s.end = s.end.min(self.to);
        if s.end <= s.start {
            return;
        }
        self.last_end = s.end;
        while s.start < s.end {
            let need_new = self.cur.as_ref().is_none_or(|c| s.start >= c.end);
            if need_new {
                if let Some(done) = self.cur.take() {
                    (self.f)(&done);
                }
                self.cur = Some(self.new_chunk(s.start));
            }
            let chunk = self.cur.as_mut().unwrap();
            let seg_end = s.end.min(chunk.end);
            match chunk.segs.last_mut() {
                Some(p) if p.app == s.app && p.end == s.start => p.end = seg_end,
                _ => chunk.segs.push(Seg { start: s.start, end: seg_end, app: s.app.clone() }),
            }
            s.start = seg_end;
        }
    }

    fn finish(mut self) {
        if let Some(done) = self.cur.take() {
            (self.f)(&done);
        }
    }
}

/// Calls `f` once per local day that has sessions, in order, for sessions inside `[from, to)`.
pub fn scan_days(db: &Db, from: i64, to: i64, live: &Option<OpenSession>, f: &mut dyn FnMut(&DayChunk)) -> Result<()> {
    let c = db.conn();
    let row = |r: &rusqlite::Row| Ok(Seg { start: r.get(0)?, end: r.get(1)?, app: r.get(2)? });
    let mut sc = DayScanner { zone: db.zone(), from, to, last_end: from, cur: None, f };
    let before = c
        .prepare_cached("SELECT start_ts,end_ts,app FROM sessions WHERE start_ts < ?1 ORDER BY start_ts DESC LIMIT 1")?
        .query_row(params![from], row)
        .optional()?;
    if let Some(b) = before.filter(|s| s.end > from) {
        sc.push(b);
    }
    let mut st = c.prepare_cached("SELECT start_ts,end_ts,app FROM sessions WHERE start_ts >= ?1 AND start_ts < ?2 ORDER BY start_ts")?;
    for s in st.query_map(params![from, to], row)? {
        sc.push(s?);
    }
    if let Some(l) = live_segment(live) {
        sc.push(l);
    }
    sc.finish();
    Ok(())
}

pub struct DayStats {
    pub total: i64,
    /// Seconds per hour of the day, counted from the start of the day (bucket 0 is the start hour).
    pub hours: [i64; 24],
    pub first: Option<i64>,
    pub last: Option<i64>,
    pub switches: i64,
    pub switch_hours: [i64; 24],
    pub longest_seg: Option<Seg>,
    pub focus: Vec<FocusRun>,
}

pub(crate) fn hour_index(day_start: i64, ts: i64) -> usize {
    ((ts - day_start) / 3600).clamp(0, 23) as usize
}

pub fn day_stats(chunk: &DayChunk, periods: &[Period]) -> DayStats {
    let mut st = DayStats {
        total: 0,
        hours: [0; 24],
        first: chunk.segs.first().map(|s| s.start),
        last: chunk.segs.last().map(|s| s.end),
        switches: count_switches(&chunk.segs),
        switch_hours: [0; 24],
        longest_seg: None,
        focus: focus_sessions(&chunk.segs, periods),
    };
    for s in &chunk.segs {
        st.total += s.end - s.start;
        let mut t = s.start;
        while t < s.end {
            let h = hour_index(chunk.start, t);
            let hour_end = if h == 23 { s.end } else { s.end.min(chunk.start + (h as i64 + 1) * 3600) };
            st.hours[h] += hour_end - t;
            t = hour_end;
        }
        if st.longest_seg.as_ref().is_none_or(|b| s.end - s.start > b.end - b.start) {
            st.longest_seg = Some(s.clone());
        }
    }
    for w in chunk.segs.windows(2) {
        if w[1].app != w[0].app && w[1].start - w[0].end <= crate::query::SWITCH_GAP_SECS {
            st.switch_hours[hour_index(chunk.start, w[1].start)] += 1;
        }
    }
    st
}

/// Lock, sleep, display-off and away periods, split where days start, keyed by day start.
fn periods_by_day(zone: Zone, periods: &[Period]) -> HashMap<i64, Vec<Period>> {
    let mut map: HashMap<i64, Vec<Period>> = HashMap::new();
    for p in periods {
        let mut cur = p.start;
        while cur < p.end {
            let (ds, de) = day_bounds(zone, zone.date_of(cur));
            let e = p.end.min(de.max(cur + 1));
            map.entry(ds).or_default().push(Period { start: cur, end: e, kind: p.kind });
            cur = e;
        }
    }
    map
}

/// Per-day figures for every day with data from `first` to `last` (inclusive).
fn for_each_day(
    db: &Db,
    first: NaiveDate,
    last: NaiveDate,
    now: i64,
    live: &Option<OpenSession>,
    f: &mut dyn FnMut(&DayChunk, &DayStats),
) -> Result<()> {
    let zone = db.zone();
    let from = zone.day_start(first);
    let to = zone.day_start(last.succ_opt().unwrap_or(last));
    let by_day = periods_by_day(zone, &state_periods(db, from, to, now)?);
    let none: Vec<Period> = Vec::new();
    scan_days(db, from, to, live, &mut |chunk| {
        let stats = day_stats(chunk, by_day.get(&chunk.start).unwrap_or(&none));
        f(chunk, &stats);
    })
}

// ---- shared result types ------------------------------------------------------------------

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct DayTotal {
    pub date: String,
    pub seconds: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MonthTotal {
    pub month: u32,
    pub seconds: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct HourTotal {
    pub hour: u32,
    pub seconds: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct SessionRecord {
    pub app: String,
    pub name: String,
    pub start: i64,
    pub end: i64,
    pub seconds: i64,
}

fn parse_year_start(year: i32) -> std::result::Result<NaiveDate, String> {
    NaiveDate::from_ymd_opt(year, 1, 1).filter(|_| (1970..=9999).contains(&year)).ok_or_else(|| format!("invalid year: {year}"))
}

fn max_by_seconds<T: Clone>(items: &[(T, i64)]) -> Option<(T, i64)> {
    // The earliest wins a tie, so results do not depend on iteration order.
    let mut best: Option<(T, i64)> = None;
    for (k, v) in items {
        if *v > 0 && best.as_ref().is_none_or(|b| *v > b.1) {
            best = Some((k.clone(), *v));
        }
    }
    best
}

// ---- Year ---------------------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
pub struct YearData {
    pub year: i32,
    /// Days with tracked time, for the calendar heatmap.
    pub days: Vec<DayTotal>,
    /// Seconds per month, January first.
    pub months: Vec<i64>,
    pub total: i64,
    pub first_year: Option<i32>,
    pub last_year: i32,
    pub has_data: bool,
    pub has_any_data: bool,
}

pub fn get_year(db: &Db, year: i32, now: i64, live: &Option<OpenSession>) -> std::result::Result<YearData, String> {
    let start = parse_year_start(year)?;
    compute_year(db, start, now, live).map_err(|e| e.to_string())
}

fn compute_year(db: &Db, start: NaiveDate, now: i64, live: &Option<OpenSession>) -> Result<YearData> {
    let year = start.year();
    let (lo, hi) = (format!("{year:04}-01-01"), format!("{:04}-01-01", year + 1));
    let mut per_day: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let mut st = db.conn().prepare_cached(
        "SELECT date, SUM(seconds) FROM daily_app_totals WHERE date >= ?1 AND date < ?2 GROUP BY date HAVING SUM(seconds) > 0",
    )?;
    for r in st.query_map(params![lo, hi], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (d, s) = r?;
        per_day.insert(d, s);
    }
    for (d, _, secs) in live_rows(db.zone(), live) {
        if d >= lo && d < hi {
            *per_day.entry(d).or_default() += secs;
        }
    }
    let mut months = vec![0i64; 12];
    let mut total = 0;
    for (d, s) in &per_day {
        if let Some(m) = d.get(5..7).and_then(|m| m.parse::<usize>().ok()).filter(|m| (1..=12).contains(m)) {
            months[m - 1] += s;
        }
        total += s;
    }
    let first: Option<String> =
        db.conn().query_row("SELECT MIN(date) FROM daily_app_totals WHERE seconds > 0", [], |r| r.get(0))?;
    let today_year = db.zone().date_of(now).year();
    let first_year = first.and_then(|d| d.get(0..4).and_then(|y| y.parse().ok())).or_else(|| live_segment(live).map(|_| today_year));
    Ok(YearData {
        year,
        days: per_day.into_iter().map(|(date, seconds)| DayTotal { date, seconds }).collect(),
        months,
        total,
        first_year,
        last_year: today_year,
        has_data: total >= ACTIVE_DAY_SECS,
        has_any_data: first_year.is_some(),
    })
}

// ---- Year in Review -----------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
pub struct YearReview {
    pub year: i32,
    pub has_data: bool,
    pub total: i64,
    pub active_days: i64,
    pub avg_per_active_day: i64,
    pub top_apps: Vec<AppTotal>,
    pub categories: Vec<CategoryTotal>,
    pub top_category: Option<CategoryTotal>,
    pub busiest_month: Option<MonthTotal>,
    pub busiest_day: Option<DayTotal>,
    /// `hour` counts from the start of the day, like every hour index here.
    pub peak_hour: Option<HourTotal>,
    pub focus_total: i64,
    pub focus_count: usize,
    pub longest_focus: Option<Focus>,
}

pub fn get_year_review(db: &Db, year: i32, now: i64, live: &Option<OpenSession>) -> std::result::Result<YearReview, String> {
    let start = parse_year_start(year)?;
    compute_review(db, start, now, live).map_err(|e| e.to_string())
}

fn compute_review(db: &Db, start: NaiveDate, now: i64, live: &Option<OpenSession>) -> Result<YearReview> {
    let year = start.year();
    let end = NaiveDate::from_ymd_opt(year, 12, 31).unwrap();
    let info = load_info(db)?;

    let mut total = 0;
    let mut active_days = 0;
    let mut per_app: HashMap<String, i64> = HashMap::new();
    let mut months = [0i64; 12];
    let mut hours = [0i64; 24];
    let mut days: Vec<(String, i64)> = Vec::new();
    let mut focus_total = 0;
    let mut focus_count = 0;
    let mut longest: Option<FocusRun> = None;

    for_each_day(db, start, end, now, live, &mut |chunk, st| {
        total += st.total;
        if st.total >= ACTIVE_DAY_SECS {
            active_days += 1;
        }
        for s in &chunk.segs {
            *per_app.entry(s.app.clone()).or_default() += s.end - s.start;
        }
        months[chunk.date.month0() as usize] += st.total;
        for (h, v) in st.hours.iter().enumerate() {
            hours[h] += v;
        }
        days.push((date_string(chunk.date), st.total));
        for f in &st.focus {
            focus_total += f.seconds;
            focus_count += 1;
            if longest.as_ref().is_none_or(|l| f.seconds > l.seconds) {
                longest = Some(f.clone());
            }
        }
    })?;

    let mut apps: Vec<AppTotal> = per_app
        .into_iter()
        .map(|(app, seconds)| AppTotal {
            name: display_name(&app, &info),
            category: info.get(&app).map(|i| i.category.clone()).unwrap_or_else(|| "Other".into()),
            app,
            seconds,
        })
        .collect();
    apps.sort_by(|a, b| b.seconds.cmp(&a.seconds).then_with(|| a.app.cmp(&b.app)));
    let categories = category_totals(apps.iter().map(|a| (a.category.as_str(), a.seconds)));
    let mut top_category: Option<CategoryTotal> = None;
    for c in &categories {
        if c.seconds > 0 && top_category.as_ref().is_none_or(|t| c.seconds > t.seconds) {
            top_category = Some(c.clone());
        }
    }
    let month_items: Vec<(u32, i64)> = months.iter().enumerate().map(|(i, s)| (i as u32 + 1, *s)).collect();
    let hour_items: Vec<(u32, i64)> = hours.iter().enumerate().map(|(i, s)| (i as u32, *s)).collect();
    apps.truncate(5);

    Ok(YearReview {
        year,
        has_data: total >= ACTIVE_DAY_SECS,
        total,
        active_days,
        avg_per_active_day: if active_days > 0 { total / active_days } else { 0 },
        top_apps: apps,
        categories,
        top_category,
        busiest_month: max_by_seconds(&month_items).map(|(month, seconds)| MonthTotal { month, seconds }),
        busiest_day: max_by_seconds(&days).map(|(date, seconds)| DayTotal { date, seconds }),
        peak_hour: max_by_seconds(&hour_items).map(|(hour, seconds)| HourTotal { hour, seconds }),
        focus_total,
        focus_count,
        longest_focus: longest.map(|f| Focus {
            name: display_name(&f.app, &info),
            category: info.get(&f.app).map(|i| i.category.clone()).unwrap_or_else(|| "Other".into()),
            app: f.app,
            start: f.start,
            end: f.end,
            seconds: f.seconds,
        }),
    })
}

// ---- Patterns -----------------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
pub struct Patterns {
    pub range: String,
    pub start_date: String,
    pub end_date: String,
    pub has_data: bool,
    pub days_with_data: i64,
    /// Seconds by weekday (Sunday first) and hour of day. Hour 0 is the hour the day starts at.
    pub heatmap: Vec<Vec<i64>>,
    /// How many days went into each cell of the heatmap, so a cell can be shown as an average. Today
    /// only counts for the hours that have fully passed, so the hours still to come do not drag the
    /// average of that weekday down.
    pub heatmap_days: Vec<Vec<i64>>,
    /// Average first and last active time, in seconds after the start of the day.
    pub avg_first_active: Option<i64>,
    pub avg_last_active: Option<i64>,
    pub focus_count: usize,
    pub focus_total: i64,
    pub focus_average: i64,
    pub best_focus_day: Option<DayTotal>,
    pub switch_total: i64,
    pub switch_per_day: f64,
    pub switches_by_hour: Vec<i64>,
    pub peak_switch_hour: Option<u32>,
    pub longest_day: Option<DayTotal>,
    pub longest_session: Option<SessionRecord>,
    pub top_app: Option<AppTotal>,
}

pub fn get_patterns(db: &Db, range: &str, now: i64, live: &Option<OpenSession>) -> std::result::Result<Patterns, String> {
    if range != "last30" && range != "all" {
        return Err(format!("unknown range: {range}"));
    }
    compute_patterns(db, range, now, live).map_err(|e| e.to_string())
}

fn compute_patterns(db: &Db, range: &str, now: i64, live: &Option<OpenSession>) -> Result<Patterns> {
    let zone = db.zone();
    let today = zone.date_of(now);
    let first_data: Option<NaiveDate> = db
        .conn()
        .query_row("SELECT MIN(date) FROM daily_app_totals WHERE seconds > 0", [], |r| r.get::<_, Option<String>>(0))?
        .and_then(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok())
        .or_else(|| live_segment(live).map(|_| today));
    let nominal_start = if range == "last30" { today - Duration::days(29) } else { first_data.unwrap_or(today) };
    let start = nominal_start.min(today);
    let counted_from = first_data.map_or(today + Duration::days(1), |f| f.max(start));

    // Hours of today that are over, counted from the start of the day like the heatmap itself.
    let elapsed_today = ((now - zone.day_start(today)) / 3600).clamp(0, 24) as usize;
    let mut heatmap_days = vec![vec![0i64; 24]; 7];
    let mut d = counted_from;
    while d <= today {
        let wd = d.weekday().num_days_from_sunday() as usize;
        let hours = if d == today { elapsed_today } else { 24 };
        for n in &mut heatmap_days[wd][..hours] {
            *n += 1;
        }
        d += Duration::days(1);
    }

    let info = load_info(db)?;
    let mut heatmap = vec![vec![0i64; 24]; 7];
    let mut switches_by_hour = vec![0i64; 24];
    let mut days_with_data = 0;
    let (mut first_sum, mut last_sum) = (0i64, 0i64);
    let (mut focus_count, mut focus_total) = (0usize, 0i64);
    let mut focus_days: Vec<(String, i64)> = Vec::new();
    let mut day_totals: Vec<(String, i64)> = Vec::new();
    let mut switch_total = 0;
    let mut longest_seg: Option<Seg> = None;
    let mut per_app: HashMap<String, i64> = HashMap::new();

    for_each_day(db, start, today, now, live, &mut |chunk, st| {
        let wd = chunk.date.weekday().num_days_from_sunday() as usize;
        let hours_in = if chunk.date == today { elapsed_today } else { 24 };
        for h in 0..24 {
            if h < hours_in {
                heatmap[wd][h] += st.hours[h];
            }
            switches_by_hour[h] += st.switch_hours[h];
        }
        if st.total >= ACTIVE_DAY_SECS {
            days_with_data += 1;
            first_sum += st.first.unwrap_or(chunk.start) - chunk.start;
            last_sum += st.last.unwrap_or(chunk.start) - chunk.start;
        }
        switch_total += st.switches;
        let day_focus: i64 = st.focus.iter().map(|f| f.seconds).sum();
        focus_count += st.focus.len();
        focus_total += day_focus;
        let key = date_string(chunk.date);
        focus_days.push((key.clone(), day_focus));
        day_totals.push((key, st.total));
        if let Some(s) = &st.longest_seg {
            if longest_seg.as_ref().is_none_or(|b| s.end - s.start > b.end - b.start) {
                longest_seg = Some(s.clone());
            }
        }
        for s in &chunk.segs {
            *per_app.entry(s.app.clone()).or_default() += s.end - s.start;
        }
    })?;

    let top_app = per_app
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .filter(|(_, s)| *s > 0)
        .map(|(app, seconds)| AppTotal {
            name: display_name(&app, &info),
            category: info.get(&app).map(|i| i.category.clone()).unwrap_or_else(|| "Other".into()),
            app,
            seconds,
        });
    let hour_items: Vec<(u32, i64)> = switches_by_hour.iter().enumerate().map(|(i, s)| (i as u32, *s)).collect();
    let total: i64 = day_totals.iter().map(|d| d.1).sum();

    Ok(Patterns {
        range: range.to_string(),
        start_date: date_string(start),
        end_date: date_string(today),
        has_data: total >= ACTIVE_DAY_SECS,
        days_with_data,
        heatmap,
        heatmap_days,
        avg_first_active: (days_with_data > 0).then(|| first_sum / days_with_data),
        avg_last_active: (days_with_data > 0).then(|| last_sum / days_with_data),
        focus_count,
        focus_total,
        focus_average: if focus_count > 0 { focus_total / focus_count as i64 } else { 0 },
        best_focus_day: max_by_seconds(&focus_days).map(|(date, seconds)| DayTotal { date, seconds }),
        switch_total,
        switch_per_day: if days_with_data > 0 { switch_total as f64 / days_with_data as f64 } else { 0.0 },
        switches_by_hour,
        peak_switch_hour: max_by_seconds(&hour_items).map(|(h, _)| h),
        longest_day: max_by_seconds(&day_totals).map(|(date, seconds)| DayTotal { date, seconds }),
        longest_session: longest_seg.map(|s| SessionRecord {
            name: display_name(&s.app, &info),
            seconds: s.end - s.start,
            app: s.app,
            start: s.start,
            end: s.end,
        }),
        top_app,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    const D0: i64 = 1_710_028_800; // 2024-03-10 00:00:00 UTC, a Sunday
    const H: i64 = 3600;
    const M: i64 = 60;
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

    #[test]
    fn scanner_splits_at_midnight_and_joins_the_live_seam() {
        let mut d = db();
        add(&mut d, "a.exe", D0 + 22 * H, D0 + 26 * H);
        let mut live = OpenSession::new("a.exe", D0 + 22 * H);
        live.id = Some(1);
        live.flushed_end_ts = D0 + 26 * H;
        live.end_ts = D0 + 27 * H; // one more hour not yet flushed
        let mut got = Vec::new();
        scan_days(&d, D0, D0 + 5 * DAY, &Some(live), &mut |c| got.push((c.date, c.segs.clone()))).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].1, vec![Seg { start: D0 + 22 * H, end: D0 + DAY, app: "a.exe".into() }]);
        assert_eq!(got[1].1, vec![Seg { start: D0 + DAY, end: D0 + 27 * H, app: "a.exe".into() }], "seam is one segment");
    }

    #[test]
    fn scanner_clips_to_the_range() {
        let mut d = db();
        add(&mut d, "a.exe", D0 - 2 * H, D0 + 2 * H);
        let mut total = 0;
        scan_days(&d, D0, D0 + DAY, &None, &mut |c| total += c.segs.iter().map(|s| s.end - s.start).sum::<i64>()).unwrap();
        assert_eq!(total, 2 * H);
    }

    #[test]
    fn year_view_matches_the_rollup_and_months_add_up() {
        let mut d = db();
        add(&mut d, "a.exe", D0 + H, D0 + 3 * H); // 2024-03-10: 2h
        add(&mut d, "b.exe", D0 + 40 * DAY + H, D0 + 40 * DAY + 2 * H); // 2024-04-19: 1h
        add(&mut d, "a.exe", D0 - 400 * DAY + H, D0 - 400 * DAY + 2 * H); // 2023: 1h
        let now = D0 + 100 * DAY;
        let y = get_year(&d, 2024, now, &None).unwrap();
        assert_eq!(y.total, 3 * H);
        assert_eq!(y.months[2], 2 * H);
        assert_eq!(y.months[3], H);
        assert_eq!(y.months.iter().sum::<i64>(), y.total);
        assert_eq!(y.days.len(), 2);
        assert_eq!((y.first_year, y.last_year), (Some(2023), 2024));
        assert_eq!(get_year(&d, 2023, now, &None).unwrap().total, H);
        assert!(!get_year(&d, 2022, now, &None).unwrap().has_data);
    }

    #[test]
    fn review_totals_match_the_year_view() {
        let mut d = db();
        d.upsert_app_info("code.exe", Some("Code"), "Work").unwrap();
        d.upsert_app_info("steam.exe", Some("Steam"), "Entertainment").unwrap();
        for i in 0..10 {
            add(&mut d, "code.exe", D0 + i * DAY + 9 * H, D0 + i * DAY + 11 * H);
            add(&mut d, "steam.exe", D0 + i * DAY + 20 * H, D0 + i * DAY + 20 * H + 30 * M);
        }
        let now = D0 + 30 * DAY;
        let r = get_year_review(&d, 2024, now, &None).unwrap();
        let y = get_year(&d, 2024, now, &None).unwrap();
        assert_eq!(r.total, y.total);
        assert_eq!(r.total, 10 * (2 * H + 30 * M));
        assert_eq!(r.active_days, 10);
        assert_eq!(r.avg_per_active_day, 2 * H + 30 * M);
        assert_eq!(r.top_apps[0].app, "code.exe");
        assert_eq!(r.top_category.as_ref().unwrap().category, "Work");
        assert_eq!(r.busiest_month, Some(MonthTotal { month: 3, seconds: r.total }));
        assert_eq!(r.busiest_day.as_ref().unwrap().seconds, 2 * H + 30 * M);
        assert_eq!(r.busiest_day.as_ref().unwrap().date, "2024-03-10", "earliest wins a tie");
        // two hours between 09:00 and 11:00 each day beat the half hour at 20:00
        let peak = r.peak_hour.unwrap();
        assert!(peak.hour == 9 || peak.hour == 10);
        assert_eq!(peak.seconds, 10 * H);
        // each 2h stretch of VS Code and each 30 minute Steam evening reaches 25 minutes
        assert_eq!((r.focus_count, r.focus_total), (20, 10 * (2 * H + 30 * M)));
        assert_eq!(r.longest_focus.as_ref().unwrap().seconds, 2 * H);
    }

    #[test]
    fn review_of_an_empty_year_has_no_data() {
        let d = db();
        let r = get_year_review(&d, 2024, D0, &None).unwrap();
        assert!(!r.has_data && r.total == 0 && r.top_apps.is_empty() && r.busiest_day.is_none());
        assert!(get_year_review(&d, 99999, D0, &None).is_err());
    }

    #[test]
    fn patterns_heatmap_places_time_by_weekday_and_hour() {
        let mut d = db();
        // Sunday 2024-03-10 09:30-10:30 and Monday 2024-03-11 14:00-15:00
        add(&mut d, "a.exe", D0 + 9 * H + 30 * M, D0 + 10 * H + 30 * M);
        add(&mut d, "a.exe", D0 + DAY + 14 * H, D0 + DAY + 15 * H);
        let now = D0 + 3 * DAY;
        let p = get_patterns(&d, "all", now, &None).unwrap();
        assert_eq!(p.heatmap[0][9], 30 * M);
        assert_eq!(p.heatmap[0][10], 30 * M);
        assert_eq!(p.heatmap[1][14], H);
        let sum: i64 = p.heatmap.iter().flatten().sum();
        assert_eq!(sum, 2 * H);
        // Sun to Tue are whole days; Wed 2024-03-13 has just begun, so none of its hours count yet
        assert_eq!(p.heatmap_days[0], vec![1; 24]);
        assert_eq!(p.heatmap_days[2], vec![1; 24]);
        assert_eq!(p.heatmap_days[3], vec![0; 24]);
        assert_eq!(p.heatmap_days[4], vec![0; 24]);
        assert_eq!(p.days_with_data, 2);
        assert_eq!(p.avg_first_active, Some((9 * H + 30 * M + 14 * H) / 2));
        assert_eq!(p.avg_last_active, Some((10 * H + 30 * M + 15 * H) / 2));
        assert_eq!(p.longest_day.as_ref().unwrap().seconds, H);
        assert_eq!(p.longest_session.as_ref().unwrap().seconds, H);
        assert_eq!(p.top_app.as_ref().unwrap().app, "a.exe");
    }

    #[test]
    fn todays_unfinished_hours_do_not_drag_the_average_down() {
        let mut d = db();
        // Sunday 2024-03-10 and Sunday 2024-03-17 (today, 10:30): 9 to 10 is busy on both days.
        add(&mut d, "a.exe", D0 + 9 * H, D0 + 10 * H);
        add(&mut d, "a.exe", D0 + 7 * DAY + 9 * H, D0 + 7 * DAY + 10 * H);
        // The hour in progress (10 to 11) has 20 minutes so far; it must not count at all yet.
        add(&mut d, "a.exe", D0 + 7 * DAY + 10 * H, D0 + 7 * DAY + 10 * H + 20 * M);
        let now = D0 + 7 * DAY + 10 * H + 30 * M;
        let p = get_patterns(&d, "all", now, &None).unwrap();
        assert_eq!(p.heatmap_days[0][9], 2, "two Sundays had hour 9 behind them");
        assert_eq!(p.heatmap_days[0][10], 1, "today's hour 10 is not over");
        assert_eq!(p.heatmap_days[0][23], 1);
        assert_eq!(p.heatmap[0][9], 2 * H);
        assert_eq!(p.heatmap[0][10], 0, "the unfinished hour is left out of the average entirely");
        // every other weekday was a whole day in the range
        assert_eq!(p.heatmap_days[1], vec![1; 24]);
    }

    #[test]
    fn patterns_count_focus_and_switches_by_hour() {
        let mut d = db();
        // 09:00 code 40m, chrome 5m, code 5m -> one focus session (45m in VS Code), two switches at 09:40 and 09:45
        add(&mut d, "code.exe", D0 + 9 * H, D0 + 9 * H + 40 * M);
        add(&mut d, "chrome.exe", D0 + 9 * H + 40 * M, D0 + 9 * H + 45 * M);
        add(&mut d, "code.exe", D0 + 9 * H + 45 * M, D0 + 9 * H + 50 * M);
        let p = get_patterns(&d, "all", D0 + H * 12, &None).unwrap();
        assert_eq!((p.focus_count, p.focus_total), (1, 45 * M));
        assert_eq!(p.focus_average, 45 * M);
        assert_eq!(p.best_focus_day.as_ref().unwrap().date, "2024-03-10");
        assert_eq!(p.switch_total, 2);
        assert_eq!(p.switches_by_hour[9], 2);
        assert_eq!(p.peak_switch_hour, Some(9));
    }

    #[test]
    fn last_thirty_days_ignores_older_data() {
        let mut d = db();
        add(&mut d, "old.exe", D0 + H, D0 + 2 * H);
        add(&mut d, "new.exe", D0 + 60 * DAY + H, D0 + 60 * DAY + 3 * H);
        let now = D0 + 65 * DAY;
        let recent = get_patterns(&d, "last30", now, &None).unwrap();
        assert_eq!(recent.top_app.as_ref().unwrap().app, "new.exe");
        assert_eq!(recent.heatmap.iter().flatten().sum::<i64>(), 2 * H);
        assert_eq!(recent.start_date, date_string(zone().date_of(now - 29 * DAY)));
        let all = get_patterns(&d, "all", now, &None).unwrap();
        assert_eq!(all.heatmap.iter().flatten().sum::<i64>(), 3 * H);
        assert!(get_patterns(&d, "nonsense", now, &None).is_err());
    }

    #[test]
    fn patterns_on_an_empty_database_do_not_fail() {
        let d = db();
        let p = get_patterns(&d, "all", D0, &None).unwrap();
        assert!(!p.has_data && p.avg_first_active.is_none() && p.top_app.is_none() && p.longest_day.is_none());
        let p30 = get_patterns(&d, "last30", D0, &None).unwrap();
        assert!(!p30.has_data);
    }

    /// Timing with several years of dense data. Run with:
    /// `cargo test --release -- --ignored --nocapture large_dataset`
    #[test]
    #[ignore]
    fn large_dataset_loads_quickly() {
        use std::time::Instant;
        let mut d = Db::open_in_memory(Zone::local(0)).unwrap();
        let start = D0 - 4 * 365 * DAY;
        let tx = d.conn_mut().transaction().unwrap();
        let mut n = 0;
        for day in 0..(4 * 365) {
            let mut t = start + day * DAY + 9 * H;
            for i in 0..150 {
                let len = 120 + (i % 7) * 60;
                let app = ["code.exe", "chrome.exe", "discord.exe", "steam.exe", "winword.exe"][(i % 5) as usize];
                tx.execute("INSERT INTO sessions(start_ts,end_ts,app) VALUES(?1,?2,?3)", params![t, t + len, app]).unwrap();
                tx.execute(
                    "INSERT INTO daily_app_totals VALUES(?1,?2,?3) ON CONFLICT(date,app) DO UPDATE SET seconds=seconds+?3",
                    params![date_string(Zone::local(0).date_of(t)), app, len],
                )
                .unwrap();
                t += len;
                n += 1;
            }
        }
        tx.commit().unwrap();
        let now = D0 + DAY;
        let t = Instant::now();
        let p = get_patterns(&d, "all", now, &None).unwrap();
        let patterns_ms = t.elapsed().as_millis();
        let t = Instant::now();
        let r = get_year_review(&d, 2022, now, &None).unwrap();
        let review_ms = t.elapsed().as_millis();
        let t = Instant::now();
        let y = get_year(&d, 2022, now, &None).unwrap();
        let year_ms = t.elapsed().as_millis();
        println!("{n} sessions: patterns(all) {patterns_ms} ms, review {review_ms} ms, year {year_ms} ms");
        assert_eq!(p.heatmap.iter().flatten().sum::<i64>(), d.conn().query_row("SELECT SUM(seconds) FROM daily_app_totals", [], |r| r.get::<_, i64>(0)).unwrap());
        assert_eq!(r.total, y.total);
        assert!(patterns_ms < 1500 && review_ms < 800 && year_ms < 100, "too slow");
    }
}
