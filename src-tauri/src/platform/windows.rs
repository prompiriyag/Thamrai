//! Windows implementation: active window, idle time, display names, and the hidden window that
//! receives lock, sleep, display and lid notifications from the OS.

use super::{ActiveApp, Platform};
use crate::collector::{Msg, SysEvent};
use crate::timeutil::now_ts;
use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use windows::core::{w, BOOL, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumChildWindows, GetClassNameW, GetForegroundWindow,
    GetMessageW, GetWindowThreadProcessId, RegisterClassW, TranslateMessage, DEVICE_NOTIFY_WINDOW_HANDLE, MSG,
    WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
};

const WM_QUERYENDSESSION: u32 = 0x0011;
const WM_ENDSESSION: u32 = 0x0016;
const WM_POWERBROADCAST: u32 = 0x0218;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;

/// How long Windows shutting down may wait for the open session to be written. Well under the
/// few seconds after which Windows would say the app is preventing shutdown.
const SHUTDOWN_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Window classes of the empty desktop and the taskbar. They belong to explorer.exe, but being
/// there is not using a program, so such a tick is skipped like an unreadable window.
const SHELL_CLASSES: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];
const PBT_APMSUSPEND: u32 = 0x0004;
const PBT_APMRESUMESUSPEND: u32 = 0x0007;
const PBT_APMRESUMEAUTOMATIC: u32 = 0x0012;
const PBT_POWERSETTINGCHANGE: u32 = 0x8013;
const WTS_SESSION_LOCK: u32 = 7;
const WTS_SESSION_UNLOCK: u32 = 8;

const GUID_CONSOLE_DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
const GUID_LIDSWITCH_STATE_CHANGE: GUID = GUID::from_u128(0xba3e0f4d_b817_4094_a2d1_d56379e6a0f3);

/// Arguments for the WebView2 browser that draws the window. Thamrai's page is local and never uses
/// the network, so the webview's own background traffic is switched off: Edge component updates,
/// background networking, reliability reports, pings and proxy auto-detection. The first part keeps
/// the features Tauri turns off by default, which setting this replaces.
pub const WEBVIEW_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --disable-background-networking --disable-component-update --disable-domain-reliability \
    --no-pings --no-proxy-server";

pub struct WindowsPlatform;

impl WindowsPlatform {
    pub fn new() -> Self {
        WindowsPlatform
    }
}

impl Platform for WindowsPlatform {
    fn active_app(&mut self) -> Option<ActiveApp> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() || is_shell_window(hwnd) {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            let mut path = exe_path(pid)?;
            // Store apps are drawn inside ApplicationFrameHost; the real program is a child window.
            if file_name_lower(&path).as_deref() == Some("applicationframehost.exe") {
                if let Some(real) = uwp_child_pid(hwnd, pid).and_then(exe_path) {
                    path = real;
                }
            }
            let app = file_name_lower(&path)?;
            Some(ActiveApp { app, path: Some(path) })
        }
    }

    fn idle_seconds(&mut self) -> Option<u64> {
        unsafe {
            let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            if !GetLastInputInfo(&mut info).as_bool() {
                return None;
            }
            // Both values are 32-bit millisecond tick counts that wrap together.
            Some(GetTickCount().wrapping_sub(info.dwTime) as u64 / 1000)
        }
    }

    fn display_name(&mut self, app: &ActiveApp) -> Option<String> {
        let path = app.path.as_ref()?;
        file_description(path).or_else(|| {
            path.file_stem().map(|s| s.to_string_lossy().into_owned())
        })
    }
}

/// True for the empty desktop and the taskbar.
fn is_shell_window(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return false;
    }
    let class = String::from_utf16_lossy(&buf[..len as usize]);
    SHELL_CLASSES.contains(&class.as_str())
}

fn file_name_lower(path: &Path) -> Option<String> {
    path.file_name().map(|n| n.to_string_lossy().to_lowercase())
}

fn exe_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let result = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(handle);
        result.ok()?;
        Some(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
    }
}

struct ChildSearch {
    host_pid: u32,
    found: u32,
}

unsafe extern "system" fn child_callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let search = &mut *(lparam.0 as *mut ChildSearch);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != 0 && pid != search.host_pid {
        search.found = pid;
        return BOOL(0); // stop
    }
    BOOL(1)
}

unsafe fn uwp_child_pid(hwnd: HWND, host_pid: u32) -> Option<u32> {
    let mut search = ChildSearch { host_pid, found: 0 };
    let _ = EnumChildWindows(Some(hwnd), Some(child_callback), LPARAM(&mut search as *mut _ as isize));
    (search.found != 0).then_some(search.found)
}

/// Reads FileDescription from the executable's version resource (e.g. "Microsoft Edge").
fn file_description(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(wide.as_ptr()), None, size, data.as_mut_ptr() as *mut c_void).ok()?;

        // Language/codepage pairs the resource is available in; fall back to common English ones.
        let mut langs: Vec<String> = Vec::new();
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if VerQueryValueW(data.as_ptr() as *const c_void, w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len).as_bool()
            && len >= 4
            && !ptr.is_null()
        {
            let pairs = std::slice::from_raw_parts(ptr as *const u16, (len / 2) as usize);
            for pair in pairs.as_chunks::<2>().0 {
                langs.push(format!("{:04x}{:04x}", pair[0], pair[1]));
            }
        }
        langs.push("040904b0".into());
        langs.push("040904e4".into());

        for lang in langs {
            let query: Vec<u16> =
                format!("\\StringFileInfo\\{lang}\\FileDescription").encode_utf16().chain(std::iter::once(0)).collect();
            let mut ptr: *mut c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if VerQueryValueW(data.as_ptr() as *const c_void, PCWSTR(query.as_ptr()), &mut ptr, &mut len).as_bool()
                && len > 1
                && !ptr.is_null()
            {
                let chars = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let text = String::from_utf16_lossy(chars);
                let text = text.trim_end_matches('\0').trim();
                if !text.is_empty() {
                    return Some(text.to_string());
                }
            }
        }
        None
    }
}

// ---- system event listener ----------------------------------------------------------------

static SENDER: OnceLock<Sender<Msg>> = OnceLock::new();

fn send(ev: SysEvent) {
    if let Some(tx) = SENDER.get() {
        let _ = tx.send(Msg::Sys(ev, now_ts()));
    }
}

/// Windows is signing out, restarting or shutting down: write the open session and record that
/// the tracker stopped before the process is ended, waiting no longer than `SHUTDOWN_WAIT`.
fn write_before_session_end() {
    let Some(tx) = SENDER.get() else { return };
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    if tx.send(Msg::Shutdown(Some(done_tx))).is_err() {
        return; // the collector has already stopped
    }
    if done_rx.recv_timeout(SHUTDOWN_WAIT).is_err() {
        log::warn!("the session could not be written before Windows ended the session");
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Never hold up shutdown; the data is written when it actually happens.
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            // wparam is nonzero when the session really ends (zero: shutdown was cancelled).
            if wparam.0 != 0 {
                write_before_session_end();
            }
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            match wparam.0 as u32 {
                WTS_SESSION_LOCK => send(SysEvent::Lock),
                WTS_SESSION_UNLOCK => send(SysEvent::Unlock),
                _ => {}
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            match wparam.0 as u32 {
                PBT_APMSUSPEND => send(SysEvent::Sleep),
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => send(SysEvent::Wake),
                PBT_POWERSETTINGCHANGE if lparam.0 != 0 => {
                    let setting = &*(lparam.0 as *const POWERBROADCAST_SETTING);
                    if setting.DataLength >= 4 {
                        let value = std::ptr::read_unaligned(setting.Data.as_ptr() as *const u32);
                        if setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                            // 0 = off, 1 = on, 2 = dimmed (still in use)
                            send(if value == 0 { SysEvent::DisplayOff } else { SysEvent::DisplayOn });
                        } else if setting.PowerSetting == GUID_LIDSWITCH_STATE_CHANGE {
                            // 0 = closed, 1 = open
                            send(if value == 0 { SysEvent::LidClosed } else { SysEvent::LidOpened });
                        }
                    }
                }
                _ => {}
            }
            LRESULT(1) // TRUE: message handled
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Starts a thread owning a hidden window that turns OS notifications into `Msg::Sys` messages.
/// It sleeps inside `GetMessageW`, so it costs nothing while no event arrives.
pub fn spawn_system_event_listener(tx: Sender<Msg>) -> std::io::Result<std::thread::JoinHandle<()>> {
    let _ = SENDER.set(tx);
    std::thread::Builder::new().name("system-events".into()).spawn(|| unsafe {
        if let Err(e) = listener_main() {
            log::error!("system event listener stopped: {e}");
        }
    })
}

unsafe fn listener_main() -> windows::core::Result<()> {
    let hinstance = GetModuleHandleW(None)?;
    let class = w!("thamrai_system_events");
    let wc = WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: hinstance.into(), lpszClassName: class, ..Default::default() };
    RegisterClassW(&wc);
    // A hidden top-level window (not message-only) so it also receives broadcast power messages.
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        w!("thamrai"),
        WINDOW_STYLE(0),
        0,
        0,
        0,
        0,
        None,
        None,
        Some(hinstance.into()),
        None,
    )?;

    if let Err(e) = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) {
        log::error!("lock/unlock notifications unavailable: {e}");
    }
    for guid in [GUID_CONSOLE_DISPLAY_STATE, GUID_LIDSWITCH_STATE_CHANGE] {
        if let Err(e) = RegisterPowerSettingNotification(HANDLE(hwnd.0), &guid, DEVICE_NOTIFY_WINDOW_HANDLE) {
            log::error!("power setting notification unavailable: {e}");
        }
    }

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    Ok(())
}
