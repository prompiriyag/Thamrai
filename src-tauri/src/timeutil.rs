//! Time helpers. All stored times are unix seconds (UTC); days are split in local time, at the
//! hour the user chose as the start of the day.

use chrono::{DateTime, Datelike, FixedOffset, Local, NaiveDate, TimeZone};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The latest hour a day may start at (11 AM). Later than that, "today" would mostly be yesterday.
pub const MAX_DAY_START_HOUR: u32 = 11;

#[derive(Clone, Copy, Debug)]
enum Tz {
    Local,
    Fixed(FixedOffset),
}

/// Decides where one day ends and the next begins: local time, with the day starting at
/// `start_hour` (0 is midnight; 4 makes 1 AM still count as the evening before).
/// A fixed offset exists so tests do not depend on the machine's time zone.
#[derive(Clone, Copy, Debug)]
pub struct Zone {
    tz: Tz,
    start_hour: u32,
}

impl Zone {
    pub fn local(start_hour: u32) -> Zone {
        Zone { tz: Tz::Local, start_hour: start_hour.min(MAX_DAY_START_HOUR) }
    }

    #[allow(dead_code)]
    pub fn fixed(offset: FixedOffset) -> Zone {
        Zone { tz: Tz::Fixed(offset), start_hour: 0 }
    }

    /// The same zone with the day starting at another hour.
    pub fn with_start_hour(self, start_hour: u32) -> Zone {
        Zone { start_hour: start_hour.min(MAX_DAY_START_HOUR), ..self }
    }

    pub fn start_hour(&self) -> u32 {
        self.start_hour
    }

    /// The day `ts` belongs to. Before the start hour, that is the previous calendar date.
    pub fn date_of(&self, ts: i64) -> NaiveDate {
        let local = DateTime::from_timestamp(ts, 0).map(|d| match self.tz {
            Tz::Local => d.with_timezone(&Local).naive_local(),
            Tz::Fixed(o) => d.with_timezone(&o).naive_local(),
        });
        local.map(|t| (t - chrono::Duration::hours(self.start_hour as i64)).date()).unwrap_or_default()
    }

    /// Unix time at which `date` starts: its start hour in local time.
    pub fn day_start(&self, date: NaiveDate) -> i64 {
        // A DST jump can remove that hour itself; walk forward until a valid local time exists.
        for hour in self.start_hour..self.start_hour + 4 {
            let naive = date.and_hms_opt(hour, 0, 0).unwrap();
            let found = match self.tz {
                Tz::Local => Local.from_local_datetime(&naive).earliest().map(|d| d.timestamp()),
                Tz::Fixed(o) => o.from_local_datetime(&naive).earliest().map(|d| d.timestamp()),
            };
            if let Some(ts) = found {
                return ts;
            }
        }
        0
    }
}

/// Local "YYYY-MM-DD HH:MM:SS" for log lines.
pub fn fmt_ts(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| ts.to_string())
}

/// "4h 12m", or "12m" under an hour. Shared by the tray tooltip so it matches the pages.
pub fn fmt_duration(secs: i64) -> String {
    let secs = secs.max(0);
    if secs > 0 && secs < 60 {
        return "<1m".into();
    }
    let (h, m) = (secs / 3600, secs % 3600 / 60);
    if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

pub fn date_string(date: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

/// Splits `[start, end)` where days start. Returns `(YYYY-MM-DD, seconds)` pairs in order.
pub fn split_days(zone: Zone, start: i64, end: i64) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    let mut cur = start;
    while cur < end {
        let date = zone.date_of(cur);
        let next = zone.day_start(date.succ_opt().unwrap_or(date));
        let seg_end = end.min(next.max(cur + 1));
        out.push((date_string(date), seg_end - cur));
        cur = seg_end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc() -> Zone {
        Zone::fixed(FixedOffset::east_opt(0).unwrap())
    }

    #[test]
    fn durations_are_formatted_like_the_ui() {
        assert_eq!(fmt_duration(0), "0m");
        assert_eq!(fmt_duration(30), "<1m");
        assert_eq!(fmt_duration(12 * 60), "12m");
        assert_eq!(fmt_duration(3600), "1h 0m");
        assert_eq!(fmt_duration(4 * 3600 + 12 * 60 + 59), "4h 12m");
    }

    #[test]
    fn within_one_day() {
        // 2024-03-10 10:00 -> 11:30 UTC
        let s = 1_710_064_800;
        assert_eq!(split_days(utc(), s, s + 5400), vec![("2024-03-10".into(), 5400)]);
    }

    #[test]
    fn crosses_midnight() {
        // 2024-03-10 23:30 UTC -> 2024-03-11 00:45 UTC
        let s = 1_710_113_400;
        assert_eq!(
            split_days(utc(), s, s + 4500),
            vec![("2024-03-10".into(), 1800), ("2024-03-11".into(), 2700)]
        );
    }

    #[test]
    fn crosses_midnight_in_offset_zone() {
        // UTC+7: 2024-03-10 17:00 UTC (1_710_090_000) is local midnight on the 11th.
        let zone = Zone::fixed(FixedOffset::east_opt(7 * 3600).unwrap());
        let s = 1_710_090_000 - 600; // 10 minutes before local midnight
        assert_eq!(
            split_days(zone, s, s + 1200),
            vec![("2024-03-10".into(), 600), ("2024-03-11".into(), 600)]
        );
    }

    #[test]
    fn a_later_day_start_keeps_the_night_with_the_evening_before() {
        let zone = utc().with_start_hour(4);
        // 2024-03-11 01:30 UTC still belongs to the 10th; 04:00 starts the 11th.
        assert_eq!(zone.date_of(1_710_120_600), NaiveDate::from_ymd_opt(2024, 3, 10).unwrap());
        assert_eq!(zone.date_of(1_710_129_600), NaiveDate::from_ymd_opt(2024, 3, 11).unwrap());
        assert_eq!(zone.day_start(NaiveDate::from_ymd_opt(2024, 3, 11).unwrap()), 1_710_129_600);
        // 2024-03-10 23:30 -> 2024-03-11 05:00 UTC: split at 04:00, not at midnight.
        let s = 1_710_113_400;
        assert_eq!(
            split_days(zone, s, s + 5 * 3600 + 1800),
            vec![("2024-03-10".into(), 4 * 3600 + 1800), ("2024-03-11".into(), 3600)]
        );
    }

    #[test]
    fn spans_several_days_and_empty() {
        let s = 1_710_064_800;
        let parts = split_days(utc(), s, s + 3 * 86_400);
        assert_eq!(parts.len(), 4);
        assert_eq!(parts.iter().map(|p| p.1).sum::<i64>(), 3 * 86_400);
        assert!(split_days(utc(), s, s).is_empty());
    }
}
