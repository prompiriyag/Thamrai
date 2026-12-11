//! The tracking engine and the background thread that drives it.
//!
//! `Engine` is plain logic with every input passed in (time, active app, idle seconds, system
//! events), so it can be tested without an operating system. `run` is the thin loop around it.

use crate::categories::default_category;
use crate::db::{Db, OpenSession};
use crate::platform::{ActiveApp, Platform};
use crate::timeutil::{fmt_ts, now_ts};
use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const POLL_SECS: i64 = 5;
pub const FLUSH_SECS: i64 = 60;
pub const AFK_SECS: u64 = 180;
/// When the clock is set back by up to this much, counting waits until it passes the time already
/// recorded, so no stretch is counted twice. A bigger jump means the earlier clock was wrong;
/// counting then resumes at once rather than stopping for that long.
pub const CLOCK_BACK_WAIT_MAX_SECS: i64 = 600;

/// Notifications from the operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SysEvent {
    Lock,
    Unlock,
    Sleep,
    Wake,
    DisplayOff,
    DisplayOn,
    LidClosed,
    LidOpened,
}

/// Messages the collector thread accepts. System events carry the time they were received.
pub enum Msg {
    Sys(SysEvent, i64),
    SetAfk(bool),
    /// Work that must not overlap with the collector's own writes, such as deleting data.
    Run(Box<dyn FnOnce(&mut Engine) + Send>),
    /// Write everything and stop. The sender, if given, is told once the data is written.
    Shutdown(Option<std::sync::mpsc::Sender<()>>),
}

/// A copy of the session being tracked right now, shared with readers (tray tooltip, pages)
/// so they can include time that has not been flushed to the database yet.
pub type Live = Arc<Mutex<Option<OpenSession>>>;

pub struct Engine {
    db: Db,
    live: Live,
    open: Option<OpenSession>,
    /// Closed sessions whose database write failed; retried on later ticks.
    pending: Vec<OpenSession>,
    locked: bool,
    asleep: bool,
    display_off_flag: bool,
    lid_closed: bool,
    afk_enabled: bool,
    away: bool,
    away_since: i64,
    last_tick: Option<i64>,
    last_flush: i64,
    /// Nothing is counted before this time: after the clock was set back, it is the moment
    /// already recorded, so new sessions never overlap stored ones.
    resume_after: i64,
    known_apps: HashSet<String>,
}

impl Engine {
    pub fn new(db: Db, now: i64, live: Live) -> Engine {
        let afk_enabled = matches!(db.get_setting("afk_enabled"), Ok(Some(v)) if v == "1");
        // The clock may have been set back while the app was not running.
        let latest = db.latest_session_end().unwrap_or_else(|e| {
            log::error!("could not read the latest session: {e}");
            None
        });
        let resume_after = match latest {
            Some(end) if end > now && end - now <= CLOCK_BACK_WAIT_MAX_SECS => {
                log::info!("clock    is {}s behind the latest session; counting resumes after it", end - now);
                end
            }
            Some(end) if end > now => {
                log::warn!("clock    is {}s behind the latest session; counting anyway", end - now);
                now
            }
            _ => now,
        };
        let e = Engine {
            db,
            live,
            open: None,
            pending: Vec::new(),
            locked: false,
            asleep: false,
            display_off_flag: false,
            lid_closed: false,
            afk_enabled,
            away: false,
            away_since: 0,
            last_tick: None,
            last_flush: now,
            resume_after,
            known_apps: HashSet::new(),
        };
        e.record_event(now, "tracker_start");
        e
    }

    pub fn afk_enabled(&self) -> bool {
        self.afk_enabled
    }

    fn display_off(&self) -> bool {
        self.display_off_flag || self.lid_closed
    }

    /// True when the OS says the user can be using the machine (not locked, asleep or display off).
    pub fn system_active(&self) -> bool {
        !self.locked && !self.asleep && !self.display_off()
    }

    pub fn counting(&self) -> bool {
        self.system_active() && !(self.afk_enabled && self.away)
    }

    fn record_event(&self, ts: i64, kind: &str) {
        match self.db.insert_event(ts, kind) {
            Ok(()) => log::info!("event    {}  {}", fmt_ts(ts), kind),
            Err(e) => log::error!("could not store event {kind}: {e}"),
        }
    }

    /// Credits the time since the last tick to the open session, unless the gap is too large
    /// to trust (the machine may have been asleep).
    fn extend_open_to(&mut self, now: i64) {
        if let Some(s) = self.open.as_mut() {
            if now >= s.end_ts && now - s.end_ts <= 2 * POLL_SECS {
                s.end_ts = now;
            }
        }
    }

    /// Closes the open session at its current end time and writes it.
    fn close_session(&mut self) {
        let Some(mut s) = self.open.take() else { return };
        match self.db.persist_session(&mut s) {
            Ok(()) => {
                if s.id.is_some() {
                    log::info!(
                        "session  {} -> {}  {:>6}s  {}",
                        fmt_ts(s.start_ts),
                        fmt_ts(s.end_ts),
                        s.end_ts - s.start_ts,
                        s.app
                    );
                }
            }
            Err(e) => {
                log::error!("could not store session of {}: {e}", s.app);
                self.pending.push(s);
            }
        }
    }

    fn retry_pending(&mut self) {
        let mut still = Vec::new();
        for mut s in std::mem::take(&mut self.pending) {
            if let Err(e) = self.db.persist_session(&mut s) {
                log::error!("retry failed for session of {}: {e}", s.app);
                still.push(s);
            }
        }
        self.pending = still;
    }

    fn flush(&mut self, now: i64) {
        self.retry_pending();
        if let Some(s) = self.open.as_mut() {
            if let Err(e) = self.db.persist_session(s) {
                log::error!("flush failed: {e}");
            } else {
                log::debug!("flushed open session of {}", s.app);
            }
        }
        self.last_flush = now;
    }

    /// Publishes the open session so readers can see time that is not in the database yet.
    fn sync_live(&self) {
        if let Ok(mut g) = self.live.lock() {
            *g = self.open.clone();
        }
    }

    /// Handles a lock, sleep or display notification at time `now`.
    pub fn on_sys_event(&mut self, ev: SysEvent, now: i64) {
        self.on_sys_event_inner(ev, now);
        self.sync_live();
    }

    fn on_sys_event_inner(&mut self, ev: SysEvent, now: i64) {
        let was_counting = self.counting();
        let was_display_off = self.display_off();
        let mut changed = None;
        match ev {
            SysEvent::Lock if !self.locked => {
                self.locked = true;
                changed = Some("lock");
            }
            SysEvent::Unlock if self.locked => {
                self.locked = false;
                changed = Some("unlock");
            }
            SysEvent::Sleep if !self.asleep => {
                self.asleep = true;
                changed = Some("sleep");
            }
            SysEvent::Wake if self.asleep => {
                self.asleep = false;
                changed = Some("wake");
            }
            SysEvent::DisplayOff => self.display_off_flag = true,
            SysEvent::DisplayOn => self.display_off_flag = false,
            SysEvent::LidClosed => self.lid_closed = true,
            SysEvent::LidOpened => self.lid_closed = false,
            _ => {}
        }
        // A closing session is cut at the moment the machine stopped being usable.
        if was_counting && !(self.system_active()) {
            self.extend_open_to(now);
            self.close_session();
        }
        if let Some(kind) = changed {
            self.record_event(now, kind);
        }
        if self.display_off() != was_display_off {
            self.record_event(now, if self.display_off() { "display_off" } else { "display_on" });
        }
    }

    pub fn set_afk_enabled(&mut self, enabled: bool, now: i64) {
        if enabled == self.afk_enabled {
            return;
        }
        if let Err(e) = self.db.set_setting("afk_enabled", if enabled { "1" } else { "0" }) {
            log::error!("could not store afk setting: {e}");
        }
        self.afk_enabled = enabled;
        if !enabled && self.away {
            self.away = false;
            self.record_event(now, "idle_end");
        }
        // Runs after the command's own write of the setting, so that one is folded in too.
        self.db.truncate_wal();
        log::info!("setting  afk_enabled = {enabled}");
    }

    fn update_afk(&mut self, now: i64, idle: u64) {
        if idle >= AFK_SECS && !self.away {
            // The threshold was crossed somewhere since the last tick.
            let floor = self.open.as_ref().map(|s| s.end_ts).or(self.last_tick).unwrap_or(now);
            let crossed = (now - idle as i64 + AFK_SECS as i64).clamp(floor.min(now), now);
            if self.system_active() {
                if let Some(s) = self.open.as_mut() {
                    s.end_ts = s.end_ts.max(crossed);
                }
                self.close_session();
            }
            self.away = true;
            self.away_since = crossed;
            self.record_event(crossed, "idle_start");
        } else if idle < AFK_SECS && self.away {
            self.away = false;
            let back = (now - idle as i64).max(self.away_since);
            self.record_event(back, "idle_end");
        }
    }

    /// One poll. `active` is `None` when the window could not be read. `idle` is only needed
    /// while AFK is on. `lookup` supplies a display name the first time an app is seen.
    pub fn tick(
        &mut self,
        now: i64,
        active: Option<ActiveApp>,
        idle: Option<u64>,
        lookup: &mut dyn FnMut(&ActiveApp) -> Option<String>,
    ) {
        self.tick_inner(now, active, idle, lookup);
        self.sync_live();
    }

    fn tick_inner(
        &mut self,
        now: i64,
        active: Option<ActiveApp>,
        idle: Option<u64>,
        lookup: &mut dyn FnMut(&ActiveApp) -> Option<String>,
    ) {
        if let Some(last) = self.last_tick {
            if now < last {
                // The clock was set back. End the session where it was, and do not count again
                // until the clock passes that point, so no stretch of time is counted twice.
                let back = last - now;
                if self.open.is_some() {
                    log::info!("clock    went back {back}s, closing session at the last tick");
                }
                self.close_session();
                if back <= CLOCK_BACK_WAIT_MAX_SECS {
                    self.resume_after = self.resume_after.max(last);
                } else {
                    log::warn!("clock    went back {back}s; counting resumes at once");
                    self.resume_after = now;
                }
            } else if now - last > 2 * POLL_SECS {
                // Sleep detection fallback: a long gap between ticks means the machine was not
                // running us (or no window could be read for a while).
                if self.open.is_some() {
                    log::info!("gap      {}s since the last tick, closing session at the last tick", now - last);
                }
                self.close_session();
            }
        }
        if now < self.resume_after {
            self.last_tick = Some(now);
            return;
        }

        if self.afk_enabled && self.system_active() {
            if let Some(idle) = idle {
                self.update_afk(now, idle);
            }
        }

        if !self.counting() {
            self.last_tick = Some(now);
            return;
        }
        let Some(active) = active else {
            // Unreadable window (empty desktop and similar): skip this tick entirely.
            return;
        };

        let excluded = self.db.is_excluded(&active.app).unwrap_or_else(|e| {
            log::error!("could not read exclusion for {}: {e}", active.app);
            false
        });
        if excluded {
            self.extend_open_to(now);
            self.close_session();
            self.last_tick = Some(now);
            return;
        }

        let same = self.open.as_ref().is_some_and(|s| s.app == active.app);
        if same {
            if let Some(s) = self.open.as_mut() {
                s.end_ts = s.end_ts.max(now);
            }
        } else {
            self.extend_open_to(now);
            self.close_session();
            self.register_app(&active, lookup);
            self.open = Some(OpenSession::new(&active.app, now));
        }

        if now - self.last_flush >= FLUSH_SECS {
            self.flush(now);
        }
        self.last_tick = Some(now);
    }

    fn register_app(&mut self, active: &ActiveApp, lookup: &mut dyn FnMut(&ActiveApp) -> Option<String>) {
        if self.known_apps.contains(&active.app) {
            return;
        }
        let name = lookup(active);
        match self.db.upsert_app_info(&active.app, name.as_deref(), default_category(&active.app)) {
            Ok(()) => {
                self.known_apps.insert(active.app.clone());
            }
            Err(e) => log::error!("could not store app info for {}: {e}", active.app),
        }
    }

    /// Deletes a year or month. The open session is written first; if it overlaps the deleted
    /// period it is dropped, so it can never write into rows that no longer exist.
    pub fn delete_period(&mut self, year: i32, month: Option<u32>, now: i64) -> Result<i64, String> {
        let b = crate::maintenance::period_bounds(self.db.zone(), year, month)?;
        self.flush(now);
        let removed = self.db.delete_period(year, month, now)?;
        if self.open.as_ref().is_some_and(|s| s.start_ts < b.to && s.end_ts > b.from) {
            self.open = None;
        }
        self.pending.clear();
        self.sync_live();
        log::info!("deleted {} {}: {removed}s", year, month.map(|m| format!("month {m}")).unwrap_or_else(|| "year".into()));
        Ok(removed)
    }

    /// Moves the start of the day. What is in memory is written first, so the rebuilt daily
    /// totals cover everything recorded so far.
    pub fn set_day_start_hour(&mut self, hour: u32, now: i64) -> Result<(), String> {
        self.flush(now);
        self.db.set_day_start_hour(hour).map_err(|e| e.to_string())?;
        self.sync_live();
        log::info!("day now starts at {hour}:00");
        Ok(())
    }

    pub fn delete_all(&mut self, now: i64) -> Result<i64, String> {
        self.flush(now);
        let removed = self.db.delete_all(now)?;
        self.open = None;
        self.pending.clear();
        self.sync_live();
        log::info!("deleted all data: {removed}s");
        Ok(removed)
    }

    /// Writes everything still in memory and records that the tracker stopped.
    pub fn shutdown(&mut self, now: i64) {
        self.extend_open_to(now);
        self.close_session();
        self.retry_pending();
        self.record_event(now, "tracker_stop");
        self.sync_live();
    }

    #[cfg(test)]
    pub fn db(&self) -> &Db {
        &self.db
    }

    #[cfg(test)]
    pub fn db_mut(&mut self) -> &mut Db {
        &mut self.db
    }
}

/// The collector thread body. Returns after `Msg::Shutdown` (or when the sender is dropped).
pub fn run<P: Platform>(mut engine: Engine, mut platform: P, rx: Receiver<Msg>) {
    let poll = Duration::from_secs(POLL_SECS as u64);
    let mut next = Instant::now();
    loop {
        match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Msg::Sys(ev, ts)) => engine.on_sys_event(ev, ts),
            Ok(Msg::SetAfk(on)) => engine.set_afk_enabled(on, now_ts()),
            Ok(Msg::Run(job)) => {
                if catch_unwind(AssertUnwindSafe(|| job(&mut engine))).is_err() {
                    log::error!("a maintenance job panicked; the collector keeps running");
                }
                // The job may have taken a while; do not try to catch up on missed polls.
                next = Instant::now() + poll;
            }
            Ok(Msg::Shutdown(done)) => {
                engine.shutdown(now_ts());
                if let Some(done) = done {
                    let _ = done.send(());
                }
                return;
            }
            Err(RecvTimeoutError::Disconnected) => {
                engine.shutdown(now_ts());
                return;
            }
            Err(RecvTimeoutError::Timeout) => {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    let now = now_ts();
                    let active = if engine.system_active() { platform.active_app() } else { None };
                    let idle = if engine.afk_enabled() && engine.system_active() {
                        platform.idle_seconds()
                    } else {
                        None
                    };
                    engine.tick(now, active, idle, &mut |a| platform.display_name(a));
                }));
                if result.is_err() {
                    log::error!("tick panicked; the collector keeps running");
                }
                next += poll;
                if next < Instant::now() {
                    next = Instant::now() + poll;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeutil::Zone;
    use chrono::FixedOffset;

    const T0: i64 = 1_710_064_800; // 2024-03-10 10:00:00 UTC

    fn zone() -> Zone {
        Zone::fixed(FixedOffset::east_opt(0).unwrap())
    }

    fn app(name: &str) -> Option<ActiveApp> {
        Some(ActiveApp { app: name.to_string(), path: None })
    }

    /// Drives an `Engine` with a simulated clock.
    struct Sim {
        e: Engine,
        t: i64,
    }

    impl Sim {
        fn new(start: i64) -> Sim {
            Sim { e: Engine::new(Db::open_in_memory(zone()).unwrap(), start, Live::default()), t: start }
        }
        fn tick_with(&mut self, a: Option<ActiveApp>, idle: Option<u64>) {
            self.e.tick(self.t, a, idle, &mut |_| Some("Name".to_string()));
        }
        /// One tick per poll interval for `secs` seconds, starting at the current time.
        fn run(&mut self, name: &str, secs: i64) {
            for _ in 0..secs / POLL_SECS {
                self.tick_with(app(name), None);
                self.t += POLL_SECS;
            }
        }
        fn check_rollup(&self) {
            assert_eq!(self.e.db().rollup(), self.e.db().rollup_from_sessions(), "rollup must match sessions");
        }
    }

    fn total(sim: &Sim) -> i64 {
        sim.e.db().sessions().iter().map(|(s, e, _)| e - s).sum()
    }

    #[test]
    fn same_app_merges_into_one_session() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 60);
        s.e.shutdown(s.t);
        // ticks at T0..T0+55; the last tick extended the session to T0+55, shutdown adds one interval
        assert_eq!(s.e.db().sessions(), vec![(T0, T0 + 60, "a.exe".to_string())]);
        s.check_rollup();
    }

    #[test]
    fn switching_apps_creates_sessions_back_to_back() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 30);
        s.run("b.exe", 30);
        s.e.shutdown(s.t);
        assert_eq!(
            s.e.db().sessions(),
            vec![(T0, T0 + 30, "a.exe".to_string()), (T0 + 30, T0 + 60, "b.exe".to_string())]
        );
        s.check_rollup();
    }

    #[test]
    fn app_info_gets_display_name_and_default_category() {
        let mut s = Sim::new(T0);
        s.run("chrome.exe", 10);
        let (name, cat, excluded) = s.e.db().app_info("chrome.exe").unwrap();
        assert_eq!((name.as_deref(), cat.as_str(), excluded), (Some("Name"), "Browser", false));
    }

    #[test]
    fn user_category_survives_later_sessions() {
        let mut s = Sim::new(T0);
        s.run("chrome.exe", 10);
        s.e.db().set_category("chrome.exe", "Work");
        s.run("b.exe", 10);
        s.e.known_apps.clear(); // force the app to be re-registered
        s.run("chrome.exe", 10);
        assert_eq!(s.e.db().app_info("chrome.exe").unwrap().1, "Work");
    }

    #[test]
    fn midnight_crossing_session_is_split_in_totals() {
        let mut s = Sim::new(1_710_113_400 - 300); // 23:25 UTC
        s.run("a.exe", 3600); // runs until 00:25 next day
        s.e.shutdown(s.t);
        assert_eq!(s.e.db().sessions().len(), 1);
        let r = s.e.db().rollup();
        assert_eq!(r, vec![
            ("2024-03-10".into(), "a.exe".into(), 2100),
            ("2024-03-11".into(), "a.exe".into(), 1500),
        ]);
        s.check_rollup();
    }

    #[test]
    fn long_gap_between_ticks_is_not_counted() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 60); // last tick at T0+55
        s.t += 3600; // machine slept without any notification
        s.run("a.exe", 30);
        s.e.shutdown(s.t);
        let sessions = s.e.db().sessions();
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0], (T0, T0 + 55, "a.exe".to_string()));
        assert_eq!(total(&s), 55 + 30); // the hour in between is not counted
        s.check_rollup();
    }

    fn assert_no_overlap_and_positive(s: &Sim) {
        let sessions = s.e.db().sessions();
        for x in &sessions {
            assert!(x.1 > x.0, "session must have a positive length: {x:?}");
        }
        for w in sessions.windows(2) {
            assert!(w[1].0 >= w[0].1, "sessions must not overlap: {w:?}");
        }
    }

    #[test]
    fn clock_set_back_a_little_waits_until_it_passes_the_recorded_time() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 60); // last tick at T0+55
        s.t = T0 + 40; // the clock is pulled back by 15 seconds
        s.run("a.exe", 60); // ticks at T0+40 .. T0+95
        s.e.shutdown(s.t);
        assert_eq!(
            s.e.db().sessions(),
            vec![(T0, T0 + 55, "a.exe".to_string()), (T0 + 55, T0 + 100, "a.exe".to_string())]
        );
        assert_no_overlap_and_positive(&s);
        s.check_rollup();
    }

    #[test]
    fn clock_set_back_a_lot_resumes_counting_at_once() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 60); // last tick at T0+55
        s.t = T0 + 60 - 2 * 3600; // two hours back
        let resume = s.t;
        s.run("b.exe", 30);
        s.e.shutdown(s.t);
        let sessions = s.e.db().sessions();
        assert_eq!(sessions.len(), 2);
        assert!(sessions.contains(&(T0, T0 + 55, "a.exe".to_string())), "the earlier session is kept as it was");
        assert!(sessions.contains(&(resume, resume + 30, "b.exe".to_string())), "counting does not stop for two hours");
        for x in &sessions {
            assert!(x.1 > x.0);
        }
        s.check_rollup();
    }

    #[test]
    fn clock_behind_the_stored_data_at_startup_does_not_overlap() {
        let mut db = Db::open_in_memory(zone()).unwrap();
        let mut old = OpenSession::new("a.exe", T0);
        old.end_ts = T0 + 100;
        db.persist_session(&mut old).unwrap();
        // the app starts again with a clock 60 seconds behind the end of that session
        let mut s = Sim { e: Engine::new(db, T0 + 40, Live::default()), t: T0 + 40 };
        s.run("b.exe", 120); // ticks at T0+40 .. T0+155
        s.e.shutdown(s.t);
        assert_eq!(s.e.db().sessions()[1], (T0 + 100, T0 + 160, "b.exe".to_string()));
        assert_no_overlap_and_positive(&s);
        s.check_rollup();
    }

    #[test]
    fn shutdown_message_writes_data_and_reports_back() {
        let (tx, rx) = std::sync::mpsc::channel();
        let engine = Engine::new(Db::open_in_memory(zone()).unwrap(), T0, Live::default());
        struct NoPlatform;
        impl Platform for NoPlatform {
            fn active_app(&mut self) -> Option<ActiveApp> {
                None
            }
            fn idle_seconds(&mut self) -> Option<u64> {
                None
            }
            fn display_name(&mut self, _: &ActiveApp) -> Option<String> {
                None
            }
        }
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        tx.send(Msg::Shutdown(Some(done_tx))).unwrap();
        run(engine, NoPlatform, rx); // returns after the shutdown message
        assert!(done_rx.try_recv().is_ok(), "the sender is told the data is written");
    }

    #[test]
    fn lock_stops_counting_and_unlock_resumes() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 60);
        s.e.on_sys_event(SysEvent::Lock, s.t - 2); // locked 3s after the last tick at T0+55
        for _ in 0..12 {
            s.tick_with(app("a.exe"), None);
            s.t += POLL_SECS;
        }
        s.e.on_sys_event(SysEvent::Unlock, s.t);
        s.run("a.exe", 30);
        s.e.shutdown(s.t);
        let sessions = s.e.db().sessions();
        assert_eq!(sessions[0], (T0, T0 + 58, "a.exe".to_string()));
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[1].0, T0 + 120); // first tick after unlock
        let kinds: Vec<_> = s.e.db().events().into_iter().map(|e| e.1).collect();
        assert_eq!(kinds, ["tracker_start", "lock", "unlock", "tracker_stop"]);
        s.check_rollup();
    }

    #[test]
    fn sleep_and_wake_events_stop_counting() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 30);
        s.e.on_sys_event(SysEvent::Sleep, s.t);
        s.t += 4 * 3600;
        s.e.on_sys_event(SysEvent::Wake, s.t);
        s.run("a.exe", 30);
        s.e.shutdown(s.t);
        assert_eq!(total(&s), 30 + 30);
        let kinds: Vec<_> = s.e.db().events().into_iter().map(|e| e.1).collect();
        assert_eq!(kinds, ["tracker_start", "sleep", "wake", "tracker_stop"]);
        s.check_rollup();
    }

    #[test]
    fn display_off_and_lid_are_combined_and_deduplicated() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 30);
        s.e.on_sys_event(SysEvent::LidClosed, s.t);
        s.e.on_sys_event(SysEvent::DisplayOff, s.t); // display follows the lid: no second event
        s.run("a.exe", 30); // nothing counted: ticks are skipped while the display is off
        s.e.on_sys_event(SysEvent::LidOpened, s.t); // display still off
        assert!(!s.e.counting());
        s.e.on_sys_event(SysEvent::DisplayOn, s.t);
        assert!(s.e.counting());
        s.run("a.exe", 10);
        s.e.shutdown(s.t);
        let kinds: Vec<_> = s.e.db().events().into_iter().map(|e| e.1).collect();
        assert_eq!(kinds, ["tracker_start", "display_off", "display_on", "tracker_stop"]);
        assert_eq!(total(&s), 30 + 10);
        s.check_rollup();
    }

    #[test]
    fn afk_on_stops_counting_after_three_minutes_of_no_input() {
        let mut s = Sim::new(T0);
        s.e.set_afk_enabled(true, s.t);
        // user stops touching the machine right at T0; idle grows with the clock
        for i in 0..60 {
            s.tick_with(app("a.exe"), Some((i * POLL_SECS) as u64));
            s.t += POLL_SECS;
        }
        // user comes back at T0+300 (idle resets)
        s.tick_with(app("a.exe"), Some(2));
        s.t += POLL_SECS;
        s.tick_with(app("a.exe"), Some(0));
        s.e.shutdown(s.t);
        let sessions = s.e.db().sessions();
        assert_eq!(sessions[0], (T0, T0 + 180, "a.exe".to_string())); // counted up to the 3 minute mark
        assert_eq!(sessions.len(), 2);
        let kinds: Vec<_> = s.e.db().events().into_iter().map(|e| e.1).collect();
        assert_eq!(kinds, ["tracker_start", "idle_start", "idle_end", "tracker_stop"]);
        s.check_rollup();
    }

    #[test]
    fn afk_off_keeps_counting_while_idle() {
        let mut s = Sim::new(T0);
        for i in 0..60 {
            s.tick_with(app("a.exe"), Some((i * POLL_SECS) as u64)); // idle is ignored
            s.t += POLL_SECS;
        }
        s.e.shutdown(s.t);
        assert_eq!(s.e.db().sessions(), vec![(T0, T0 + 300, "a.exe".to_string())]);
        let kinds: Vec<_> = s.e.db().events().into_iter().map(|e| e.1).collect();
        assert_eq!(kinds, ["tracker_start", "tracker_stop"]);
    }

    #[test]
    fn disabling_afk_while_away_resumes_counting() {
        let mut s = Sim::new(T0);
        s.e.set_afk_enabled(true, s.t);
        s.tick_with(app("a.exe"), Some(0));
        s.t += POLL_SECS;
        s.tick_with(app("a.exe"), Some(400));
        assert!(!s.e.counting());
        s.e.set_afk_enabled(false, s.t);
        assert!(s.e.counting());
        s.t += POLL_SECS;
        s.tick_with(app("a.exe"), None);
        let kinds: Vec<_> = s.e.db().events().into_iter().map(|e| e.1).collect();
        assert_eq!(kinds, ["tracker_start", "idle_start", "idle_end"]);
    }

    #[test]
    fn open_session_is_written_after_sixty_seconds_and_not_before() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 55); // ticks T0..T0+50
        assert!(s.e.db().sessions().is_empty(), "nothing is written before the flush interval");
        s.tick_with(app("a.exe"), None); // tick at T0+55
        s.t += POLL_SECS;
        s.tick_with(app("a.exe"), None); // tick at T0+60: flush
        assert_eq!(s.e.db().sessions(), vec![(T0, T0 + 60, "a.exe".to_string())]);
        s.check_rollup();
        // later flushes extend the same row instead of adding rows
        s.t += POLL_SECS;
        s.run("a.exe", 60);
        assert_eq!(s.e.db().sessions().len(), 1);
        s.check_rollup();
    }

    #[test]
    fn shutdown_writes_the_open_session() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 20);
        assert!(s.e.db().sessions().is_empty());
        s.e.shutdown(s.t);
        assert_eq!(s.e.db().sessions().len(), 1);
        assert_eq!(s.e.db().events().last().unwrap().1, "tracker_stop");
    }

    #[test]
    fn data_survives_reopening_the_database() {
        let path = std::env::temp_dir().join(format!("thamrai-test-{}-{}.db", std::process::id(), T0));
        let _ = std::fs::remove_file(&path);
        {
            let mut e = Engine::new(Db::open(&path, zone()).unwrap(), T0, Live::default());
            for i in 0..6 {
                e.tick(T0 + i * POLL_SECS, app("a.exe"), None, &mut |_| None);
            }
            e.shutdown(T0 + 30);
        }
        let db = Db::open(&path, zone()).unwrap();
        assert_eq!(db.sessions(), vec![(T0, T0 + 30, "a.exe".to_string())]);
        assert_eq!(db.rollup(), db.rollup_from_sessions());
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
    }

    #[test]
    fn excluded_app_gets_no_sessions_and_ends_the_previous_one() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 20);
        s.e.db().upsert_app_info("secret.exe", None, "Other").unwrap();
        s.e.db().set_excluded("secret.exe", true);
        s.run("secret.exe", 30);
        s.run("a.exe", 20);
        s.e.shutdown(s.t);
        let sessions = s.e.db().sessions();
        assert!(sessions.iter().all(|x| x.2 != "secret.exe"));
        assert_eq!(sessions[0], (T0, T0 + 20, "a.exe".to_string()));
        assert_eq!(sessions.len(), 2);
        s.check_rollup();
    }

    #[test]
    fn unreadable_window_skips_the_tick_without_error() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 20);
        s.tick_with(None, None);
        s.t += POLL_SECS;
        s.run("a.exe", 20);
        s.e.shutdown(s.t);
        assert_eq!(s.e.db().sessions().len(), 1);
        s.check_rollup();
    }

    #[test]
    fn rollup_always_matches_sessions_in_a_messy_day() {
        let mut s = Sim::new(1_710_113_400 - 1000);
        s.run("a.exe", 600);
        s.run("b.exe", 400);
        s.e.on_sys_event(SysEvent::Lock, s.t);
        s.t += 900;
        s.e.on_sys_event(SysEvent::Unlock, s.t);
        s.run("a.exe", 300);
        s.t += 7200;
        s.run("c.exe", 200);
        s.e.on_sys_event(SysEvent::Sleep, s.t);
        s.t += 600;
        s.e.on_sys_event(SysEvent::Wake, s.t);
        s.run("a.exe", 120);
        s.e.shutdown(s.t);
        s.check_rollup();
        let _ = s.e.db_mut();
    }

    #[test]
    fn deleting_the_current_month_keeps_recording_and_stays_consistent() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 120);
        s.run("b.exe", 120);
        assert!(!s.e.db().sessions().is_empty());
        let removed = s.e.delete_period(2024, Some(3), s.t).unwrap();
        assert!(removed > 0);
        assert!(s.e.db().sessions().is_empty() && s.e.db().rollup().is_empty());
        let resume = s.t;
        s.run("b.exe", 60);
        s.e.shutdown(s.t);
        let sessions = s.e.db().sessions();
        assert_eq!(sessions.len(), 1, "only time after the deletion is kept");
        assert_eq!(sessions[0], (resume, resume + 60, "b.exe".to_string()));
        s.check_rollup();
    }

    #[test]
    fn deleting_an_old_period_does_not_disturb_the_open_session() {
        let mut s = Sim::new(T0);
        // data from February, then a session running now in March
        s.e.db_mut().conn().execute("INSERT INTO sessions(start_ts,end_ts,app) VALUES(1707000000,1707003600,'old.exe')", []).unwrap();
        s.e.db_mut().conn().execute("INSERT INTO daily_app_totals VALUES('2024-02-03','old.exe',3600)", []).unwrap();
        s.run("a.exe", 90);
        s.e.delete_period(2024, Some(2), s.t).unwrap();
        s.run("a.exe", 60);
        s.e.shutdown(s.t);
        let sessions = s.e.db().sessions();
        assert!(sessions.iter().all(|x| x.2 == "a.exe"));
        assert_eq!(sessions.iter().map(|x| x.1 - x.0).sum::<i64>(), 150);
        s.check_rollup();
    }

    #[test]
    fn delete_all_then_keep_recording() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 120);
        s.e.delete_all(s.t).unwrap();
        assert!(s.e.db().sessions().is_empty());
        s.run("a.exe", 30);
        s.e.shutdown(s.t);
        assert_eq!(s.e.db().sessions().iter().map(|x| x.1 - x.0).sum::<i64>(), 30);
        s.check_rollup();
    }

    #[test]
    fn tracked_time_never_exceeds_elapsed_time() {
        let mut s = Sim::new(T0);
        s.run("a.exe", 600);
        s.run("b.exe", 600);
        s.e.shutdown(s.t);
        assert!(total(&s) <= s.t - T0);
    }
}
