use crate::types::{AppInfo, IntRect, SystemCommand};
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicIsize, AtomicU32, AtomicUsize, Ordering},
    Mutex, OnceLock,
};
use tauri::{AppHandle, PhysicalPosition, PhysicalSize};

pub static COMMAND_SENDER: OnceLock<Sender<SystemCommand>> = OnceLock::new();
pub static MAIN_APPBAR_REGISTERED: AtomicBool = AtomicBool::new(false);
pub static DOCK_APPBAR_REGISTERED: AtomicBool = AtomicBool::new(false);
pub static CURRENT_DOCK_OVERLAP: AtomicI32 = AtomicI32::new(-1);
pub static CURRENT_NOTCH_OVERLAP: AtomicI32 = AtomicI32::new(-1);
pub static NATIVE_TASKBAR_HIDDEN: AtomicBool = AtomicBool::new(false);
/// A scoped native tray operation temporarily exposes Explorer's UI to UIA.
pub static TRAY_INTERACTION_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Set first on every quit/restart path. While windows and webviews are torn
/// down, Tauri's window table is mutably borrowed; a window call arriving then
/// (from the mouse hook or a background loop) panics with "RefCell already
/// mutably borrowed", so those callers stand down once this is set.
pub static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

pub static DOCK_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
pub static NOTCH_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
pub static NOTCH_RECTS: std::sync::LazyLock<Mutex<HashMap<String, IntRect>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
pub static NOTCH_HOVERED_MAP: std::sync::LazyLock<Mutex<HashMap<String, bool>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
pub static NOTCH_VISIBLE_MAP: std::sync::LazyLock<Mutex<HashMap<String, bool>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
pub static DOCK_IS_HOVERED: AtomicBool = AtomicBool::new(false);
pub static NOTCH_IS_HOVERED: AtomicBool = AtomicBool::new(false);
/// Frontend-reported whether the notch is actually on screen. While false in
/// smart/peek mode the notch must stay click-through even over its footprint.
pub static NOTCH_IS_VISIBLE: AtomicBool = AtomicBool::new(true);
pub static MENU_IS_OPEN: AtomicBool = AtomicBool::new(false);
pub static DOCK_HWND: AtomicIsize = AtomicIsize::new(0);
pub static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
pub static NOTCH_HWNDS: Mutex<Vec<(String, isize)>> = Mutex::new(Vec::new());
pub static DOCK_HWNDS: Mutex<Vec<(String, isize)>> = Mutex::new(Vec::new());
pub static MENU_RECT: Mutex<Option<IntRect>> = Mutex::new(None);
pub static ICON_CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

pub static INSTALLED_APPS_CACHE: OnceLock<Mutex<Vec<AppInfo>>> = OnceLock::new();
pub static IS_SCANNING: AtomicBool = AtomicBool::new(false);

pub static BRIGHTNESS_SENDER: OnceLock<Sender<u32>> = OnceLock::new();
pub static CURRENT_BRIGHTNESS: AtomicU32 = AtomicU32::new(50);
pub static CURRENT_VOLUME: AtomicU32 = AtomicU32::new(50);
pub static LAST_BRIGHTNESS_CHANGE: AtomicI64 = AtomicI64::new(0);
pub static ANY_MEDIA_PLAYING: AtomicBool = AtomicBool::new(false);
pub static LAST_START_TOGGLE_MS: AtomicI64 = AtomicI64::new(0);
// Whether the Start menu was open when the left button last went down,
// recorded by the mouse hook before Start can react to the press.
pub static START_OPEN_AT_PRESS: AtomicBool = AtomicBool::new(false);
pub static OVERLAY_IN_SPLASH: AtomicBool = AtomicBool::new(false);
pub static CURRENT_FOREGROUND_FULLSCREEN: AtomicBool = AtomicBool::new(false);
pub static CURRENT_FOREGROUND_MAXIMIZED: AtomicBool = AtomicBool::new(false);

pub static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
pub static SINGLE_INSTANCE_MUTEX_HANDLE: AtomicIsize = AtomicIsize::new(0);
pub static SINGLE_INSTANCE_EVENT_HANDLE: AtomicIsize = AtomicIsize::new(0);
pub static CONVERTER_HANDOFF_EVENT_HANDLE: AtomicIsize = AtomicIsize::new(0);
pub static SETTINGS_WATCHER_EVENT_HANDLE: AtomicIsize = AtomicIsize::new(0);
pub static ACTIVE_EVENT_WAITERS: AtomicUsize = AtomicUsize::new(0);

pub fn signal_shutdown_events() {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::SetEvent;

    SHUTTING_DOWN.store(true, Ordering::SeqCst);
    for slot in [
        &SINGLE_INSTANCE_EVENT_HANDLE,
        &CONVERTER_HANDOFF_EVENT_HANDLE,
        &SETTINGS_WATCHER_EVENT_HANDLE,
    ] {
        let h = slot.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = SetEvent(HANDLE(h as *mut _));
            }
        }
    }
}

pub fn close_single_instance_handles() {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Threading::SetEvent;

    SHUTTING_DOWN.store(true, Ordering::SeqCst);

    let h_event = SINGLE_INSTANCE_EVENT_HANDLE.swap(0, Ordering::SeqCst);
    let h_handoff = CONVERTER_HANDOFF_EVENT_HANDLE.swap(0, Ordering::SeqCst);
    let h_settings = SETTINGS_WATCHER_EVENT_HANDLE.load(Ordering::SeqCst);

    // Signal waiting threads while SHUTTING_DOWN is set so they exit
    // WaitForSingleObject(..., INFINITE) cleanly before handles are closed.
    unsafe {
        if h_event != 0 {
            let _ = SetEvent(HANDLE(h_event as *mut _));
        }
        if h_handoff != 0 {
            let _ = SetEvent(HANDLE(h_handoff as *mut _));
        }
        if h_settings != 0 {
            let _ = SetEvent(HANDLE(h_settings as *mut _));
        }
    }

    for _ in 0..50 {
        if ACTIVE_EVENT_WAITERS.load(Ordering::SeqCst) == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }

    let h_mutex = SINGLE_INSTANCE_MUTEX_HANDLE.swap(0, Ordering::SeqCst);
    unsafe {
        if h_mutex != 0 {
            let _ = CloseHandle(HANDLE(h_mutex as *mut _));
        }
        if h_event != 0 {
            let _ = CloseHandle(HANDLE(h_event as *mut _));
        }
        if h_handoff != 0 {
            let _ = CloseHandle(HANDLE(h_handoff as *mut _));
        }
    }
}

pub static MAIN_WINDOW_RECT: Mutex<Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>> =
    Mutex::new(None);
pub static DOCK_WINDOW_RECT: Mutex<Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>> =
    Mutex::new(None);

pub static DISPLAY_MONITOR_HANDLE: OnceLock<AppHandle> = OnceLock::new();
pub static LAST_DISPLAY_CHANGE_MS: AtomicI64 = AtomicI64::new(0);

/// Bounds (x, y, width, height) of the expanded per-app volume mixer panel in
/// overlay CSS pixels. `None` while the mixer is collapsed. The mouse hook
/// unions this with the notch rect so the panel can receive cursor events.
pub static VOLUME_MIXER_RECT: Mutex<Option<(f64, f64, f64, f64)>> = Mutex::new(None);

/// Process executable path → friendly display name (version-info
/// `FileDescription`). Cached because the mixer polls sessions every 2s and
/// reading version info hits the filesystem.
pub static PROCESS_NAME_CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

pub static THUMBNAIL_CACHE: OnceLock<Mutex<HashMap<isize, (String, i64)>>> = OnceLock::new();
pub static FOCUS_TIMESTAMPS: OnceLock<Mutex<HashMap<isize, i64>>> = OnceLock::new();
pub static SETTINGS_CACHE: OnceLock<Mutex<HashMap<String, serde_json::Value>>> = OnceLock::new();
/// Serialize read/modify/write settings commands from all four webviews.
pub static SETTINGS_FILE_LOCK: Mutex<()> = Mutex::new(());
pub static PINNED_FILE_LOCK: Mutex<()> = Mutex::new(());

pub struct TrayMenuHandles {
    pub settings: tauri::menu::MenuItem<tauri::Wry>,
    pub restart: tauri::menu::MenuItem<tauri::Wry>,
    pub quit: tauri::menu::MenuItem<tauri::Wry>,
}

pub static TRAY_MENU_HANDLES: OnceLock<TrayMenuHandles> = OnceLock::new();
