//! The UI window is created when the user opens it and destroyed when they close it,
//! which frees the webview's memory while the collector keeps running.

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const MAIN: &str = "main";

/// Opens the window, or brings the existing one to the front.
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let builder = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("Thamrai")
        .inner_size(1040.0, 720.0)
        .min_inner_size(560.0, 440.0)
        .center()
        // Opens maximized; the size above is what the restore button returns to.
        .maximized(true)
        // Dark from the first frame, so there is no white flash before the page loads.
        .background_color(tauri::window::Color(19, 19, 18, 255));
    // Keep the webview from reaching the network on its own (see platform::WEBVIEW_ARGS).
    #[cfg(windows)]
    let builder = builder.additional_browser_args(crate::platform::WEBVIEW_ARGS);
    let built = builder.build();
    match built {
        Ok(w) => {
            let _ = w.set_focus();
        }
        Err(e) => log::error!("could not open the window: {e}"),
    }
}
