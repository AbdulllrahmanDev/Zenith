use std::path::Path;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{
    atomic::{AtomicBool, AtomicI64, AtomicIsize, Ordering},
    Mutex, OnceLock,
};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW,
};

use crate::state::*;
use crate::types::*;
use crate::utils::*;

use super::appbar::reconcile_main_appbar;
use super::mouse_hook::{
    get_foreground_process_name, FOREGROUND_IN_BLOCKED_APPS, FOREGROUND_IS_START_MENU,
    MH_DOCK_EDGE_ARMED, MH_DOCK_EDGE_ENTER_MS, MH_LAST_DOCK_IGNORE, MH_LAST_MAIN_IGNORE,
    MH_LAST_OV_IGNORE, MH_TOP_EDGE_ARMED, MH_TOP_EDGE_ENTER_MS, MOUSE_CFG_BLOCKED_APPS,
    MOUSE_CFG_GAME_MODE_ENABLED, MOUSE_CFG_GAME_MODE_SCOPE_ALL, MOUSE_CFG_HAS_BLOCKED_APPS,
};

static TASKBAR_HIDE_TX: OnceLock<SyncSender<()>> = OnceLock::new();

pub(crate) fn should_handle_taskbar_event(
    id_object: i32,
    id_child: i32,
    class_name: &str,
) -> bool {
    id_object == 0
        && id_child == 0
        && (class_name == "Shell_TrayWnd" || class_name == "Shell_SecondaryTrayWnd")
}

fn schedule_taskbar_hide() {
    if let Some(tx) = TASKBAR_HIDE_TX.get() {
        let _ = tx.try_send(());
    }
}

static WIN_EVENT_HOOKS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

fn register_win_event_hook(hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK) {
    if !hook.is_invalid() {
        let mut hooks = WIN_EVENT_HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        hooks.push(hook.0 as isize);
    }
}

pub fn unhook_win_event_hooks() {
    use windows::Win32::UI::Accessibility::{UnhookWinEvent, HWINEVENTHOOK};

    let hooks: Vec<isize> = {
        let mut guard = WIN_EVENT_HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };
    let mut remaining = Vec::new();
    for raw in hooks {
        if raw != 0 {
            let unhooked = unsafe { UnhookWinEvent(HWINEVENTHOOK(raw as *mut _)).as_bool() };
            if !unhooked {
                remaining.push(raw);
            }
        }
    }
    if !remaining.is_empty() {
        let mut guard = WIN_EVENT_HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        guard.extend(remaining);
    }
}

pub fn setup_taskbar_hook() {
    let (tx, rx) = sync_channel::<()>(1);
    if TASKBAR_HIDE_TX.set(tx).is_ok() {
        let _ = std::thread::Builder::new()
            .name("zenith-taskbar-hide-worker".into())
            .spawn(move || {
                while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                    match rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(()) => {
                            std::thread::sleep(Duration::from_millis(25));
                            while rx.try_recv().is_ok() {}
                            if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
                                && !SHUTTING_DOWN.load(Ordering::Relaxed)
                            {
                                set_taskbar_visibility(false, false);
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
    }

    unsafe {
        use windows::Win32::UI::Accessibility::SetWinEventHook;
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, WINEVENT_OUTOFCONTEXT,
        };

        // Hook both "Show" and "Location Change" (happen when maximizing/switching apps)
        let show_hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(taskbar_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        register_win_event_hook(show_hook);
        let loc_hook = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(taskbar_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        register_win_event_hook(loc_hook);
    }
}

pub(super) static WINDOW_CHANGE_APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static LAST_WINDOW_CHANGE_MS: AtomicI64 = AtomicI64::new(0);

pub fn setup_window_change_hook(app_handle: AppHandle) {
    unsafe {
        let _ = WINDOW_CHANGE_APP_HANDLE.set(app_handle);

        use windows::Win32::UI::Accessibility::SetWinEventHook;
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_SHOW,
            WINEVENT_OUTOFCONTEXT,
        };

        // Hook create and destroy events for top-level windows
        let create_hook = SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_CREATE,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        register_win_event_hook(create_hook);
        let destroy_hook = SetWinEventHook(
            EVENT_OBJECT_DESTROY,
            EVENT_OBJECT_DESTROY,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        register_win_event_hook(destroy_hook);
        // Hook show/hide events (fires when windows become visible/invisible)
        let show_hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        register_win_event_hook(show_hook);
        let hide_hook = SetWinEventHook(
            EVENT_OBJECT_HIDE,
            EVENT_OBJECT_HIDE,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        register_win_event_hook(hide_hook);
    }
}

unsafe extern "system" fn window_change_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _ms_event_time: u32,
) {
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }

    if hwnd.0.is_null() {
        return;
    }

    // WinEvent reports child controls under a valid parent HWND too. Their
    // create/show/hide activity is not an app-window change and can otherwise
    // queue hundreds of dock rescans during slider interaction.
    if id_object != 0 || id_child != 0 {
        return;
    }

    // A top-level window appeared/disappeared (or focus moved): capture UI
    // state may have changed. Cheap flag; the worker thread does the scan.
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_SHOW,
        };
        if event == EVENT_OBJECT_SHOW || event == EVENT_OBJECT_HIDE || event == EVENT_OBJECT_DESTROY
        {
            CAPTURE_RECHECK.store(true, Ordering::Relaxed);
        }
    }

    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameA, GetWindowLongW, GetWindowThreadProcessId, IsWindow, GWL_EXSTYLE,
        WS_EX_TOOLWINDOW,
    };

    if !IsWindow(Some(hwnd)).as_bool() {
        // A destroyed window is no longer queryable, but the dock still needs
        // to remove its app. Other notifications with an invalid HWND are stale.
        if event != windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_DESTROY {
            return;
        }
    } else {
        // Windows recreates its native volume/brightness flyout during slider
        // changes. It is not a taskbar app.
        let mut class_name = [0u8; 256];
        let len = GetClassNameA(hwnd, &mut class_name);
        if &class_name[..len as usize] == b"NativeHWNDHost"
            || &class_name[..len as usize] == b"#32768"
        {
            return;
        }

        // Skip tool windows (docks, trays, etc.) and our own process.
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return;
        }
    }

    // Debounce bursts: closing a window (especially a UWP app) emits several
    // show/hide/destroy events within milliseconds. Every event stores its
    // timestamp and schedules an emit; only the newest one actually fires, so
    // the final state of a burst is always reported. Dropping the trailing
    // events would leave closed apps visible in the dock.
    let now = crate::utils::get_now_ms();
    LAST_WINDOW_CHANGE_MS.store(now, Ordering::Relaxed);

    if let Some(app_handle) = WINDOW_CHANGE_APP_HANDLE.get().cloned() {
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;
            if LAST_WINDOW_CHANGE_MS.load(Ordering::Relaxed) == now {
                let _ = app_handle.emit("windows-changed", ());
            }
        });
    }
}

static FG_META_TX: OnceLock<SyncSender<()>> = OnceLock::new();
static THUMB_CAPTURE_TX: OnceLock<SyncSender<()>> = OnceLock::new();
static PENDING_FOCUS_THUMB_HWND: AtomicIsize = AtomicIsize::new(0);
static PENDING_FOCUS_THUMB_AT_MS: AtomicI64 = AtomicI64::new(0);
static PENDING_RESTORE_THUMB_HWND: AtomicIsize = AtomicIsize::new(0);
static PENDING_RESTORE_THUMB_AT_MS: AtomicI64 = AtomicI64::new(0);

pub(super) fn trigger_foreground_metadata_refresh() {
    if let Some(tx) = FG_META_TX.get() {
        let _ = tx.try_send(());
    }
}

fn refresh_foreground_metadata() {
    FOREGROUND_IS_START_MENU.store(crate::commands::is_start_menu_open(), Ordering::Relaxed);
    let in_blocked = if MOUSE_CFG_GAME_MODE_ENABLED.load(Ordering::Relaxed)
        && !MOUSE_CFG_GAME_MODE_SCOPE_ALL.load(Ordering::Relaxed)
        && MOUSE_CFG_HAS_BLOCKED_APPS.load(Ordering::Relaxed)
    {
        if let Some(fg_exe) = get_foreground_process_name() {
            let fg_lower = fg_exe.to_ascii_lowercase();
            MOUSE_CFG_BLOCKED_APPS
                .read()
                .map(|list| list.iter().any(|b| b == &fg_lower))
                .unwrap_or(false)
        } else {
            false
        }
    } else {
        false
    };
    FOREGROUND_IN_BLOCKED_APPS.store(in_blocked, Ordering::Relaxed);
}

fn run_focus_thumbnail_capture(hwnd_raw: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, IsIconic, IsWindow};
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() {
            return;
        }
    }
    if crate::utils::is_window_fullscreen(hwnd) {
        return;
    }
    let mut text = [0u16; 2];
    unsafe {
        if GetWindowTextW(hwnd, &mut text) == 0 {
            return;
        }
    }
    if let Some(cache) = crate::state::THUMBNAIL_CACHE.get() {
        if let Ok(guard) = cache.lock() {
            if let Some((_, ts)) = guard.get(&hwnd_raw) {
                if crate::utils::get_now_ms() - ts < 2000 {
                    return;
                }
            }
        }
    }
    if THUMB_CAPTURE_IN_FLIGHT.swap(true, Ordering::Relaxed) {
        return;
    }
    let _guard = ThumbnailCaptureGuard;
    if let Some(img) = crate::utils::capture_hwnd_to_base64(hwnd, 320, 200) {
        cache_thumbnail(hwnd_raw, img);
    }
}

fn run_restore_thumbnail_capture(hwnd_raw: isize) {
    if let Some(cache) = crate::state::THUMBNAIL_CACHE.get() {
        if let Ok(guard) = cache.lock() {
            if let Some((_, ts)) = guard.get(&hwnd_raw) {
                if crate::utils::get_now_ms() - ts < 300 {
                    return;
                }
            }
        }
    }
    let hwnd = HWND(hwnd_raw as *mut _);
    if let Some(img) = crate::utils::capture_hwnd_to_base64(hwnd, 320, 200) {
        cache_thumbnail(hwnd_raw, img);
    }
}

pub fn setup_thumbnail_capture(_app_handle: AppHandle) {
    let (fg_tx, fg_rx) = sync_channel::<()>(1);
    if FG_META_TX.set(fg_tx).is_ok() {
        let _ = std::thread::Builder::new()
            .name("zenith-fg-meta-worker".into())
            .spawn(move || {
                while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                    match fg_rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(()) => {
                            while fg_rx.try_recv().is_ok() {}
                            refresh_foreground_metadata();
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            refresh_foreground_metadata();
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        trigger_foreground_metadata_refresh();
    }

    let (thumb_tx, thumb_rx) = sync_channel::<()>(1);
    if THUMB_CAPTURE_TX.set(thumb_tx).is_ok() {
        let _ = std::thread::Builder::new()
            .name("zenith-thumbnail-worker".into())
            .spawn(move || {
                while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                    match thumb_rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(()) => {
                            loop {
                                if SHUTTING_DOWN.load(Ordering::Relaxed) {
                                    break;
                                }
                                let restore_hwnd =
                                    PENDING_RESTORE_THUMB_HWND.load(Ordering::Relaxed);
                                let focus_hwnd = PENDING_FOCUS_THUMB_HWND.load(Ordering::Relaxed);
                                if restore_hwnd == 0 && focus_hwnd == 0 {
                                    break;
                                }
                                if restore_hwnd != 0 {
                                    let due_at =
                                        PENDING_RESTORE_THUMB_AT_MS.load(Ordering::Relaxed) + 150;
                                    let wait = due_at - crate::utils::get_now_ms();
                                    if wait > 0 {
                                        let _ = thumb_rx
                                            .recv_timeout(Duration::from_millis(wait as u64));
                                    }
                                    let target =
                                        PENDING_RESTORE_THUMB_HWND.swap(0, Ordering::Relaxed);
                                    if target != 0 && !SHUTTING_DOWN.load(Ordering::Relaxed) {
                                        run_restore_thumbnail_capture(target);
                                    }
                                    continue;
                                }
                                let due_at =
                                    PENDING_FOCUS_THUMB_AT_MS.load(Ordering::Relaxed) + 200;
                                let wait = due_at - crate::utils::get_now_ms();
                                if wait > 0 {
                                    let _ =
                                        thumb_rx.recv_timeout(Duration::from_millis(wait as u64));
                                    if PENDING_FOCUS_THUMB_HWND.load(Ordering::Relaxed) != focus_hwnd
                                        || PENDING_RESTORE_THUMB_HWND.load(Ordering::Relaxed) != 0
                                    {
                                        continue;
                                    }
                                }
                                let target = PENDING_FOCUS_THUMB_HWND.swap(0, Ordering::Relaxed);
                                if target != 0 && !SHUTTING_DOWN.load(Ordering::Relaxed) {
                                    run_focus_thumbnail_capture(target);
                                }
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
    }

    unsafe {
        use windows::Win32::UI::Accessibility::SetWinEventHook;
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
            WINEVENT_OUTOFCONTEXT,
        };

        let hook = SetWinEventHook(
            EVENT_SYSTEM_MINIMIZESTART,
            EVENT_SYSTEM_MINIMIZEEND,
            None,
            Some(thumbnail_capture_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        register_win_event_hook(hook);

        let focus_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(focus_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        register_win_event_hook(focus_hook);
    }
}

unsafe extern "system" fn focus_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _ms_event_time: u32,
) {
    if hwnd.0.is_null() {
        return;
    }
    // Foreground moved — e.g. Snipping Tool opened/closed or got minimised.
    CAPTURE_RECHECK.store(true, Ordering::Relaxed);
    trigger_foreground_metadata_refresh();

    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, IsWindow, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
    };

    if !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return;
    }

    let my_pid = std::process::id();
    let mut pid = 0u32;
    windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == my_pid {
        return;
    }

    let hwnd_raw = hwnd.0 as isize;
    if let Some(map) = crate::state::FOCUS_TIMESTAMPS.get() {
        if let Ok(mut guard) = map.lock() {
            guard.insert(hwnd_raw, crate::utils::get_now_ms());
        }
    }

    // Coalesce focus thumbnail warming onto the bounded worker thread.
    PENDING_FOCUS_THUMB_AT_MS.store(crate::utils::get_now_ms(), Ordering::Relaxed);
    PENDING_FOCUS_THUMB_HWND.store(hwnd_raw, Ordering::Relaxed);
    if let Some(tx) = THUMB_CAPTURE_TX.get() {
        let _ = tx.try_send(());
    }
}

static THUMB_CAPTURE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

const MAX_CACHED_THUMBNAILS: usize = 15;

fn trim_thumbnail_cache(
    cache: &mut std::collections::HashMap<isize, (String, i64)>,
    newest: isize,
    is_live: impl Fn(isize) -> bool,
) {
    cache.retain(|&key, _| is_live(key));
    while cache.len() > MAX_CACHED_THUMBNAILS {
        let oldest = cache
            .iter()
            .filter(|(key, _)| **key != newest)
            .min_by_key(|(_, (_, timestamp))| *timestamp)
            .map(|(key, _)| *key);
        if let Some(key) = oldest {
            cache.remove(&key);
        } else {
            break;
        }
    }
}

pub fn cache_thumbnail(hwnd: isize, image: String) {
    let Some(cache) = crate::state::THUMBNAIL_CACHE.get() else {
        return;
    };
    let Ok(mut guard) = cache.lock() else {
        return;
    };
    guard.insert(hwnd, (image, crate::utils::get_now_ms()));
    if guard.len() <= MAX_CACHED_THUMBNAILS {
        return;
    }

    use windows::Win32::UI::WindowsAndMessaging::IsWindow;
    trim_thumbnail_cache(&mut guard, hwnd, |key| unsafe {
        IsWindow(Some(HWND(key as *mut _))).as_bool()
    });
}

struct ThumbnailCaptureGuard;

impl Drop for ThumbnailCaptureGuard {
    fn drop(&mut self) {
        THUMB_CAPTURE_IN_FLIGHT.store(false, Ordering::Relaxed);
    }
}

unsafe extern "system" fn thumbnail_capture_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _ms_event_time: u32,
) {
    if hwnd.0.is_null() {
        return;
    }

    // Only the restore event is useful here. On MINIMIZESTART the window is
    // mid-animation and PrintWindow can capture a black frame, which would
    // overwrite a good cached thumbnail; the focus hook keeps the cache warm
    // before a window is minimized.
    if event != windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_MINIMIZEEND {
        return;
    }

    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, IsWindow, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
    };

    if !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return;
    }

    let my_pid = std::process::id();
    let mut pid = 0u32;
    windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == my_pid {
        return;
    }

    let mut text = [0u16; 512];
    let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut text);
    if len == 0 {
        return;
    }

    let hwnd_raw = hwnd.0 as isize;
    PENDING_RESTORE_THUMB_AT_MS.store(crate::utils::get_now_ms(), Ordering::Relaxed);
    PENDING_RESTORE_THUMB_HWND.store(hwnd_raw, Ordering::Relaxed);
    if let Some(tx) = THUMB_CAPTURE_TX.get() {
        let _ = tx.try_send(());
    }
}

unsafe extern "system" fn taskbar_event_proc(
    _h_win_event_hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _dw_event_thread: u32,
    _dwms_event_time: u32,
) {
    if !NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) || SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    if hwnd.0.is_null() || id_object != 0 || id_child != 0 {
        return;
    }
    let mut class_name = [0u8; 256];
    let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameA(hwnd, &mut class_name);
    if len <= 0 {
        return;
    }
    let class_str = std::str::from_utf8(&class_name[..len as usize]).unwrap_or("");
    if should_handle_taskbar_event(id_object, id_child, class_str) {
        // Taskbar is trying to show or move: schedule a debounced hide off the UI thread.
        schedule_taskbar_hide();
    }
}

pub(super) static CAPTURE_UI_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static CAPTURE_RECHECK: AtomicBool = AtomicBool::new(true);
pub(super) static CAPTURE_LAST_SCAN_MS: AtomicI64 = AtomicI64::new(0);

/// True while a screen-capture UI (Windows Snipping Tool) has a visible window.
/// Zenith's notch sits exactly where that toolbar lives, so it must get out of
/// the way even if the capture window isn't recognised as fullscreen.
unsafe extern "system" fn capture_ui_enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
    let found = &mut *(lparam.0 as *mut bool);
    if *found {
        return BOOL(0);
    }
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return BOOL(1);
    }

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != 0 && pid != std::process::id() {
        if let Some(name) = crate::utils::query_process_exe_name(pid) {
            if name.eq_ignore_ascii_case("snippingtool.exe")
                || name.eq_ignore_ascii_case("screenclippinghost.exe")
                || name.eq_ignore_ascii_case("screensketch.exe")
            {
                *found = true;
            }
        }
    }

    if !*found {
        use windows::Win32::UI::WindowsAndMessaging::GetClassNameA;
        let mut class_buf = [0u8; 256];
        let len = GetClassNameA(hwnd, &mut class_buf);
        let class = std::str::from_utf8(&class_buf[..len as usize])
            .unwrap_or("")
            .to_lowercase();
        if class.contains("snipping") {
            *found = true;
        }
    }

    BOOL(1)
}

pub(super) fn is_capture_ui_present() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    let mut found = false;
    unsafe {
        let _ = EnumWindows(
            Some(capture_ui_enum_proc),
            LPARAM(&mut found as *mut bool as isize),
        );
    }
    found
}

pub(super) fn apply_capture_ui_state(app: &AppHandle, active: bool) {
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    if active && crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed) {
        crate::converter::close_converter_overlay(app);
    }
    if let Some(main_win) = app.get_webview_window("main") {
        if active {
            if let Ok(hwnd) = main_win.hwnd() {
                set_click_through(hwnd, true);
            }
            let _ = main_win.hide();
        } else {
            let _ = main_win.show();
            reconcile_main_appbar(app);
        }
    }
    if active {
        if let Some(hwnd) = app.get_webview_window("dock").and_then(|w| w.hwnd().ok()) {
            set_click_through(hwnd, true);
        }
        if let Some(hwnd) = app
            .get_webview_window("overlay")
            .and_then(|w| w.hwnd().ok())
        {
            set_click_through(hwnd, true);
        }
    }
    // Force the mouse hook to re-evaluate hit-testing on the next move.
    MH_LAST_MAIN_IGNORE.store(-1, Ordering::Relaxed);
    MH_LAST_DOCK_IGNORE.store(-1, Ordering::Relaxed);
    MH_LAST_OV_IGNORE.store(-1, Ordering::Relaxed);
    // Cancel any pending top/bottom-edge dwell so they cannot arm while Zenith
    // is click-through for the capture tool.
    MH_TOP_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
    MH_TOP_EDGE_ARMED.store(false, Ordering::Relaxed);
    MH_DOCK_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
    MH_DOCK_EDGE_ARMED.store(false, Ordering::Relaxed);
}

/// True when a top-level dialog is a Windows property sheet, detected by its
/// tab-control child. This is locale-independent, unlike matching the
/// "Properties" window title.
unsafe fn dialog_has_tab_control(hwnd: HWND) -> bool {
    unsafe extern "system" fn child_proc(child: HWND, lparam: LPARAM) -> BOOL {
        let found = &mut *(lparam.0 as *mut bool);
        let mut class_name = [0u8; 64];
        let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameA(child, &mut class_name);
        if std::str::from_utf8(&class_name[..len as usize]).unwrap_or("") == "SysTabControl32" {
            *found = true;
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut found = false;
    let _ = windows::Win32::UI::WindowsAndMessaging::EnumChildWindows(
        Some(hwnd),
        Some(child_proc),
        LPARAM(&mut found as *mut bool as isize),
    );
    found
}

/// True if another window that is on screen owns `hwnd`.
unsafe fn has_visible_owner(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_OWNER};
    GetWindow(hwnd, GW_OWNER)
        .is_ok_and(|owner| !owner.is_invalid() && IsWindowVisible(owner).as_bool())
}

pub unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let apps = &mut *(lparam.0 as *mut Vec<AppInfo>);

    if IsWindowVisible(hwnd).as_bool() {
        // DWM-cloaked windows are not actually on screen: closed/suspended UWP
        // apps keep a cloaked frame alive, and windows on other virtual desktops
        // are shell-cloaked. Neither belongs in the dock. IsWindowVisible stays
        // true for them, so this needs the DWM check.
        {
            let mut cloaked = 0u32;
            let size = std::mem::size_of::<u32>() as u32;
            if windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                hwnd,
                windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
                &mut cloaked as *mut _ as *mut _,
                size,
            )
            .is_ok()
                && cloaked != 0
            {
                return true.into();
            }
        }

        let mut text = [0u16; 512];
        let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut text);
        if len > 0 {
            let title = String::from_utf16_lossy(&text[..len as usize]);

            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;

            // Basic filter for top-level app windows
            // We include windows without captions if they don't have the ToolWindow style,
            // as many games and modern apps (like Spotify/Valorant) lack WS_CAPTION.
            if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
                return true.into();
            }

            // Dialogs such as Find or Save As belong to the window that owns
            // them, as on the taskbar, so they don't show as windows of their
            // own. Some frameworks give the real main window a hidden owner;
            // those, and windows that ask for a taskbar button, still show.
            if (ex_style & WS_EX_APPWINDOW.0) == 0 && has_visible_owner(hwnd) {
                return true.into();
            }

            let mut process_id = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut process_id));

            // Filter out our own windows and system containers
            if process_id == std::process::id() || title == "Program Manager" {
                return true.into();
            }

            use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
            if let Ok(process_handle) =
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id)
            {
                if let Some(path) =
                    crate::utils::query_process_image_path_from_handle(process_handle)
                {
                    let lowercase_path = path.to_lowercase();

                    let mut class_name = [0u8; 256];
                    let class_len = windows::Win32::UI::WindowsAndMessaging::GetClassNameA(
                        hwnd,
                        &mut class_name,
                    );
                    let window_class =
                        std::str::from_utf8(&class_name[..class_len as usize]).unwrap_or("");

                    // Explorer hosts folder windows (CabinetWClass/ExploreWClass) and
                    // shell property sheets (`#32770` dialogs that contain a tab
                    // control). Both are tracked so the Properties window shows up
                    // under the File Explorer dock item.
                    let is_explorer_window = window_class == "CabinetWClass"
                        || window_class == "ExploreWClass"
                        || (window_class == "#32770" && dialog_has_tab_control(hwnd));

                    // Filter out Zenith itself (except the Settings window) and some common background processes
                    if (lowercase_path.contains("zenith.exe")
                        && title != "Settings"
                        && title != "الإعدادات")
                        || lowercase_path.contains("conhost.exe")
                        || (lowercase_path.contains("explorer.exe") && !is_explorer_window)
                        || lowercase_path.contains("shellexperiencehost.exe")
                        || lowercase_path.contains("searchhost.exe")
                        || lowercase_path.contains("textinputhost.exe")
                        || (lowercase_path.contains("applicationframehost.exe")
                            && window_class != "ApplicationFrameWindow")
                    {
                        let _ = CloseHandle(process_handle);
                        return true.into();
                    }

                    let name = Path::new(&path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&title)
                        .replace(".exe", "");

                    let exe_name = Path::new(&path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.to_string());

                    // The visible top-level window of a UWP app is the
                    // ApplicationFrameWindow owned by ApplicationFrameHost.exe; the
                    // app's own Windows.UI.Core.CoreWindow is a separate top-level
                    // window and not the one users interact with. The frame carries
                    // the title and package identity, so track it and skip the inner
                    // core window to avoid duplicate dock items.
                    let is_uwp_core_window = window_class == "Windows.UI.Core.CoreWindow";
                    let is_uwp_frame = window_class == "ApplicationFrameWindow";

                    let is_browser_host = lowercase_path.contains("msedge.exe")
                        || lowercase_path.contains("chrome.exe")
                        || lowercase_path.contains("brave.exe");

                    // A browser window and an installed PWA running under the same
                    // browser can share a title, so the title alone cannot tell them
                    // apart. The window's AppUserModelID can: PWA windows carry a web
                    // app id (or a package id for Store-installed PWAs), while regular
                    // browser windows only carry the browser itself ("MSEdge", "Chrome",
                    // "Brave", ...). A missing id falls back to the title so unusual
                    // hosts keep the previous behaviour.
                    let window_aumid = if is_uwp_frame
                        || lowercase_path.contains("\\windowsapps\\")
                        || is_browser_host
                    {
                        crate::utils::get_window_app_user_model_id(hwnd).or_else(|| {
                            // A packaged app's window can carry no AUMID of its own
                            // (Snipping Tool); the taskbar then groups it by the
                            // package identity of its process.
                            if lowercase_path.contains("\\windowsapps\\") && !is_uwp_frame {
                                crate::utils::process_app_user_model_id(process_handle)
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };
                    // Classic apps whose UI window belongs to a helper process name
                    // their real executable in the window's relaunch command, which
                    // is what the taskbar groups and pins (Steam's window belongs to
                    // steamwebhelper.exe and relaunches Steam.exe). Use it as the
                    // window's identity so it joins the app's dock item.
                    let relaunch_exe = if !is_uwp_frame
                        && !is_browser_host
                        && !lowercase_path.contains("\\windowsapps\\")
                    {
                        crate::utils::get_window_relaunch_command(hwnd)
                            .and_then(|command| crate::utils::relaunch_executable(&command))
                            .filter(|exe| !exe.eq_ignore_ascii_case(&path))
                    } else {
                        None
                    };
                    let (path, exe_name) = match relaunch_exe {
                        Some(exe) => {
                            let file = Path::new(&exe)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(|s| s.to_string());
                            (exe, file)
                        }
                        None => (path, exe_name),
                    };
                    let is_browser_pwa = is_browser_host
                        && window_aumid
                            .as_deref()
                            .is_some_and(crate::commands::is_browser_pwa_aumid);

                    let final_name = if ((is_browser_host
                        && (is_browser_pwa || window_aumid.is_none()))
                        || name == "ApplicationFrameHost"
                        || name == "SystemSettings")
                        && !title.is_empty()
                    {
                        // Extract a cleaner name from the window title for host processes (PWAs, UWP apps)
                        title
                            .split(" - ")
                            .next()
                            .map(|s| s.trim())
                            .unwrap_or(&title)
                            .to_string()
                    } else if name == "explorer" && title.is_empty() {
                        "File Explorer".to_string()
                    } else {
                        // The Start menu name ("WhatsApp", "LocalSend") rather than
                        // the executable's ("WhatsApp.Root", "localsend_app").
                        crate::commands::app_display_name(&path, window_aumid.as_deref())
                    };

                    // Only avoid adding the exact same window handle (HWND) multiple times
                    let already_exists = apps.iter().any(|a| a.hwnd == Some(hwnd.0 as isize));

                    if !already_exists && !is_uwp_core_window {
                        // Packaged apps (Store/UWP/PWAs) expose their package identity on the
                        // window. Using it as the path makes pinned shell-app entries match
                        // their running windows and gives the icon code an exact AUMID.
                        let path = if is_uwp_frame
                            || lowercase_path.contains("\\windowsapps\\")
                            || is_browser_host
                        {
                            match window_aumid {
                                Some(aumid) if aumid.contains('!') => aumid,
                                _ => path,
                            }
                        } else {
                            path
                        };
                        let monitor_id = crate::utils::get_hwnd_monitor_id(hwnd);
                        apps.push(AppInfo {
                            name: final_name,
                            path,
                            icon: None,
                            is_running: true,
                            hwnd: Some(hwnd.0 as isize),
                            executable: exe_name,
                            all_hwnds: None,
                            monitor_id: monitor_id.clone(),
                            all_monitors: monitor_id.map(|m| vec![m]),
                        });
                    }
                }
                let _ = CloseHandle(process_handle);
            } else if process_exe_name(process_id)
                .is_some_and(|exe| exe.eq_ignore_ascii_case("consent.exe"))
            {
                // A UAC prompt that Windows parked because the program asking
                // for elevation wasn't in the foreground. The taskbar shows it
                // as a flashing button; with the taskbar hidden, the dock is
                // the only place to reach it besides Alt+Tab. consent.exe runs
                // as SYSTEM, so Zenith can't open it to read its path.
                if !apps.iter().any(|a| a.hwnd == Some(hwnd.0 as isize)) {
                    let system_root =
                        std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
                    let monitor_id = crate::utils::get_hwnd_monitor_id(hwnd);
                    apps.push(AppInfo {
                        name: title,
                        path: format!(r"{system_root}\System32\consent.exe"),
                        icon: None,
                        is_running: true,
                        hwnd: Some(hwnd.0 as isize),
                        executable: Some("consent.exe".into()),
                        all_hwnds: None,
                        monitor_id: monitor_id.clone(),
                        all_monitors: monitor_id.map(|m| vec![m]),
                    });
                }
            }
        }
    }
    true.into()
}

/// The executable name of a process Zenith can't open, such as one running as
/// SYSTEM, from the system's process list, which needs no access to it.
unsafe fn process_exe_name(process_id: u32) -> Option<String> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = None;
    let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
    while more {
        if entry.th32ProcessID == process_id {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            found = Some(String::from_utf16_lossy(&entry.szExeFile[..len]));
            break;
        }
        more = Process32NextW(snapshot, &mut entry).is_ok();
    }
    let _ = CloseHandle(snapshot);
    found
}

#[cfg(test)]
mod tests {
    use super::{process_exe_name, should_handle_taskbar_event, trim_thumbnail_cache};

    #[test]
    fn names_a_process_from_the_process_list() {
        let own = std::env::current_exe().unwrap();
        let expected = own.file_name().unwrap().to_string_lossy().to_string();
        let found = unsafe { process_exe_name(std::process::id()) };
        assert_eq!(found.as_deref(), Some(expected.as_str()));
        // Process IDs are multiples of 4, so this one is never in use.
        assert_eq!(unsafe { process_exe_name(u32::MAX - 3) }, None);
    }

    #[test]
    fn thumbnail_cache_evicts_oldest_live_windows() {
        let mut cache = (0..20)
            .map(|key| (key, (String::new(), key as i64)))
            .collect();
        trim_thumbnail_cache(&mut cache, 19, |_| true);
        assert_eq!(cache.len(), 15);
        assert!(cache.contains_key(&19));
        assert!((0..5).all(|key| !cache.contains_key(&key)));
    }

    #[test]
    fn should_handle_taskbar_event_filters_children_and_non_taskbar_classes() {
        assert!(should_handle_taskbar_event(0, 0, "Shell_TrayWnd"));
        assert!(should_handle_taskbar_event(0, 0, "Shell_SecondaryTrayWnd"));
        assert!(!should_handle_taskbar_event(-4, 0, "Shell_TrayWnd"));
        assert!(!should_handle_taskbar_event(0, 1, "Shell_TrayWnd"));
        assert!(!should_handle_taskbar_event(0, 0, "WorkerW"));
        assert!(!should_handle_taskbar_event(0, 0, ""));
    }
}
