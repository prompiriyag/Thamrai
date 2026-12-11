mod apps;
mod categories;
mod collector;
mod db;
mod insights;
mod logging;
mod maintenance;
mod platform;
mod query;
mod timeutil;
mod tray;
mod window;

use collector::{Engine, Live, Msg};
use db::{Db, OpenSession};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Duration;
use tauri::{AppHandle, Manager, RunEvent, State};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_opener::OpenerExt;
use timeutil::{now_ts, Zone, MAX_DAY_START_HOUR};

/// Passed on the command line by the autostart entry so a login start stays in the tray.
const AUTOSTART_ARG: &str = "--autostart";

/// Shared state: where the database is, the collector thread, and the session it is tracking.
pub struct AppState {
    db_path: PathBuf,
    pub live: Live,
    tx: Mutex<Option<Sender<Msg>>>,
    /// The hour a day starts at, as saved in the database. Reads use it to split days.
    day_start_hour: AtomicU32,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// A message for the user about something that happened at startup (a damaged database).
    notice: Mutex<Option<String>>,
}

impl AppState {
    /// A fresh connection for one read. The collector keeps its own connection open.
    pub fn open_db(&self) -> Result<Db, String> {
        let zone = Zone::local(self.day_start_hour.load(Ordering::Relaxed));
        Db::open_existing(&self.db_path, zone).map_err(|e| e.to_string())
    }

    pub fn live_snapshot(&self) -> Option<OpenSession> {
        self.live.lock().ok().and_then(|g| g.clone())
    }

    fn sender(&self) -> Result<Sender<Msg>, String> {
        self.tx.lock().ok().and_then(|g| g.clone()).ok_or_else(|| "the collector is not running".to_string())
    }

    fn send(&self, msg: Msg) {
        if let Ok(tx) = self.sender() {
            let _ = tx.send(msg);
        }
    }

    fn shutdown(&self) {
        self.send(Msg::Shutdown(None));
        if let Some(t) = self.thread.lock().ok().and_then(|mut g| g.take()) {
            let _ = t.join();
        }
    }
}

/// Runs `job` on the collector thread and waits for its result, so deleting data can never
/// overlap with the collector's own writes.
async fn run_in_collector<T: Send + 'static>(
    state: &AppState,
    job: impl FnOnce(&mut Engine) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let tx = state.sender()?;
    tauri::async_runtime::spawn_blocking(move || {
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        tx.send(Msg::Run(Box::new(move |engine| {
            let _ = reply_tx.send(job(engine));
        })))
        .map_err(|_| "the collector is not running".to_string())?;
        reply_rx.recv_timeout(Duration::from_secs(300)).map_err(|_| "the operation timed out".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---- reading ------------------------------------------------------------------------------

#[tauri::command]
async fn get_day(state: State<'_, AppState>, date: String) -> Result<query::DayData, String> {
    let db = state.open_db()?;
    query::get_day(&db, &date, now_ts(), &state.live_snapshot())
}

#[tauri::command]
async fn get_range(state: State<'_, AppState>, start_date: String, end_date: String) -> Result<query::RangeData, String> {
    let db = state.open_db()?;
    query::get_range(&db, &start_date, &end_date, now_ts(), &state.live_snapshot())
}

#[tauri::command]
async fn get_year(state: State<'_, AppState>, year: i32) -> Result<insights::YearData, String> {
    let db = state.open_db()?;
    insights::get_year(&db, year, now_ts(), &state.live_snapshot())
}

#[tauri::command]
async fn get_year_review(state: State<'_, AppState>, year: i32) -> Result<insights::YearReview, String> {
    let db = state.open_db()?;
    insights::get_year_review(&db, year, now_ts(), &state.live_snapshot())
}

#[tauri::command]
async fn get_patterns(state: State<'_, AppState>, range: String) -> Result<insights::Patterns, String> {
    let db = state.open_db()?;
    insights::get_patterns(&db, &range, now_ts(), &state.live_snapshot())
}

#[tauri::command]
async fn list_apps(state: State<'_, AppState>) -> Result<Vec<apps::AppRow>, String> {
    let db = state.open_db()?;
    apps::list_apps(&db, &state.live_snapshot())
}

#[tauri::command]
async fn get_app_detail(state: State<'_, AppState>, app: String) -> Result<apps::AppDetail, String> {
    let db = state.open_db()?;
    apps::get_app_detail(&db, &app, now_ts(), &state.live_snapshot())
}

#[tauri::command]
async fn get_data_inventory(state: State<'_, AppState>) -> Result<apps::Inventory, String> {
    let db = state.open_db()?;
    apps::get_data_inventory(&db, &state.db_path, &state.live_snapshot())
}

// ---- settings -----------------------------------------------------------------------------

#[derive(Serialize)]
struct Settings {
    afk_enabled: bool,
    autostart: bool,
    /// The hour a day starts at, 0 (midnight) to 11.
    day_start_hour: u32,
    /// Something the user should be told about, such as a damaged database that was replaced.
    notice: Option<String>,
}

#[tauri::command]
async fn get_settings(app: AppHandle, state: State<'_, AppState>) -> Result<Settings, String> {
    let db = state.open_db()?;
    let afk_enabled = db.get_setting("afk_enabled").map_err(|e| e.to_string())?.as_deref() == Some("1");
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    let notice = state.notice.lock().ok().and_then(|g| g.clone());
    let day_start_hour = state.day_start_hour.load(Ordering::Relaxed);
    Ok(Settings { afk_enabled, autostart, day_start_hour, notice })
}

#[tauri::command]
fn dismiss_notice(state: State<AppState>) {
    if let Ok(mut g) = state.notice.lock() {
        *g = None;
    }
}

#[tauri::command]
async fn set_afk_enabled(enabled: bool, state: State<'_, AppState>) -> Result<(), String> {
    // Saved here as well so a settings read right afterwards already sees it.
    state.open_db()?.set_setting("afk_enabled", if enabled { "1" } else { "0" }).map_err(|e| e.to_string())?;
    state.send(Msg::SetAfk(enabled));
    Ok(())
}

#[tauri::command]
async fn set_autostart(enabled: bool, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    apply_autostart(&app, enabled)?;
    let db = state.open_db()?;
    db.set_setting("autostart", if enabled { "1" } else { "0" }).map_err(|e| e.to_string())?;
    db.truncate_wal();
    Ok(())
}

/// Rebuilds the daily totals on the collector thread, so no write can land in between.
#[tauri::command]
async fn set_day_start_hour(hour: u32, state: State<'_, AppState>) -> Result<(), String> {
    if hour > MAX_DAY_START_HOUR {
        return Err(format!("the day can start at {MAX_DAY_START_HOUR}:00 at the latest"));
    }
    run_in_collector(&state, move |engine| engine.set_day_start_hour(hour, now_ts())).await?;
    state.day_start_hour.store(hour, Ordering::Relaxed);
    Ok(())
}

fn apply_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    let result = if enabled { manager.enable() } else { manager.disable() };
    result.map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_app(app: String, category: String, excluded: bool, state: State<'_, AppState>) -> Result<(), String> {
    let db = state.open_db()?;
    apps::update_app(&db, &app, &category, excluded)
}

// ---- data management ----------------------------------------------------------------------

#[tauri::command]
async fn delete_period(year: i32, month: Option<u32>, state: State<'_, AppState>) -> Result<i64, String> {
    run_in_collector(&state, move |engine| engine.delete_period(year, month, now_ts())).await
}

#[tauri::command]
async fn delete_all_data(state: State<'_, AppState>) -> Result<i64, String> {
    run_in_collector(&state, |engine| engine.delete_all(now_ts())).await
}

#[tauri::command]
fn get_data_location(state: State<AppState>) -> String {
    state.db_path.parent().map(|p| p.display().to_string()).unwrap_or_default()
}

#[tauri::command]
fn open_data_folder(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let dir = state.db_path.parent().ok_or("no data folder")?;
    app.opener().open_path(dir.display().to_string(), None::<&str>).map_err(|e| e.to_string())
}

// ---- startup ------------------------------------------------------------------------------

fn data_dir(app: &tauri::App) -> Result<PathBuf, Box<dyn std::error::Error>> {
    // Testing aid: keep a separate database, for example one filled with sample data.
    if let Ok(dir) = std::env::var("THAMRAI_DATA_DIR") {
        return Ok(PathBuf::from(dir));
    }
    Ok(app.path().app_local_data_dir()?)
}

fn start_collector(app: &tauri::App, state: &AppState) -> Result<(), Box<dyn std::error::Error>> {
    let (mut db, moved) = Db::open_or_recover(&state.db_path, Zone::local(0))?;
    let hour = db.saved_day_start_hour().unwrap_or_else(|e| {
        log::error!("could not read the day start, using midnight: {e}");
        0
    });
    db.set_zone(Zone::local(hour));
    state.day_start_hour.store(hour, Ordering::Relaxed);
    if let Some(broken) = moved {
        let name = broken.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Ok(mut n) = state.notice.lock() {
            *n = Some(format!(
                "The database could not be read, so a new one was started. The old file was kept as {name} in the data folder."
            ));
        }
    }
    let mut engine = Engine::new(db, now_ts(), state.live.clone());

    // Testing aid: THAMRAI_AFK=1 or =0 sets the AFK option at startup.
    match std::env::var("THAMRAI_AFK").as_deref() {
        Ok("1") => engine.set_afk_enabled(true, now_ts()),
        Ok("0") => engine.set_afk_enabled(false, now_ts()),
        _ => {}
    }
    log::info!("afk option is {}", if engine.afk_enabled() { "on" } else { "off" });

    // Testing aid: THAMRAI_AUTOSTART=1 or =0 turns launch at startup on or off.
    match std::env::var("THAMRAI_AUTOSTART").as_deref() {
        Ok("1") => log::info!("autostart on: {:?}", apply_autostart(app.handle(), true)),
        Ok("0") => log::info!("autostart off: {:?}", apply_autostart(app.handle(), false)),
        _ => {}
    }

    let (tx, rx) = std::sync::mpsc::channel();
    if let Err(e) = platform::spawn_system_event_listener(tx.clone()) {
        log::error!("could not start system event listener: {e}");
    }
    let thread = std::thread::Builder::new()
        .name("collector".into())
        .spawn(move || collector::run(engine, platform::NativePlatform::new(), rx))?;
    *state.tx.lock().unwrap() = Some(tx);
    *state.thread.lock().unwrap() = Some(thread);
    Ok(())
}

pub fn run() {
    logging::init();
    let app = tauri::Builder::default()
        // Must be first: a second launch brings the first one's window forward and exits.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !args.iter().any(|a| a == AUTOSTART_ARG) {
                window::show_main(app);
            }
        }))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![AUTOSTART_ARG])))
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_day,
            get_range,
            get_year,
            get_year_review,
            get_patterns,
            list_apps,
            get_app_detail,
            update_app,
            get_settings,
            dismiss_notice,
            set_afk_enabled,
            set_autostart,
            set_day_start_hour,
            get_data_inventory,
            delete_period,
            delete_all_data,
            get_data_location,
            open_data_folder,
        ])
        .setup(|app| {
            let dir = data_dir(app)?;
            std::fs::create_dir_all(&dir)?;
            logging::enable_file(&dir);
            let db_path = dir.join("data.db");
            log::info!("database {}", db_path.display());
            let state = AppState {
                db_path,
                live: Live::default(),
                tx: Mutex::new(None),
                day_start_hour: AtomicU32::new(0),
                thread: Mutex::new(None),
                notice: Mutex::new(None),
            };
            if let Err(e) = start_collector(app, &state) {
                log::error!("collector did not start: {e}");
                if let Ok(mut n) = state.notice.lock() {
                    *n = Some(format!("Tracking could not start: {e}"));
                }
            }
            app.manage(state);

            if let Err(e) = tray::setup(app.handle()) {
                log::error!("tray icon unavailable: {e}");
            }
            // A normal launch opens the window; a launch at login stays in the tray.
            if !std::env::args().any(|a| a == AUTOSTART_ARG) {
                window::show_main(app.handle());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building the application");

    app.run(|handle, event| match event {
        // Closing the last window must not quit: only the tray's Quit does (it passes an exit code).
        RunEvent::ExitRequested { api, code, .. } => {
            if code.is_none() {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            if let Some(state) = handle.try_state::<AppState>() {
                state.shutdown();
            }
        }
        _ => {}
    });
}
