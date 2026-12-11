//! Tray icon: left click opens the window, the menu has Open and Quit, and the tooltip shows
//! today's total, refreshed every minute.

use crate::timeutil::{fmt_duration, now_ts};
use crate::{query, window, AppState};
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

const TRAY_ID: &str = "main";

fn tooltip(app: &AppHandle) -> String {
    let state = app.state::<AppState>();
    let total = state
        .open_db()
        .and_then(|db| {
            let today = db.zone().date_of(now_ts());
            query::day_total(&db, today, &state.live_snapshot()).map_err(|e| e.to_string())
        })
        .unwrap_or_else(|e| {
            log::error!("tooltip total unavailable: {e}");
            0
        });
    let text = format!("Today: {}", fmt_duration(total));
    log::debug!("tray tooltip: {text}");
    text
}

pub fn setup(app: &AppHandle) -> tauri::Result<TrayIcon> {
    // "Open" must stay first: on Linux a left click may open the menu instead of the window.
    let open = MenuItem::with_id(app, "open", "Open", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let icon = Image::from_bytes(include_bytes!("../icons/64x64.png"))?;

    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(tooltip(app))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => window::show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                window::show_main(tray.app_handle());
            }
        })
        .build(app)?;

    let handle = app.clone();
    let spawned = std::thread::Builder::new().name("tray-tooltip".into()).spawn(move || loop {
        std::thread::sleep(Duration::from_secs(60));
        if let Some(tray) = handle.tray_by_id(TRAY_ID) {
            let _ = tray.set_tooltip(Some(tooltip(&handle)));
        }
    });
    if let Err(e) = spawned {
        log::error!("tooltip updater did not start: {e}");
    }
    Ok(tray)
}
