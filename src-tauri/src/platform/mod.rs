//! Everything that touches the operating system lives under this module.

use std::path::PathBuf;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{spawn_system_event_listener, WindowsPlatform as NativePlatform, WEBVIEW_ARGS};

/// The program that currently has focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveApp {
    /// Executable name as stored in the database (lowercase on Windows).
    pub app: String,
    /// Full path to the executable, used only to look up a display name.
    pub path: Option<PathBuf>,
}

/// What the collector needs from the OS when it polls. Lock, sleep and display state are
/// not polled; they arrive as `SysEvent`s from the system event listener.
pub trait Platform: Send + 'static {
    fn active_app(&mut self) -> Option<ActiveApp>;
    /// Seconds since the last mouse or keyboard input.
    fn idle_seconds(&mut self) -> Option<u64>;
    fn display_name(&mut self, app: &ActiveApp) -> Option<String>;
}
