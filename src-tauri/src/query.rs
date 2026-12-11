//! Read-side computations behind the UI commands: day summaries, timelines, focus sessions
//! and range totals. Everything here is computed on request; nothing runs in the background.

use crate::categories::CATEGORIES;
use crate::collector::POLL_SECS;
use crate::db::{Db, OpenSession, Result};
use crate::timeutil::{date_string, split_days, Zone};
use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// Away from an app for longer than this ends its focus session.
pub const FOCUS_GAP_SECS: i64 = 10 * 60;
/// A focus session must last at least this long.
pub const FOCUS_MIN_SECS: i64 = 25 * 60;
/// Two sessions this close together are one continuous stretch of use (an app switch).
pub(crate) const SWITCH_GAP_SECS: i64 = 2 * POLL_SECS;
/// The daily average needs at least this many days of data, and looks back this many.
const AVERAGE_MIN_DAYS: usize = 7;
const AVERAGE_WINDOW_DAYS: i64 = 30;

// ---- basic building blocks -------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seg {
    pub start: i64,
    pub end: i64,
    pub app: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateKind {
    Locked,
    Asleep,
    DisplayOff,
    Away,
}

impl StateKind {
    const ALL: [StateKind; 4] = [StateKind::Locked, StateKind::Asleep, StateKind::DisplayOff, StateKind::Away];

    fn reason(self) -> &'static str {
        match self {
            StateKind::Locked => "locked",
            StateKind::Asleep => "asleep",
            StateKind::DisplayOff => "display_off",
            StateKind::Away => "away",
        }
    }

    /// The event names that start and end this state, in the events table.
    pub(crate) fn event_names(self) -> (&'static str, &'static str) {
        match self {
            StateKind::Locked => ("lock", "unlock"),
            StateKind::Asleep => ("sleep", "wake"),
            StateKind::DisplayOff => ("display_off", "display_on"),
            StateKind::Away => ("idle_start", "idle_end"),
        }
    }

    /// Higher wins when states overlap on the timeline.
    fn priority(self) -> u8 {
        match self {
            StateKind::Locked => 5,
            StateKind::Asleep => 4,
            StateKind::DisplayOff => 3,
            StateKind::Away => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Period {
    pub start: i64,
    pub end: i64,
    pub kind: StateKind,
}

#[derive(Clone, Debug)]
pub(crate) struct AppInfo {
    pub(crate) name: Option<String>,
    pub(crate) category: String,
}

pub(crate) fn load_info(db: &Db) -> Result<HashMap<String, AppInfo>> {
    let mut st = db.conn().prepare_cached("SELECT app,display_name,category FROM app_info")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, AppInfo { name: r.get(1)?, category: r.get(2)? })))?;
    rows.collect()
}

pub(crate) fn display_name(app: &str, info: &HashMap<String, AppInfo>) -> String {
    if let Some(n) = info.get(app).and_then(|i| i.name.clone()).filter(|n| !n.trim().is_empty()) {
        return n;
    }
    let lower = app.to_lowercase();
    lower.strip_suffix(".exe").map(str::to_string).unwrap_or_else(|| app.to_string())
}

pub(crate) fn category_of(app: &str, info: &HashMap<String, AppInfo>) -> String {
    info.get(app).map(|i| i.category.clone()).unwrap_or_else(|| "Other".into())
}

pub(crate) fn parse_date(s: &str) -> std::result::Result<NaiveDate, String> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| format!("invalid date: {s}"))
}

pub(crate) fn day_bounds(zone: Zone, date: NaiveDate) -> (i64, i64) {
    (zone.day_start(date), zone.day_start(date.succ_opt().unwrap_or(date)))
}

/// Sorts, clips to `[from, to)`, removes overlaps (which can appear for an instant while the
/// collector is flushing) and joins neighbours of the same app.
fn normalize(mut segs: Vec<Seg>, from: i64, to: i64) -> Vec<Seg> {
    segs.sort_by_key(|s| (s.start, s.end));
    let mut out: Vec<Seg> = Vec::with_capacity(segs.len());
    for mut s in segs {
        s.start = s.start.max(from);
        s.end = s.end.min(to);
        if let Some(prev) = out.last() {
            s.start = s.start.max(prev.end);
        }
        if s.end <= s.start {
            continue;
        }
        match out.last_mut() {
            Some(prev) if prev.app == s.app && prev.end == s.start => prev.end = s.end,
            _ => out.push(s),
        }
    }
    out
}

/// The part of the open session that is not in the database yet, as a plain segment.
pub(crate) fn live_segment(live: &Option<OpenSession>) -> Option<Seg> {
    let o = live.as_ref()?;
    let start = if o.id.is_some() { o.flushed_end_ts } else { o.start_ts };
    (o.end_ts > start).then(|| Seg { start, end: o.end_ts, app: o.app.clone() })
}

/// Sessions overlapping `[from, to)`, clipped to it, including the unflushed live part.
fn load_sessions(db: &Db, from: i64, to: i64, live: &Option<OpenSession>) -> Result<Vec<Seg>> {
    let c = db.conn();
    let mut segs = Vec::new();
    let row = |r: &rusqlite::Row| Ok(Seg { start: r.get(0)?, end: r.get(1)?, app: r.get(2)? });
    // Sessions never overlap, so only the latest earlier one can reach into the range.
    let before = c
        .prepare_cached("SELECT start_ts,end_ts,app FROM sessions WHERE start_ts < ?1 ORDER BY start_ts DESC LIMIT 1")?
        .query_row(params![from], row)
        .optional()?;
    segs.extend(before.filter(|s| s.end > from));
    let mut st = c.prepare_cached("SELECT start_ts,end_ts,app FROM sessions WHERE start_ts >= ?1 AND start_ts < ?2 ORDER BY start_ts")?;
    for s in st.query_map(params![from, to], row)? {
        segs.push(s?);
    }
    segs.extend(live_segment(live));
    Ok(normalize(segs, from, to))
}

/// Lock, sleep, display-off and away periods overlapping `[from, to)`. Open periods run up to `now`.
/// Quitting or starting the app resets every state, so a period never spans time the app was not running.
pub fn state_periods(db: &Db, from: i64, to: i64, now: i64) -> Result<Vec<Period>> {
    let c = db.conn();
    let base: i64 = c
        .prepare_cached("SELECT COALESCE(MAX(ts),0) FROM events WHERE ts <= ?1 AND type IN ('tracker_start','tracker_stop')")?
        .query_row(params![from], |r| r.get(0))?;
    let mut st = c.prepare_cached("SELECT ts,type FROM events WHERE ts >= ?1 AND ts < ?2 ORDER BY ts,id")?;
    let mut since: [Option<i64>; 4] = [None; 4];
    let mut out = Vec::new();
    for row in st.query_map(params![base, to], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (ts, kind) = row?;
        let (idx, on) = match kind.as_str() {
            "lock" => (0, true),
            "unlock" => (0, false),
            "sleep" => (1, true),
            "wake" => (1, false),
            "display_off" => (2, true),
            "display_on" => (2, false),
            "idle_start" => (3, true),
            "idle_end" => (3, false),
            "tracker_start" | "tracker_stop" => {
                for (i, s) in since.iter_mut().enumerate() {
                    if let Some(start) = s.take() {
                        out.push(Period { start, end: ts, kind: StateKind::ALL[i] });
                    }
                }
                continue;
            }
            _ => continue,
        };
        if on {
            since[idx].get_or_insert(ts);
        } else if let Some(start) = since[idx].take() {
            out.push(Period { start, end: ts, kind: StateKind::ALL[idx] });
        }
    }
    let open_end = to.min(now);
    for (i, s) in since.iter().enumerate() {
        if let Some(start) = *s {
            out.push(Period { start, end: open_end, kind: StateKind::ALL[i] });
        }
    }
    Ok(out
        .into_iter()
        .map(|p| Period { start: p.start.max(from), end: p.end.min(to), kind: p.kind })
        .filter(|p| p.end > p.start)
        .collect())
}

/// The periods as sorted, non-overlapping spans, so overlapping lock and away time is counted once.
fn merged_spans(periods: &[Period]) -> Vec<(i64, i64)> {
    let mut spans: Vec<(i64, i64)> = periods.iter().map(|p| (p.start, p.end)).filter(|(s, e)| e > s).collect();
    spans.sort();
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
    for (s, e) in spans {
        match out.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

/// Seconds inside `[from, to)` covered by merged spans.
fn covered_seconds(spans: &[(i64, i64)], from: i64, to: i64) -> i64 {
    let first = spans.partition_point(|&(_, e)| e <= from);
    spans[first..].iter().take_while(|&&(s, _)| s < to).map(|&(s, e)| e.min(to) - s.max(from)).sum()
}

// ---- focus sessions and app switches (section 7.1, 7.2) --------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusRun {
    pub app: String,
    pub start: i64,
    pub end: i64,
    pub seconds: i64,
}

/// Focus sessions per app. One begins when the app becomes active and ends once the user has been
/// away from it for more than 10 minutes. Its length is the time actually spent in the app (time in
/// other programs in between is not counted), minus locked, asleep, display-off and away time. It
/// counts only from 25 minutes up.
pub fn focus_sessions(sessions: &[Seg], periods: &[Period]) -> Vec<FocusRun> {
    let off = merged_spans(periods);
    let mut by_app: BTreeMap<&str, Vec<&Seg>> = BTreeMap::new();
    for s in sessions {
        by_app.entry(s.app.as_str()).or_default().push(s);
    }
    let mut out = Vec::new();
    for (app, mut segs) in by_app {
        segs.sort_by_key(|s| s.start);
        let finish = |run: (i64, i64, i64), out: &mut Vec<FocusRun>| {
            if run.2 >= FOCUS_MIN_SECS {
                out.push(FocusRun { app: app.to_string(), start: run.0, end: run.1, seconds: run.2 });
            }
        };
        // (start, end, seconds actually in the app)
        let mut run: Option<(i64, i64, i64)> = None;
        for s in segs {
            let used = (s.end - s.start) - covered_seconds(&off, s.start, s.end);
            match run {
                Some((start, end, secs)) if s.start - end <= FOCUS_GAP_SECS => run = Some((start, end.max(s.end), secs + used)),
                Some(done) => {
                    finish(done, &mut out);
                    run = Some((s.start, s.end, used));
                }
                None => run = Some((s.start, s.end, used)),
            }
        }
        if let Some(done) = run {
            finish(done, &mut out);
        }
    }
    out.sort_by_key(|f| f.start);
    out
}

/// Number of times the active app changed. A change after a gap (lock, sleep, display off, away,
/// or an untracked stretch) is a return, not a switch.
pub fn count_switches(sessions: &[Seg]) -> i64 {
    sessions.windows(2).filter(|w| w[1].app != w[0].app && w[1].start - w[0].end <= SWITCH_GAP_SECS).count() as i64
}

// ---- day summary ------------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
pub struct AppTotal {
    pub app: String,
    pub name: String,
    pub category: String,
    pub seconds: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct CategoryTotal {
    pub category: String,
    pub seconds: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Segment {
    pub start: i64,
    pub end: i64,
    /// "session", "off" (locked, asleep or display off), "away" or "untracked"
    pub kind: String,
    /// For "off": "locked", "asleep" or "display_off"
    pub reason: Option<String>,
    pub app: Option<String>,
    pub name: Option<String>,
    pub category: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Focus {
    pub app: String,
    pub name: String,
    pub category: String,
    pub start: i64,
    pub end: i64,
    pub seconds: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct DayData {
    pub date: String,
    pub is_today: bool,
    pub day_start: i64,
    pub day_end: i64,
    /// End of the part of the day that has happened (the whole day for past days).
    pub visible_end: i64,
    pub total: i64,
    pub apps: Vec<AppTotal>,
    pub categories: Vec<CategoryTotal>,
    pub timeline: Vec<Segment>,
    pub first_active: Option<i64>,
    pub last_active: Option<i64>,
    pub longest_focus: Option<Focus>,
    pub focus_count: usize,
    /// Every focus session of the day, in time order.
    pub focus_sessions: Vec<Focus>,
    pub app_switches: i64,
    /// Average daily total over the last 30 days with data. Only for today, and only with 7+ days of data.
    pub daily_average: Option<i64>,
    /// Average of what those days had tracked by this time of day. Only for today, same condition.
    /// Today's total so far is compared with this, not with the full-day average.
    pub usual_by_now: Option<i64>,
    /// True when any usage has ever been recorded.
    pub has_any_data: bool,
}

/// Paints sessions, then machine-off states, then away, over `[from, to)`; whatever remains is untracked.
fn build_timeline(sessions: &[Seg], periods: &[Period], from: i64, to: i64, info: &HashMap<String, AppInfo>) -> Vec<Segment> {
    if to <= from {
        return Vec::new();
    }
    let mut cuts: Vec<i64> = vec![from, to];
    for s in sessions {
        cuts.extend([s.start, s.end]);
    }
    for p in periods {
        cuts.extend([p.start, p.end]);
    }
    cuts.retain(|t| *t >= from && *t <= to);
    cuts.sort_unstable();
    cuts.dedup();

    let mut out: Vec<Segment> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let seg = if let Some(s) = sessions.iter().find(|s| s.start <= a && s.end >= b) {
            Segment {
                start: a,
                end: b,
                kind: "session".into(),
                reason: None,
                app: Some(s.app.clone()),
                name: Some(display_name(&s.app, info)),
                category: Some(category_of(&s.app, info)),
            }
        } else if let Some(p) = periods.iter().filter(|p| p.start <= a && p.end >= b).max_by_key(|p| p.kind.priority()) {
            let away = p.kind == StateKind::Away;
            Segment {
                start: a,
                end: b,
                kind: if away { "away" } else { "off" }.into(),
                reason: (!away).then(|| p.kind.reason().to_string()),
                app: None,
                name: None,
                category: None,
            }
        } else {
            Segment { start: a, end: b, kind: "untracked".into(), reason: None, app: None, name: None, category: None }
        };
        match out.last_mut() {
            Some(prev) if prev.kind == seg.kind && prev.reason == seg.reason && prev.app == seg.app => prev.end = seg.end,
            _ => out.push(seg),
        }
    }
    out
}

fn rollup_total(db: &Db, date: &str) -> Result<i64> {
    db.conn().query_row("SELECT COALESCE(SUM(seconds),0) FROM daily_app_totals WHERE date=?1", params![date], |r| r.get(0))
}

/// Seconds the live session adds to each local date beyond what the rollup already holds.
pub(crate) fn live_rows(zone: Zone, live: &Option<OpenSession>) -> Vec<(String, String, i64)> {
    match live_segment(live) {
        Some(s) => split_days(zone, s.start, s.end).into_iter().map(|(d, secs)| (d, s.app.clone(), secs)).collect(),
        None => Vec::new(),
    }
}

/// Total tracked seconds for one local date: the rollup plus the unflushed live part.
/// The tray tooltip and every page use this number, so they always agree.
pub fn day_total(db: &Db, date: NaiveDate, live: &Option<OpenSession>) -> Result<i64> {
    let key = date_string(date);
    let extra: i64 = live_rows(db.zone(), live).iter().filter(|r| r.0 == key).map(|r| r.2).sum();
    Ok(rollup_total(db, &key)? + extra)
}

/// A fresh install shows "No data yet" until the first minute has been recorded.
fn has_any_data(db: &Db, live: &Option<OpenSession>) -> Result<bool> {
    let stored: i64 = db.conn().query_row("SELECT COALESCE(SUM(seconds),0) FROM daily_app_totals", [], |r| r.get(0))?;
    let unflushed = live_segment(live).map(|s| s.end - s.start).unwrap_or(0);
    Ok(stored + unflushed >= 60)
}

/// The most recent 30 days that have data before `before`, newest first, with their totals.
/// Empty until 7 such days exist, because no average is shown before that.
fn recent_data_days(db: &Db, before: NaiveDate) -> Result<Vec<(NaiveDate, i64)>> {
    let mut st = db.conn().prepare_cached(
        "SELECT date, SUM(seconds) FROM daily_app_totals WHERE date < ?1
         GROUP BY date HAVING SUM(seconds) > 0 ORDER BY date DESC LIMIT ?2",
    )?;
    let days: Vec<(NaiveDate, i64)> = st
        .query_map(params![date_string(before), AVERAGE_WINDOW_DAYS], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|(d, s)| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok().map(|d| (d, s)))
        .collect();
    Ok(if days.len() < AVERAGE_MIN_DAYS { Vec::new() } else { days })
}

/// Mean daily total over the most recent 30 days that have data before `before`.
fn daily_average(days: &[(NaiveDate, i64)]) -> Option<i64> {
    (!days.is_empty()).then(|| days.iter().map(|d| d.1).sum::<i64>() / days.len() as i64)
}

/// What those same days had tracked by the same time of day (`elapsed` seconds after the
/// start of the day). This is the fair yardstick for a day that is still in progress.
fn usual_by_now(db: &Db, days: &[(NaiveDate, i64)], elapsed: i64) -> Result<Option<i64>> {
    if days.is_empty() {
        return Ok(None);
    }
    let zone = db.zone();
    let mut sum = 0;
    for (date, _) in days {
        let (from, to) = day_bounds(zone, *date);
        let cut = (from + elapsed).min(to);
        sum += load_sessions(db, from, cut, &None)?.iter().map(|s| s.end - s.start).sum::<i64>();
    }
    Ok(Some(sum / days.len() as i64))
}

pub fn get_day(db: &Db, date: &str, now: i64, live: &Option<OpenSession>) -> std::result::Result<DayData, String> {
    let date_nd = parse_date(date)?;
    compute_day(db, date_nd, now, live).map_err(|e| e.to_string())
}

fn compute_day(db: &Db, date: NaiveDate, now: i64, live: &Option<OpenSession>) -> Result<DayData> {
    let zone = db.zone();
    let (from, to) = day_bounds(zone, date);
    let today = zone.date_of(now);
    let is_today = date == today;
    let visible_end = if is_today { now.clamp(from, to) } else if date > today { from } else { to };

    let info = load_info(db)?;
    let sessions = load_sessions(db, from, visible_end, live)?;
    let periods = state_periods(db, from, visible_end, now)?;

    let mut per_app: HashMap<&str, i64> = HashMap::new();
    for s in &sessions {
        *per_app.entry(s.app.as_str()).or_default() += s.end - s.start;
    }
    let mut apps: Vec<AppTotal> = per_app
        .iter()
        .map(|(app, secs)| AppTotal {
            app: app.to_string(),
            name: display_name(app, &info),
            category: category_of(app, &info),
            seconds: *secs,
        })
        .collect();
    apps.sort_by(|a, b| b.seconds.cmp(&a.seconds).then_with(|| a.app.cmp(&b.app)));
    let total: i64 = apps.iter().map(|a| a.seconds).sum();
    let categories = category_totals(apps.iter().map(|a| (a.category.as_str(), a.seconds)));

    let (daily_average, usual_by_now) = if is_today {
        let days = recent_data_days(db, date)?;
        (daily_average(&days), usual_by_now(db, &days, visible_end - from)?)
    } else {
        (None, None)
    };

    let focus = focus_sessions(&sessions, &periods);
    let to_focus = |f: &FocusRun| Focus {
        app: f.app.clone(),
        name: display_name(&f.app, &info),
        category: category_of(&f.app, &info),
        start: f.start,
        end: f.end,
        seconds: f.seconds,
    };
    let longest = focus.iter().max_by_key(|f| f.seconds).map(to_focus);
    let focus_sessions_out: Vec<Focus> = focus.iter().map(to_focus).collect();

    let timeline = build_timeline(&sessions, &periods, from, visible_end, &info);
    Ok(DayData {
        date: date_string(date),
        is_today,
        day_start: from,
        day_end: to,
        visible_end,
        total,
        apps,
        categories,
        timeline,
        first_active: sessions.first().map(|s| s.start),
        last_active: sessions.last().map(|s| s.end),
        longest_focus: longest,
        focus_count: focus.len(),
        focus_sessions: focus_sessions_out,
        app_switches: count_switches(&sessions),
        daily_average,
        usual_by_now,
        has_any_data: has_any_data(db, live)?,
    })
}

/// Category totals in the fixed category order, zero categories included.
pub(crate) fn category_totals<'a>(items: impl Iterator<Item = (&'a str, i64)>) -> Vec<CategoryTotal> {
    let mut m: HashMap<&str, i64> = HashMap::new();
    for (c, s) in items {
        *m.entry(c).or_default() += s;
    }
    CATEGORIES.iter().map(|c| CategoryTotal { category: c.to_string(), seconds: m.get(c).copied().unwrap_or(0) }).collect()
}

// ---- range summary ----------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
pub struct DayRow {
    pub date: String,
    pub total: i64,
    /// Seconds per category, in the order of `RangeData::categories`.
    pub by_category: Vec<i64>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Previous {
    pub start_date: String,
    pub end_date: String,
    /// Total over the part of the previous period that matches the days elapsed in this one.
    pub total: i64,
    pub compared_days: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct RangeData {
    pub start_date: String,
    pub end_date: String,
    pub categories: Vec<String>,
    pub days: Vec<DayRow>,
    pub total: i64,
    pub apps: Vec<AppTotal>,
    pub category_totals: Vec<CategoryTotal>,
    /// Days from the first tracked day (or range start) to today (or range end) used for the average.
    pub average_days: i64,
    pub daily_average: i64,
    pub previous: Option<Previous>,
    /// Percent change against `previous`, when it has data.
    pub change_pct: Option<f64>,
    /// This range has at least a minute of tracked time.
    pub has_data: bool,
    /// Anything has ever been recorded (false on a fresh install).
    pub has_any_data: bool,
}

pub(crate) type Row3 = (String, String, i64);

pub(crate) fn rollup_rows(db: &Db, start: NaiveDate, end: NaiveDate) -> Result<Vec<Row3>> {
    let mut st = db.conn().prepare_cached(
        "SELECT date,app,seconds FROM daily_app_totals WHERE date >= ?1 AND date <= ?2 AND seconds > 0",
    )?;
    let rows = st.query_map(params![date_string(start), date_string(end)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    rows.collect()
}

pub(crate) fn last_day_of_month(d: NaiveDate) -> NaiveDate {
    let (y, m) = if d.month() == 12 { (d.year() + 1, 1) } else { (d.year(), d.month() + 1) };
    NaiveDate::from_ymd_opt(y, m, 1).unwrap().pred_opt().unwrap()
}

pub fn get_range(db: &Db, start: &str, end: &str, now: i64, live: &Option<OpenSession>) -> std::result::Result<RangeData, String> {
    let s = parse_date(start)?;
    let e = parse_date(end)?;
    if e < s || (e - s).num_days() > 3660 {
        return Err("invalid range".into());
    }
    compute_range(db, s, e, now, live).map_err(|e| e.to_string())
}

fn compute_range(db: &Db, start: NaiveDate, end: NaiveDate, now: i64, live: &Option<OpenSession>) -> Result<RangeData> {
    let zone = db.zone();
    let today = zone.date_of(now);
    let info = load_info(db)?;

    let mut rows = rollup_rows(db, start, end)?;
    let (sk, ek) = (date_string(start), date_string(end));
    rows.extend(live_rows(zone, live).into_iter().filter(|r| r.0 >= sk && r.0 <= ek));

    let n_days = (end - start).num_days() + 1;
    let mut day_idx: BTreeMap<String, usize> = BTreeMap::new();
    let mut days: Vec<DayRow> = (0..n_days)
        .map(|i| {
            let d = date_string(start + Duration::days(i));
            day_idx.insert(d.clone(), i as usize);
            DayRow { date: d, total: 0, by_category: vec![0; CATEGORIES.len()] }
        })
        .collect();
    let mut per_app: HashMap<String, i64> = HashMap::new();
    for (date, app, secs) in &rows {
        let Some(&i) = day_idx.get(date) else { continue };
        let cat = category_of(app, &info);
        let ci = CATEGORIES.iter().position(|c| *c == cat).unwrap_or(CATEGORIES.len() - 1);
        days[i].total += secs;
        days[i].by_category[ci] += secs;
        *per_app.entry(app.clone()).or_default() += secs;
    }
    let total: i64 = days.iter().map(|d| d.total).sum();
    let mut apps: Vec<AppTotal> = per_app
        .into_iter()
        .map(|(app, seconds)| AppTotal { name: display_name(&app, &info), category: category_of(&app, &info), app, seconds })
        .collect();
    apps.sort_by(|a, b| b.seconds.cmp(&a.seconds).then_with(|| a.app.cmp(&b.app)));
    let category_totals = category_totals(apps.iter().map(|a| (a.category.as_str(), a.seconds)));

    // Days that have happened so far, for an honest average and a fair comparison.
    let last_elapsed = end.min(today);
    let compared_days = if last_elapsed < start { 0 } else { (last_elapsed - start).num_days() + 1 };
    let first_data: Option<String> =
        db.conn().query_row("SELECT MIN(date) FROM daily_app_totals WHERE seconds > 0", [], |r| r.get(0))?;
    let first_data = first_data
        .and_then(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok())
        .or_else(|| live_segment(live).map(|_| today));
    let average_days = match first_data {
        Some(f) if last_elapsed >= start.max(f) => (last_elapsed - start.max(f)).num_days() + 1,
        _ => 0,
    };
    let daily_average = if average_days > 0 { total / average_days } else { 0 };

    // A whole calendar month is compared with the previous calendar month; any other range with
    // the period of equal length right before it.
    let is_month = start.day() == 1 && end == last_day_of_month(start);
    let (prev_start, prev_end) = if is_month {
        let prev_end = start.pred_opt().unwrap();
        (NaiveDate::from_ymd_opt(prev_end.year(), prev_end.month(), 1).unwrap(), prev_end)
    } else {
        (start - Duration::days(n_days), start.pred_opt().unwrap())
    };
    let (previous, change_pct) = if compared_days > 0 {
        let cmp_end = prev_end.min(prev_start + Duration::days(compared_days - 1));
        let prev_total: i64 = rollup_rows(db, prev_start, cmp_end)?.iter().map(|r| r.2).sum();
        let change = (prev_total > 0).then(|| (total as f64 - prev_total as f64) / prev_total as f64 * 100.0);
        let p = Previous {
            start_date: date_string(prev_start),
            end_date: date_string(prev_end),
            total: prev_total,
            compared_days: (cmp_end - prev_start).num_days() + 1,
        };
        (Some(p), change)
    } else {
        (None, None)
    };

    Ok(RangeData {
        start_date: date_string(start),
        end_date: date_string(end),
        categories: CATEGORIES.iter().map(|c| c.to_string()).collect(),
        days,
        total,
        apps,
        category_totals,
        average_days,
        daily_average,
        previous,
        change_pct,
        has_data: total >= 60,
        has_any_data: has_any_data(db, live)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    const D0: i64 = 1_710_028_800; // 2024-03-10 00:00:00 UTC
    const H: i64 = 3600;
    const M: i64 = 60;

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

    fn ev(db: &Db, ts: i64, kind: &str) {
        db.insert_event(ts, kind).unwrap();
    }

    fn seg(app: &str, start: i64, end: i64) -> Seg {
        Seg { start, end, app: app.into() }
    }

    fn day(db: &Db, off_days: i64, now: i64) -> DayData {
        let date = date_string(zone().date_of(D0 + off_days * 86_400));
        get_day(db, &date, now, &None).unwrap()
    }

    #[test]
    fn day_totals_per_app_and_category() {
        let mut d = db();
        d.upsert_app_info("code.exe", Some("Visual Studio Code"), "Work").unwrap();
        d.upsert_app_info("chrome.exe", Some("Google Chrome"), "Browser").unwrap();
        add(&mut d, "code.exe", D0 + 9 * H, D0 + 11 * H);
        add(&mut d, "chrome.exe", D0 + 11 * H, D0 + 11 * H + 30 * M);
        let r = day(&d, 0, D0 + 86_400 + 10);
        assert_eq!(r.total, 2 * H + 30 * M);
        assert_eq!(r.apps[0].name, "Visual Studio Code");
        assert_eq!(r.apps[0].seconds, 2 * H);
        let work = r.categories.iter().find(|c| c.category == "Work").unwrap().seconds;
        let browser = r.categories.iter().find(|c| c.category == "Browser").unwrap().seconds;
        assert_eq!((work, browser), (2 * H, 30 * M));
        assert_eq!(r.categories.len(), 6);
        assert_eq!(r.first_active, Some(D0 + 9 * H));
        assert_eq!(r.last_active, Some(D0 + 11 * H + 30 * M));
    }

    #[test]
    fn midnight_session_is_split_between_days_and_never_exceeds_a_day() {
        let mut d = db();
        add(&mut d, "a.exe", D0 + 22 * H, D0 + 26 * H); // 22:00 -> 02:00 next day
        let a = day(&d, 0, D0 + 3 * 86_400);
        let b = day(&d, 1, D0 + 3 * 86_400);
        assert_eq!((a.total, b.total), (2 * H, 2 * H));
        assert!(a.total <= 86_400 && b.total <= 86_400);
        assert_eq!(b.first_active, Some(D0 + 86_400));
    }

    #[test]
    fn day_total_equals_get_day_total_and_rollup() {
        let mut d = db();
        add(&mut d, "a.exe", D0 + H, D0 + 2 * H);
        add(&mut d, "b.exe", D0 + 22 * H, D0 + 30 * H);
        for off in 0..2 {
            let now = D0 + 5 * 86_400;
            let r = day(&d, off, now);
            let date = zone().date_of(D0 + off * 86_400);
            assert_eq!(r.total, day_total(&d, date, &None).unwrap());
        }
    }

    #[test]
    fn live_session_counts_the_same_in_total_and_day() {
        let mut d = db();
        let mut s = OpenSession::new("a.exe", D0 + H);
        s.end_ts = D0 + H + 10 * M;
        d.persist_session(&mut s).unwrap(); // flushed
        s.end_ts = D0 + H + 25 * M; // 15 more minutes not yet flushed
        let live = Some(s.clone());
        let now = D0 + H + 25 * M;
        let date = zone().date_of(D0);
        assert_eq!(day_total(&d, date, &live).unwrap(), 25 * M);
        let r = get_day(&d, &date_string(date), now, &live).unwrap();
        assert_eq!(r.total, 25 * M);
        assert_eq!(r.timeline.iter().filter(|s| s.kind == "session").count(), 1, "seam must be merged");
        let range = get_range(&d, &date_string(date), &date_string(date), now, &live).unwrap();
        assert_eq!(range.total, 25 * M);
    }

    #[test]
    fn timeline_distinguishes_locked_asleep_away_and_untracked() {
        let mut d = db();
        ev(&d, D0 + 8 * H, "tracker_start");
        add(&mut d, "a.exe", D0 + 9 * H, D0 + 10 * H);
        ev(&d, D0 + 10 * H, "lock");
        ev(&d, D0 + 10 * H + 20 * M, "unlock");
        add(&mut d, "a.exe", D0 + 10 * H + 20 * M, D0 + 11 * H);
        ev(&d, D0 + 11 * H, "idle_start");
        ev(&d, D0 + 11 * H + 10 * M, "idle_end");
        ev(&d, D0 + 12 * H, "sleep");
        ev(&d, D0 + 13 * H, "wake");
        let r = day(&d, 0, D0 + 86_400 + 1);
        let kinds: Vec<(String, Option<String>)> = r.timeline.iter().map(|s| (s.kind.clone(), s.reason.clone())).collect();
        assert_eq!(kinds[0], ("untracked".into(), None)); // before the first session
        assert!(kinds.contains(&("off".into(), Some("locked".into()))));
        assert!(kinds.contains(&("away".into(), None)));
        assert!(kinds.contains(&("off".into(), Some("asleep".into()))));
        // contiguous coverage of the whole day without overlaps
        assert_eq!(r.timeline.first().unwrap().start, D0);
        assert_eq!(r.timeline.last().unwrap().end, D0 + 86_400);
        for w in r.timeline.windows(2) {
            assert_eq!(w[0].end, w[1].start);
        }
    }

    #[test]
    fn timeline_of_today_stops_at_now() {
        let mut d = db();
        add(&mut d, "a.exe", D0 + 9 * H, D0 + 10 * H);
        let now = D0 + 10 * H + 30 * M;
        let r = day(&d, 0, now);
        assert!(r.is_today);
        assert_eq!(r.visible_end, now);
        assert_eq!(r.timeline.last().unwrap().end, now);
    }

    #[test]
    fn a_lock_open_at_quit_does_not_leak_into_later_time() {
        let d = db();
        ev(&d, D0 + 8 * H, "tracker_start");
        ev(&d, D0 + 9 * H, "lock");
        ev(&d, D0 + 9 * H + 5 * M, "tracker_stop");
        ev(&d, D0 + 15 * H, "tracker_start");
        let p = state_periods(&d, D0, D0 + 86_400, D0 + 86_400).unwrap();
        assert_eq!(p, vec![Period { start: D0 + 9 * H, end: D0 + 9 * H + 5 * M, kind: StateKind::Locked }]);
    }

    #[test]
    fn state_at_start_of_day_is_carried_over() {
        let d = db();
        ev(&d, D0 - 5 * H, "tracker_start");
        ev(&d, D0 - H, "lock"); // locked overnight
        ev(&d, D0 + 2 * H, "unlock");
        let p = state_periods(&d, D0, D0 + 86_400, D0 + 86_400).unwrap();
        assert_eq!(p, vec![Period { start: D0, end: D0 + 2 * H, kind: StateKind::Locked }]);
    }

    #[test]
    fn focus_counts_only_time_in_the_app_not_the_detour() {
        // VS Code 30m -> Chrome 8m -> VS Code 20m: one session from 0 to 58m, 50m of it in VS Code
        let s = vec![seg("code.exe", 0, 30 * M), seg("chrome.exe", 30 * M, 38 * M), seg("code.exe", 38 * M, 58 * M)];
        let f = focus_sessions(&s, &[]);
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].app.as_str(), f[0].start, f[0].end, f[0].seconds), ("code.exe", 0, 58 * M, 50 * M));
    }

    #[test]
    fn switching_back_and_forth_is_not_focus() {
        // Two programs alternating every 5 minutes for 40 minutes: 20 minutes each, below 25.
        let mut s = Vec::new();
        for i in 0..8 {
            let app = if i % 2 == 0 { "code.exe" } else { "notes.exe" };
            s.push(seg(app, i * 5 * M, (i + 1) * 5 * M));
        }
        assert!(focus_sessions(&s, &[]).is_empty());
    }

    #[test]
    fn focus_time_never_exceeds_the_time_tracked() {
        // The same alternation over 70 minutes: each program is 35m, and together they are 70m.
        let mut s = Vec::new();
        for i in 0..14 {
            let app = if i % 2 == 0 { "code.exe" } else { "notes.exe" };
            s.push(seg(app, i * 5 * M, (i + 1) * 5 * M));
        }
        let f = focus_sessions(&s, &[]);
        assert_eq!(f.iter().map(|x| x.seconds).sum::<i64>(), 70 * M);
    }

    #[test]
    fn focus_stays_one_session_across_a_short_lock() {
        // VS Code 30m -> Chrome 4m -> locked 4m -> VS Code 20m: the 8 minute gap is under 10
        let s = vec![seg("code.exe", 0, 30 * M), seg("chrome.exe", 30 * M, 34 * M), seg("code.exe", 38 * M, 58 * M)];
        let lock = [Period { start: 34 * M, end: 38 * M, kind: StateKind::Locked }];
        let f = focus_sessions(&s, &lock);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].seconds, 50 * M);
        assert_eq!((f[0].start, f[0].end), (0, 58 * M));
    }

    #[test]
    fn focus_gap_boundary_is_exactly_ten_minutes() {
        let far = vec![seg("code.exe", 0, 30 * M), seg("code.exe", 41 * M, 71 * M)];
        assert_eq!(focus_sessions(&far, &[]).len(), 2);
        let near = vec![seg("code.exe", 0, 30 * M), seg("code.exe", 40 * M, 70 * M)];
        let f = focus_sessions(&near, &[]);
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].seconds, f[0].end), (60 * M, 70 * M));
    }

    #[test]
    fn focus_needs_25_minutes() {
        assert!(focus_sessions(&[seg("a.exe", 0, 25 * M - 1)], &[]).is_empty());
        assert_eq!(focus_sessions(&[seg("a.exe", 0, 25 * M)], &[]).len(), 1);
    }

    #[test]
    fn focus_does_not_double_count_overlapping_away_and_lock() {
        let s = vec![seg("a.exe", 0, 20 * M), seg("a.exe", 25 * M, 50 * M)];
        let p = [
            Period { start: 10 * M, end: 14 * M, kind: StateKind::Away },
            Period { start: 12 * M, end: 16 * M, kind: StateKind::Locked },
        ];
        // 45m in the app, minus the 6m the two periods cover together (not 8m)
        assert_eq!(focus_sessions(&s, &p)[0].seconds, 39 * M);
    }

    #[test]
    fn switches_ignore_returns_after_gaps() {
        let s = vec![
            seg("a.exe", 0, 100),
            seg("b.exe", 100, 200),   // switch
            seg("a.exe", 200, 300),   // switch
            seg("b.exe", 1000, 1100), // after a gap (lock etc.): a return, not a switch
        ];
        assert_eq!(count_switches(&s), 2);
    }

    #[test]
    fn get_day_reports_focus_and_switches() {
        let mut d = db();
        add(&mut d, "code.exe", D0 + 9 * H, D0 + 9 * H + 40 * M);
        add(&mut d, "chrome.exe", D0 + 9 * H + 40 * M, D0 + 9 * H + 50 * M);
        add(&mut d, "code.exe", D0 + 9 * H + 50 * M, D0 + 10 * H + 10 * M);
        let r = day(&d, 0, D0 + 86_400 + 5);
        assert_eq!(r.app_switches, 2);
        assert_eq!(r.focus_count, 1);
        assert_eq!(r.longest_focus.as_ref().unwrap().seconds, 60 * M);
        // the whole list is returned, not only the longest
        assert_eq!(r.focus_sessions.len(), 1);
        let f = &r.focus_sessions[0];
        assert_eq!((f.app.as_str(), f.seconds, f.start, f.end), ("code.exe", 60 * M, D0 + 9 * H, D0 + 10 * H + 10 * M));
    }

    #[test]
    fn daily_average_needs_seven_days_and_only_shows_today() {
        let mut d = db();
        for i in 0..6 {
            add(&mut d, "a.exe", D0 + i * 86_400 + H, D0 + i * 86_400 + 3 * H);
        }
        let today_ts = D0 + 6 * 86_400 + 5 * H;
        add(&mut d, "a.exe", D0 + 6 * 86_400 + H, today_ts);
        assert_eq!(day(&d, 6, today_ts).daily_average, None, "only six earlier days");
        add(&mut d, "a.exe", D0 - 86_400 + H, D0 - 86_400 + 5 * H); // a seventh earlier day, 4h
        let r = day(&d, 6, today_ts);
        assert_eq!(r.daily_average, Some((6 * 2 * H + 4 * H) / 7));
        assert_eq!(day(&d, 0, today_ts).daily_average, None, "past days show no comparison");
    }

    #[test]
    fn usual_by_now_compares_with_the_same_time_of_day() {
        let mut d = db();
        // seven earlier days, each 2h from 09:00 to 11:00
        for i in 1..=7 {
            let base = D0 - i * 86_400;
            add(&mut d, "a.exe", base + 9 * H, base + 11 * H);
        }
        let today_nine_thirty = D0 + 9 * H + 30 * M;
        add(&mut d, "a.exe", D0 + 9 * H, today_nine_thirty);
        let r = day(&d, 0, today_nine_thirty);
        assert_eq!(r.daily_average, Some(2 * H), "full-day average");
        assert_eq!(r.usual_by_now, Some(30 * M), "by 09:30 those days had 30 minutes");
        // at 08:00 nothing had happened yet on those days
        let early = day(&d, 0, D0 + 8 * H);
        assert_eq!(early.usual_by_now, Some(0));
        // at 23:00 they had their whole 2h
        assert_eq!(day(&d, 0, D0 + 23 * H).usual_by_now, Some(2 * H));
    }

    #[test]
    fn usual_by_now_needs_seven_days_too() {
        let mut d = db();
        for i in 1..=6 {
            add(&mut d, "a.exe", D0 - i * 86_400 + 9 * H, D0 - i * 86_400 + 11 * H);
        }
        let r = day(&d, 0, D0 + 12 * H);
        assert_eq!((r.daily_average, r.usual_by_now), (None, None));
    }

    #[test]
    fn range_groups_by_day_and_category_and_compares_with_previous() {
        let mut d = db();
        d.upsert_app_info("code.exe", Some("Code"), "Work").unwrap();
        d.upsert_app_info("steam.exe", Some("Steam"), "Entertainment").unwrap();
        // previous week (Sun 2024-03-03 .. Sat 03-09): 2h
        add(&mut d, "code.exe", D0 - 3 * 86_400 + H, D0 - 3 * 86_400 + 3 * H);
        // this week (Sun 03-10 .. Sat 03-16): 3h work on the 10th, 1h steam on the 12th
        add(&mut d, "code.exe", D0 + H, D0 + 4 * H);
        add(&mut d, "steam.exe", D0 + 2 * 86_400 + H, D0 + 2 * 86_400 + 2 * H);
        let now = D0 + 6 * 86_400 + 12 * H; // a Saturday, so the week has fully elapsed
        let r = get_range(&d, "2024-03-10", "2024-03-16", now, &None).unwrap();
        assert_eq!(r.days.len(), 7);
        assert_eq!(r.total, 4 * H);
        assert_eq!(r.days[0].total, 3 * H);
        assert_eq!(r.days[2].by_category[2], H); // Entertainment is the third category
        assert_eq!(r.previous.as_ref().unwrap().total, 2 * H);
        assert_eq!(r.change_pct, Some(100.0));
        assert_eq!(r.apps[0].app, "code.exe");
        assert_eq!(r.daily_average, 4 * H / 7);
    }

    #[test]
    fn partial_current_period_is_compared_over_the_same_number_of_days() {
        let mut d = db();
        // previous week: 2h on its first day, 10h on its last
        add(&mut d, "a.exe", D0 - 7 * 86_400 + H, D0 - 7 * 86_400 + 3 * H);
        add(&mut d, "a.exe", D0 - 86_400 + H, D0 - 86_400 + 11 * H);
        // this week: only the first day so far, 4h
        add(&mut d, "a.exe", D0 + H, D0 + 5 * H);
        let now = D0 + 6 * H;
        let r = get_range(&d, "2024-03-10", "2024-03-16", now, &None).unwrap();
        let p = r.previous.unwrap();
        assert_eq!((p.compared_days, p.total), (1, 2 * H));
        assert_eq!(r.change_pct, Some(100.0));
        assert_eq!(r.average_days, 1);
        assert_eq!(r.daily_average, 4 * H);
    }

    #[test]
    fn a_calendar_month_is_compared_with_the_previous_calendar_month() {
        let mut d = db();
        add(&mut d, "a.exe", D0 - 20 * 86_400 + H, D0 - 20 * 86_400 + 2 * H); // 2024-02-19
        add(&mut d, "a.exe", D0 + H, D0 + 3 * H); // 2024-03-10
        let now = D0 + 40 * 86_400;
        let r = get_range(&d, "2024-03-01", "2024-03-31", now, &None).unwrap();
        let p = r.previous.unwrap();
        assert_eq!((p.start_date.as_str(), p.end_date.as_str()), ("2024-02-01", "2024-02-29"));
        assert_eq!(p.total, H);
        assert_eq!(r.days.len(), 31);
    }

    #[test]
    fn empty_database_has_no_data_and_does_not_fail() {
        let d = db();
        let r = day(&d, 0, D0 + H);
        assert!(!r.has_any_data && r.total == 0 && r.timeline.len() == 1);
        let g = get_range(&d, "2024-03-10", "2024-03-16", D0 + H, &None).unwrap();
        assert!(!g.has_data && !g.has_any_data && g.change_pct.is_none());
    }

    #[test]
    fn no_data_state_lasts_until_a_minute_is_recorded() {
        let mut d = db();
        add(&mut d, "a.exe", D0 + H, D0 + H + 59);
        assert!(!day(&d, 0, D0 + 2 * H).has_any_data);
        add(&mut d, "a.exe", D0 + 2 * H, D0 + 2 * H + 1);
        assert!(day(&d, 0, D0 + 3 * H).has_any_data);
    }

    #[test]
    fn rejects_bad_dates() {
        let d = db();
        assert!(get_day(&d, "not-a-date", D0, &None).is_err());
        assert!(get_range(&d, "2024-03-16", "2024-03-10", D0, &None).is_err());
    }
}
