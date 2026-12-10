use std::path::Path;
use std::sync::mpsc::{channel, sync_channel, Sender, SyncSender};
use std::sync::{
    atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicIsize, AtomicU32, AtomicU8, Ordering},
    Mutex, OnceLock,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use windows::core::BOOL;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, SetWindowsHookExW,
    GWL_EXSTYLE, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use wmi::{COMLibrary, WMIConnection};

static KEYBOARD_HOOK_APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
/// Physical Win key state, tracked so Win+1-9 can be claimed while the Win key
/// itself keeps flowing to the shell (a lone Win tap must still open Start).
static WIN_KEY_DOWN: AtomicBool = AtomicBool::new(false);
/// Digit (1-9) of the currently held Win+Number combo, 0 when none. Key
/// auto-repeat re-fires the keydown; only the first press may toggle an app.
static WIN_NUMBER_HELD: AtomicU8 = AtomicU8::new(0);
/// Virtual key Microsoft documents as "unassigned", used as the mask key.
/// See `send_start_menu_mask`.
const MASK_VK: u16 = 0xE8;

/// Raw handle of the installed keyboard hook, 0 while none is installed.
static KEYBOARD_HOOK: AtomicIsize = AtomicIsize::new(0);

/// Win+1-9 is the only feature that needs a global keyboard hook: Explorer
/// already registers those hotkeys, so `RegisterHotKey` can't claim them.
/// Volume and brightness keys are left to Windows, and Zenith's overlays follow
/// the resulting changes instead. The hook only exists while Win+1-9 is in use
/// (the dock replaces the taskbar and the setting is on); the rest of the time
/// Zenith doesn't see the keyboard at all.
pub fn setup_keyboard_hook(app_handle: AppHandle) {
    let _ = KEYBOARD_HOOK_APP_HANDLE.set(app_handle.clone());
    std::thread::spawn(move || {
        // Exiting removes the hook with the process; never touch it mid-shutdown.
        while !SHUTTING_DOWN.load(Ordering::Relaxed) {
            let wanted = (NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) && dock_win_number_enabled())
                || crate::voice::wants_keyboard_hook();
            if wanted != (KEYBOARD_HOOK.load(Ordering::Relaxed) != 0) {
                // A low-level hook runs on the thread that installed it, which
                // needs a message loop, so install and remove it on the main thread.
                let _ = app_handle.run_on_main_thread(move || set_keyboard_hook(wanted));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

fn set_keyboard_hook(enabled: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{UnhookWindowsHookEx, HHOOK, WH_KEYBOARD_LL};
    let current = KEYBOARD_HOOK.load(Ordering::Relaxed);
    unsafe {
        if enabled && current == 0 {
            if let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0) {
                KEYBOARD_HOOK.store(hook.0 as isize, Ordering::Relaxed);
            }
        } else if !enabled && current != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(current as *mut _));
            KEYBOARD_HOOK.store(0, Ordering::Relaxed);
            WIN_KEY_DOWN.store(false, Ordering::Relaxed);
            WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
        }
    }
}

/// Maps the top-row digit keys `1`-`9` to the zero-based dock slot.
fn win_number_index(vk: u16) -> Option<u8> {
    match vk {
        0x31..=0x39 => Some((vk - 0x31) as u8),
        _ => None,
    }
}

/// The dock's Win+Number replacement can be turned off in Settings > Dock.
fn dock_win_number_enabled() -> bool {
    let Some(app) = KEYBOARD_HOOK_APP_HANDLE.get() else {
        return true;
    };
    crate::utils::get_setting_str(app, "zenith-dock-win-number-enabled")
        .map(|v| v != "false")
        .unwrap_or(true)
}

/// Whether one of Zenith's HUD overlays is enabled (`zenith-volume-overlay-enabled`,
/// `zenith-brightness-overlay-enabled`). With an overlay off, the matching keys
/// and the native flyout are left to Windows instead of being taken over.
fn overlay_enabled(app: &AppHandle, key: &str) -> bool {
    crate::utils::get_setting_str(app, key)
        .map(|v| v != "false")
        .unwrap_or(true)
}

/// Physical Win state straight from the OS. The tracked flag can go stale when
/// a keyup is never delivered (secure desktop, keyboard unplugged, hook
/// timeout); without this check a stale flag would swallow digits forever.
fn win_key_physically_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN};
    unsafe {
        (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0
    }
}

/// Explorer opens the Start menu when it only sees a Win keydown and keyup.
/// Swallowing a Win+Number combo would look exactly like that on Win release,
/// so a tap of an unassigned key is injected first — the same trick as
/// AutoHotkey's `#MenuMaskKey` — making the shell treat Win as a real modifier.
fn send_start_menu_mask() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    let mask = VIRTUAL_KEY(MASK_VK);
    let inputs = [
        INPUT {
            r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: mask,
                    wScan: 0,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: mask,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    let inputs_vec = inputs.to_vec();
    std::thread::spawn(move || unsafe {
        SendInput(&inputs_vec, std::mem::size_of::<INPUT>() as i32);
    });
}

/// Hands the slot to the dock window, whose click handler already knows how to
/// focus a running window or launch a pinned app.
fn emit_dock_win_number(index: u8) {
    let Some(app) = KEYBOARD_HOOK_APP_HANDLE.get().cloned() else {
        return;
    };
    // Never block the input pipeline on WebView IPC.
    tauri::async_runtime::spawn(async move {
        let _ = app.emit_to("dock", "dock-win-number", index);
    });
}

unsafe extern "system" fn keyboard_hook_proc(
    code: i32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_LWIN, VK_RWIN};
    use windows::Win32::UI::WindowsAndMessaging::{
        KBDLLHOOKSTRUCT, LLKHF_INJECTED, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };
    if code >= 0 {
        let kb = *(lparam.0 as *const KBDLLHOOKSTRUCT);
        let vk_code = VIRTUAL_KEY(kb.vkCode as u16);
        let is_down = wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize;
        let is_up = wparam.0 == WM_KEYUP as usize || wparam.0 == WM_SYSKEYUP as usize;

        // Only physical presses drive the Win+Number replacement; injected
        // events (our own Start taps and mask key) must not re-enter it.
        if (kb.flags.0 & LLKHF_INJECTED.0) == 0 {
            if crate::voice::handle_low_level_key(vk_code.0, is_down, is_up) {
                send_start_menu_mask();
            }
            if is_down
                && vk_code == windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE
                && crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed)
            {
                if let Some(app) = KEYBOARD_HOOK_APP_HANDLE
                    .get()
                    .or_else(|| MOUSE_HOOK_APP_HANDLE.get())
                {
                    crate::converter::request_close_converter_overlay_once(app);
                }
            }
            if crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed) {
                if let Some(app) = KEYBOARD_HOOK_APP_HANDLE
                    .get()
                    .or_else(|| MOUSE_HOOK_APP_HANDLE.get())
                {
                    if crate::converter::handle_converter_flip_key(vk_code.0, is_down, is_up, app) {
                        return windows::Win32::Foundation::LRESULT(1);
                    }
                }
            }
            if vk_code == VK_LWIN || vk_code == VK_RWIN {
                if is_down {
                    WIN_KEY_DOWN.store(true, Ordering::Relaxed);
                    // A fresh Win press always starts a fresh combo, even if the
                    // previous digit's keyup was missed.
                    WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
                } else if is_up {
                    WIN_KEY_DOWN.store(false, Ordering::Relaxed);
                    WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
                }
            } else if WIN_KEY_DOWN.load(Ordering::Relaxed) {
                if let Some(index) = win_number_index(vk_code.0) {
                    let slot = index + 1;
                    if is_up {
                        let _ = WIN_NUMBER_HELD.compare_exchange(
                            slot,
                            0,
                            Ordering::Relaxed,
                            Ordering::Relaxed,
                        );
                    } else if is_down {
                        if !win_key_physically_down() {
                            WIN_KEY_DOWN.store(false, Ordering::Relaxed);
                            WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
                        } else if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
                            && dock_win_number_enabled()
                        {
                            if WIN_NUMBER_HELD.swap(slot, Ordering::Relaxed) != slot {
                                send_start_menu_mask();
                                emit_dock_win_number(index);
                            }
                            return windows::Win32::Foundation::LRESULT(1);
                        }
                    }
                }
            }
        }
    }
    windows::Win32::UI::WindowsAndMessaging::CallNextHookEx(None, code, wparam, lparam)
}

use crate::state::*;
use crate::types::*;
use crate::utils::*;

pub fn setup_taskbar_hook() {
    unsafe {
        use windows::Win32::UI::Accessibility::SetWinEventHook;
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, WINEVENT_OUTOFCONTEXT,
        };

        // Hook both "Show" and "Location Change" (happen when maximizing/switching apps)
        let _show_hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(taskbar_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        let _loc_hook = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(taskbar_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
    }
}

static WINDOW_CHANGE_APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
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
        let _create_hook = SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_CREATE,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        let _destroy_hook = SetWinEventHook(
            EVENT_OBJECT_DESTROY,
            EVENT_OBJECT_DESTROY,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        // Hook show/hide events (fires when windows become visible/invisible)
        let _show_hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        let _hide_hook = SetWinEventHook(
            EVENT_OBJECT_HIDE,
            EVENT_OBJECT_HIDE,
            None,
            Some(window_change_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );

        // Store hooks to prevent them from being dropped
        Box::leak(Box::new(_create_hook));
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

pub fn setup_thumbnail_capture(_app_handle: AppHandle) {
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
        Box::leak(Box::new(hook));

        let focus_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(focus_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        Box::leak(Box::new(focus_hook));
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

    // Keep the thumbnail cache warm for the focused window so that hovering a
    // later-minimized window uses the cached image instead of restoring it.
    std::thread::spawn(move || {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, IsIconic, IsWindow};

        std::thread::sleep(std::time::Duration::from_millis(200));
        let hwnd = HWND(hwnd_raw as *mut _);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() {
                return;
            }
        }

        // Skip fullscreen windows (games, video players): capturing them can hitch.
        if crate::utils::is_window_fullscreen(hwnd) {
            return;
        }

        let mut text = [0u16; 2];
        unsafe {
            if GetWindowTextW(hwnd, &mut text) == 0 {
                return;
            }
        }

        // Refresh at most once per window every two seconds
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
    });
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

    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));

        // Skip if another capture refreshed this window very recently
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
    });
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
    if id_object != 0
        || id_child != 0
        || hwnd.0.is_null()
        || !NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
    {
        return;
    }
    let mut class_name = [0u8; 64];
    let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameA(hwnd, &mut class_name);
    if len <= 0 {
        return;
    }
    let class_str = std::str::from_utf8(&class_name[..len as usize]).unwrap_or("");
    if class_str == "Shell_TrayWnd" || class_str == "Shell_SecondaryTrayWnd" {
        // Taskbar is trying to show or move: slap it back down.
        set_taskbar_visibility(false, false);
    }
}

pub fn setup_audio_visualization(app_handle: AppHandle) {
    std::thread::spawn(move || {
        use windows::Win32::Media::Audio::{
            eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
            AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
            WAVEFORMATEXTENSIBLE,
        };
        use windows::Win32::System::Com::{
            CoCreateInstance, CoTaskMemFree, CLSCTX_ALL,
        };
        struct CoTaskMemGuard<T>(*mut T);
        impl<T> Drop for CoTaskMemGuard<T> {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe {
                        CoTaskMemFree(Some(self.0 as *const _));
                    }
                }
            }
        }
        unsafe {
            let _com = crate::utils::ComGuard::new_sta();

            const NUM_BANDS: usize = 5;
            const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
            const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
            const IEEE_FLOAT_SUBFORMAT: windows::core::GUID =
                windows::core::GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
            let mut max_band_energies = [0.01f32; NUM_BANDS];
            let mut prev_values = [0.1f32; NUM_BANDS];

            loop {
                let _: Result<(), String> = (|| {
                    let enumerator: IMMDeviceEnumerator = CoCreateInstance(
                        &windows::Win32::Media::Audio::MMDeviceEnumerator,
                        None,
                        CLSCTX_ALL,
                    )
                    .map_err(|e| format!("CoCreateInstance failed: {:?}", e))?;

                    let device: IMMDevice =
                        enumerator
                            .GetDefaultAudioEndpoint(eRender, eConsole)
                            .map_err(|e| format!("GetDefaultAudioEndpoint failed: {:?}", e))?;

                    let current_id_str = if let Ok(id) = device.GetId() {
                        let id_str = windows::core::PCWSTR::from_raw(id.0)
                            .to_string()
                            .unwrap_or_default();
                        CoTaskMemFree(Some(id.0 as *const _));
                        id_str
                    } else {
                        String::new()
                    };

                    let audio_client: IAudioClient = device
                        .Activate(CLSCTX_ALL, None)
                        .map_err(|e| format!("Activate failed: {:?}", e))?;

                    let format_raw: *mut WAVEFORMATEX = audio_client
                        .GetMixFormat()
                        .map_err(|e| format!("GetMixFormat failed: {:?}", e))?;
                    let format_guard = CoTaskMemGuard(format_raw);
                    let format_ptr = format_guard.0;

                    let channels = (*format_ptr).nChannels as usize;
                    let bits_per_sample = (*format_ptr).wBitsPerSample;
                    let bytes_per_sample = (bits_per_sample / 8) as usize;
                    let w_format_tag = (*format_ptr).wFormatTag;
                    let is_float = if w_format_tag == WAVE_FORMAT_IEEE_FLOAT {
                        true
                    } else if w_format_tag == WAVE_FORMAT_EXTENSIBLE {
                        let ext = &*(format_ptr as *const WAVEFORMATEXTENSIBLE);
                        let sub = std::ptr::addr_of!(ext.SubFormat).read_unaligned();
                        sub == IEEE_FLOAT_SUBFORMAT
                    } else {
                        false
                    };

                    if bytes_per_sample == 0 || channels == 0 || bytes_per_sample > 4 {
                        return Err(format!(
                            "Invalid audio format: channels={}, bits={}",
                            channels, bits_per_sample
                        ));
                    }

                    let buffer_duration = 10_000_000i64;
                    audio_client
                        .Initialize(
                            AUDCLNT_SHAREMODE_SHARED,
                            AUDCLNT_STREAMFLAGS_LOOPBACK,
                            buffer_duration,
                            0,
                            format_ptr,
                            Some(std::ptr::null()),
                        )
                        .map_err(|e| format!("Initialize failed: {:?}", e))?;

                    drop(format_guard);

                    let capture_client: IAudioCaptureClient = audio_client
                        .GetService()
                        .map_err(|e| format!("GetService failed: {:?}", e))?;

                    audio_client
                        .Start()
                        .map_err(|e| format!("Start failed: {:?}", e))?;

                    const FFT_SIZE: usize = 512;
                    let mut fft_buffer = vec![0.0f32; FFT_SIZE];
                    let mut fft_input: Vec<rustfft::num_complex::Complex<f32>> =
                        vec![rustfft::num_complex::Complex::new(0.0, 0.0); FFT_SIZE];
                    let mut buffer_pos = 0;

                    let mut planner = rustfft::FftPlanner::<f32>::new();
                    let fft = planner.plan_fft_forward(FFT_SIZE);

                    let mut last_device_check = std::time::Instant::now();
                    let mut last_emit_time = std::time::Instant::now() - std::time::Duration::from_millis(100);
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(32));

                        if last_device_check.elapsed().as_secs() >= 2 {
                            last_device_check = std::time::Instant::now();
                            if let Ok(new_device) =
                                enumerator.GetDefaultAudioEndpoint(eRender, eConsole)
                            {
                                if let Ok(new_id) = new_device.GetId() {
                                    let new_str = windows::core::PCWSTR::from_raw(new_id.0)
                                        .to_string()
                                        .unwrap_or_default();
                                    CoTaskMemFree(Some(new_id.0 as *const _));
                                    if current_id_str != new_str {
                                        return Err("Default device changed".into());
                                    }
                                }
                            }
                        }

                        // Skip all heavy processing if visualizer is disabled, nothing is playing, or notch is not visible
                        let viz_enabled = crate::utils::get_setting_str(&app_handle, "zenith-media-visualizer-enabled")
                            .or_else(|| crate::utils::get_setting_str(&app_handle, "zenith-visualizer-enabled"))
                            .map(|s| s != "false")
                            .unwrap_or(true);
                        let notch_visible = NOTCH_IS_VISIBLE.load(Ordering::Relaxed);
                        let is_playing = ANY_MEDIA_PLAYING.load(Ordering::Relaxed);
                        if !viz_enabled || !notch_visible || !is_playing {
                            std::thread::sleep(std::time::Duration::from_millis(250));
                            // Still clear any packets
                            while let Ok(len) = capture_client.GetNextPacketSize() {
                                if len == 0 {
                                    break;
                                }
                                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                                let mut num_frames = 0u32;
                                let mut flags = 0u32;
                                if capture_client
                                    .GetBuffer(
                                        &mut data_ptr,
                                        &mut num_frames,
                                        &mut flags,
                                        None,
                                        None,
                                    )
                                    .is_err()
                                {
                                    return Err("Device invalidated".into());
                                }
                                let _ = capture_client.ReleaseBuffer(num_frames);
                            }
                            continue;
                        }

                        let mut device_invalidated = false;
                        loop {
                            let packet_length = match capture_client.GetNextPacketSize() {
                                Ok(len) => len,
                                Err(_) => {
                                    device_invalidated = true;
                                    break;
                                }
                            };
                            if packet_length == 0 {
                                break;
                            }
                            let mut data_ptr: *mut u8 = std::ptr::null_mut();
                            let mut num_frames = 0u32;
                            let mut flags = 0u32;

                            if capture_client
                                .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                                .is_err()
                            {
                                device_invalidated = true;
                                break;
                            }

                            let silent = (flags & 2) != 0;
                            if !silent
                                && !data_ptr.is_null()
                                && num_frames > 0
                                && bytes_per_sample > 0
                                && channels > 0
                            {
                                let stride = channels * bytes_per_sample;
                                for frame in 0..num_frames as usize {
                                    let frame_offset = frame * stride;
                                    let mut sample_sum = 0.0f32;
                                    for ch in 0..channels {
                                        let sample_offset = frame_offset + ch * bytes_per_sample;
                                        let sample_f32: f32 = match (bytes_per_sample, is_float) {
                                            (4, true) => {
                                                *(data_ptr.add(sample_offset) as *const f32)
                                            }
                                            (4, false) => {
                                                (*(data_ptr.add(sample_offset) as *const i32) as f32)
                                                    / 2_147_483_648.0
                                            }
                                            (2, _) => {
                                                (*(data_ptr.add(sample_offset) as *const i16) as f32)
                                                    / 32768.0
                                            }
                                            _ => 0.0,
                                        };
                                        sample_sum += sample_f32;
                                    }
                                    let normalized = sample_sum / channels as f32;
                                    if buffer_pos < FFT_SIZE {
                                        let window = 0.5
                                            * (1.0
                                                - (2.0 * std::f32::consts::PI * buffer_pos as f32
                                                    / FFT_SIZE as f32)
                                                    .cos());
                                        fft_buffer[buffer_pos] = normalized * window;
                                        buffer_pos += 1;
                                    }
                                    if buffer_pos >= FFT_SIZE {
                                        // Run FFT on the windowed buffer
                                        for (i, &sample) in fft_buffer.iter().enumerate() {
                                            fft_input[i] =
                                                rustfft::num_complex::Complex::new(sample, 0.0);
                                        }
                                        fft.process(&mut fft_input);

                                        let band_ranges =
                                            [(1, 2), (2, 6), (6, 18), (18, 60), (60, 200)];
                                        let mut output = [0.0f32; NUM_BANDS];
                                        for (band_idx, &(bin_start, bin_end)) in
                                            band_ranges.iter().enumerate()
                                        {
                                            let mut total_mag = 0.0f32;
                                            let mut count = 0u32;
                                            let end = bin_end.min(FFT_SIZE / 2);
                                            if bin_start < end {
                                                for val in &fft_input[bin_start..end] {
                                                    total_mag += val.norm();
                                                    count += 1;
                                                }
                                            }
                                            let avg_mag = total_mag / count.max(1) as f32;
                                            let mut scaled_mag = avg_mag;
                                            let weighting = [1.2, 1.2, 1.5, 2.8, 5.0];
                                            scaled_mag *= weighting[band_idx];
                                            if scaled_mag > max_band_energies[band_idx] {
                                                max_band_energies[band_idx] = scaled_mag;
                                            } else {
                                                max_band_energies[band_idx] *= 0.99;
                                            }
                                            let target = (scaled_mag
                                                / max_band_energies[band_idx].max(0.12))
                                            .min(1.0)
                                            .powf(0.75);
                                            let is_rising = target > prev_values[band_idx];
                                            let smooth_factor = if is_rising { 0.10 } else { 0.20 };
                                            output[band_idx] = prev_values[band_idx]
                                                * smooth_factor
                                                + target * (1.0 - smooth_factor);
                                            output[band_idx] = output[band_idx].clamp(0.18, 1.0);
                                            prev_values[band_idx] = output[band_idx];
                                        }
                                        let now = std::time::Instant::now();
                                        if now.duration_since(last_emit_time) >= std::time::Duration::from_millis(45) {
                                            last_emit_time = now;
                                            let _ = app_handle.emit_to(
                                                "main",
                                                "audio-visualization",
                                                AudioVisualizationData {
                                                    frequencies: output.to_vec(),
                                                },
                                            );
                                        }
                                        buffer_pos = 0;
                                    }
                                }
                            }
                            let _ = capture_client.ReleaseBuffer(num_frames);
                        }

                        if device_invalidated {
                            return Err("Device invalidated".into());
                        }
                    }
                })();

                // Wait before retrying (increased to 2500ms to allow Windows to fully update default endpoint)
                std::thread::sleep(std::time::Duration::from_millis(2500));
            }
            // if com_initialized { CoUninitialize(); }
        }
    });
}

pub fn setup_system_worker(app_handle: AppHandle) -> Sender<SystemCommand> {
    let (tx, rx) = channel::<SystemCommand>();
    let handle_system = app_handle.clone();
    std::thread::spawn(move || {
        use base64::{engine::general_purpose, Engine as _};
        use windows::Media::Control::{
            GlobalSystemMediaTransportControlsSessionManager,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus,
        };
        use windows::Storage::Streams::DataReader;
        use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
        use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator};
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
        };

        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator = CoCreateInstance::<_, IMMDeviceEnumerator>(
                &windows::Win32::Media::Audio::MMDeviceEnumerator,
                None,
                CLSCTX_ALL,
            )
            .ok();
            let mut device = enumerator
                .as_ref()
                .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eConsole).ok());
            let mut audio_endpoint_volume: Option<IAudioEndpointVolume> = device
                .as_ref()
                .and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok());

            let mut current_device_id = String::new();
            if let Some(ref d) = device {
                if let Ok(id) = d.GetId() {
                    current_device_id = windows::core::PCWSTR::from_raw(id.0)
                        .to_string()
                        .unwrap_or_default();
                    CoTaskMemFree(Some(id.0 as *const _));
                }
            }

            let mut manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .and_then(|op| op.get())
                .ok();
            let mut last_processed_media = std::time::Instant::now();
            let mut last_device_check = std::time::Instant::now();
            #[allow(clippy::type_complexity)]
            let mut last_emitted_info: Option<(
                String,
                String,
                bool,
                bool,
                Option<String>,
                i64,
                i64,
            )> = None;
            let mut last_volume: f32 = -1.0;
            let mut last_muted: bool = false;

            // Only hide the native flyout when Zenith's matching overlay replaces it.
            let hide_osd = |overlay_key: &str| {
                if !overlay_enabled(&handle_system, overlay_key) {
                    return;
                }
                use windows::Win32::UI::WindowsAndMessaging::{FindWindowA, ShowWindow, SW_HIDE};
                let class1 = windows::core::PCSTR(c"NativeHWNDHost".as_ptr() as *const u8);
                if let Ok(hwnd1) = FindWindowA(class1, windows::core::PCSTR::null()) {
                    let _ = ShowWindow(hwnd1, SW_HIDE);
                }
            };

            loop {
                // Check for device change
                if last_device_check.elapsed().as_secs() >= 2 {
                    last_device_check = std::time::Instant::now();
                    if let Some(ref enum_ref) = enumerator {
                        if let Ok(new_device) = enum_ref.GetDefaultAudioEndpoint(eRender, eConsole)
                        {
                            if let Ok(id) = new_device.GetId() {
                                let new_id = windows::core::PCWSTR::from_raw(id.0)
                                    .to_string()
                                    .unwrap_or_default();
                                CoTaskMemFree(Some(id.0 as *const _));
                                if new_id != current_device_id || audio_endpoint_volume.is_none() {
                                    current_device_id = new_id;
                                    device = Some(new_device);
                                    audio_endpoint_volume = device.as_ref().and_then(|d| {
                                        d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
                                    });
                                    // Reset last_volume to force an update event
                                    last_volume = -1.0;
                                }
                            }
                        }
                    }
                }

                if manager.is_none() {
                    manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                        .and_then(|op| op.get())
                        .ok();
                }
                while let Ok(cmd) = rx.try_recv() {
                    // Only the volume commands need the audio endpoint. Media, brightness and
                    // visibility commands must keep working when there is no output device.
                    match (cmd, audio_endpoint_volume.as_ref()) {
                        (SystemCommand::SetVolume(volume), Some(aev)) => {
                            let _ = aev.SetMasterVolumeLevelScalar(
                                volume.clamp(0.0, 1.0),
                                std::ptr::null(),
                            );
                            if volume > 0.0 {
                                let _ = aev.SetMute(false, std::ptr::null());
                            }
                            hide_osd("zenith-volume-overlay-enabled");
                        }
                        (SystemCommand::SetVolume(_), None) => {}
                        (SystemCommand::MediaPlayPause, _) => {
                            if let Some(ref mgr) = manager {
                                if let Ok(session) = mgr.GetCurrentSession() {
                                    let _ = session.TryTogglePlayPauseAsync();
                                }
                            }
                        }
                        (SystemCommand::MediaNext, _) => {
                            if let Some(ref mgr) = manager {
                                if let Ok(session) = mgr.GetCurrentSession() {
                                    let _ = session.TrySkipNextAsync();
                                }
                            }
                        }
                        (SystemCommand::MediaPrevious, _) => {
                            if let Some(ref mgr) = manager {
                                if let Ok(session) = mgr.GetCurrentSession() {
                                    let _ = session.TrySkipPreviousAsync();
                                }
                            }
                        }
                        (SystemCommand::MediaSeek(position_ms), _) => {
                            if let Some(ref mgr) = manager {
                                if let Ok(session) = mgr.GetCurrentSession() {
                                    let ticks = position_ms * 10_000;
                                    let _ = session.TryChangePlaybackPositionAsync(ticks);
                                }
                            }
                        }
                        (SystemCommand::ToggleVisibility(visible), _) => {
                            let _ = handle_system.emit("visibility-change", visible);
                            if let Some(w) = handle_system.get_webview_window("bottom-corners") {
                                if visible {
                                    let _ = w.show();
                                } else {
                                    let _ = w.hide();
                                }
                            }
                        }
                    }
                }
                if let Some(ref aev) = audio_endpoint_volume {
                    if let (Ok(vol), Ok(muted)) = (aev.GetMasterVolumeLevelScalar(), aev.GetMute())
                    {
                        let is_muted: bool = muted.into();
                        if (vol - last_volume).abs() > 0.001 || is_muted != last_muted {
                            last_volume = vol;
                            last_muted = is_muted;
                            crate::state::CURRENT_VOLUME
                                .store((vol * 100.0) as u32, Ordering::Relaxed);
                            let _ = handle_system.emit(
                                "volume-change",
                                VolumeChangeEvent {
                                    volume: vol,
                                    is_muted,
                                },
                            );
                            hide_osd("zenith-volume-overlay-enabled");
                        }
                    }
                }
                if last_processed_media.elapsed().as_millis() >= 2000 {
                    last_processed_media = std::time::Instant::now();
                    let mut best_info: Option<MediaInfo> = None;
                    if let Some(ref mgr) = manager {
                        if let Ok(sessions) = mgr.GetSessions() {
                            for i in 0..sessions.Size().unwrap_or(0) {
                                if let Ok(session) = sessions.GetAt(i) {
                                    if let Ok(app_id) = session.SourceAppUserModelId() {
                                        let app_id_str = app_id.to_string().to_lowercase();
                                        if app_id_str.contains("zenith") {
                                            continue;
                                        }
                                    }
                                    let is_playing = session
										.GetPlaybackInfo()
										.ok()
										.and_then(|p| p.PlaybackStatus().ok())
										== Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
                                    if let Ok(props) =
                                        session.TryGetMediaPropertiesAsync().and_then(|op| op.get())
                                    {
                                        let title = props.Title().unwrap_or_default().to_string();
                                        let title_lower = title.to_lowercase();
                                        if title_lower.contains("zenith") || title_lower.contains("athan") {
                                            continue;
                                        }
                                        if !title.is_empty() {
                                            let artist =
                                                props.Artist().unwrap_or_default().to_string();
                                            if artist.to_lowercase().contains("zenith") {
                                                continue;
                                            }
                                            let mut artwork = None;
                                            let mut got_art_from_cache = false;
                                            if let Some((
                                                ref last_title,
                                                ref last_artist,
                                                _,
                                                _,
                                                ref last_art,
                                                _,
                                                _,
                                            )) = last_emitted_info
                                            {
                                                if last_title == &title && last_artist == &artist {
                                                    artwork = last_art
                                                        .as_ref()
                                                        .map(|art| vec![art.clone()]);
                                                    got_art_from_cache = true;
                                                }
                                            }

                                            if !got_art_from_cache {
                                                artwork = (|| -> Option<Vec<String>> {
                                                    let stream = props
                                                        .Thumbnail()
                                                        .ok()?
                                                        .OpenReadAsync()
                                                        .ok()?
                                                        .get()
                                                        .ok()?;
                                                    let content_type = stream
                                                        .ContentType()
                                                        .ok()?
                                                        .to_string()
                                                        .split(',')
                                                        .next()
                                                        .unwrap_or("image/jpeg")
                                                        .trim()
                                                        .to_string();
                                                    let reader =
                                                        DataReader::CreateDataReader(&stream)
                                                            .ok()?;
                                                    let mut all_bytes = Vec::new();
                                                    let chunk_size = 65536u32;
                                                    loop {
                                                        let loaded = reader
                                                            .LoadAsync(chunk_size)
                                                            .ok()?
                                                            .get()
                                                            .ok()?;
                                                        if loaded == 0 {
                                                            break;
                                                        }
                                                        let mut chunk = vec![0u8; loaded as usize];
                                                        reader.ReadBytes(&mut chunk).ok()?;
                                                        all_bytes.extend_from_slice(&chunk);
                                                    }
                                                    if all_bytes.is_empty() {
                                                        return None;
                                                    }
                                                    Some(vec![format!(
                                                        "data:{};base64,{}",
                                                        content_type,
                                                        general_purpose::STANDARD.encode(all_bytes)
                                                    )])
                                                })(
                                                );
                                            }

                                            // Extract timeline properties for progress bar
                                            let (position_ms, duration_ms, seek_enabled) = {
                                                let defaults = (0i64, 0i64, false);
                                                match session.GetTimelineProperties() {
                                                    Ok(timeline) => {
                                                        let start = timeline
                                                            .StartTime()
                                                            .map(|t| t.Duration / 10_000)
                                                            .unwrap_or(0);
                                                        let end = timeline
                                                            .EndTime()
                                                            .map(|t| t.Duration / 10_000)
                                                            .unwrap_or(0);
                                                        let pos = timeline
                                                            .Position()
                                                            .map(|t| t.Duration / 10_000)
                                                            .unwrap_or(0);
                                                        let dur = (end - start).max(0);
                                                        // If duration is 0 but position > 0, some players don't report start/end
                                                        // but still track position — use position as fallback duration indicator
                                                        let effective_dur =
                                                            if dur > 0 { dur } else { 0 };
                                                        // Check if seeking is supported
                                                        let seek = session
                                                            .GetPlaybackInfo()
                                                            .ok()
                                                            .and_then(|pi| pi.Controls().ok())
                                                            .map(|c| {
                                                                c.IsPlaybackPositionEnabled()
                                                                    .unwrap_or(false)
                                                            })
                                                            .unwrap_or(false);
                                                        (pos, effective_dur, seek)
                                                    }
                                                    Err(_) => defaults,
                                                }
                                            };

                                            let now_ms = std::time::SystemTime::now()
                                                .duration_since(std::time::UNIX_EPOCH)
                                                .map(|d| d.as_millis() as u64)
                                                .unwrap_or(0);
                                            let info = MediaInfo {
                                                title,
                                                artist,
                                                is_playing,
                                                has_media: true,
                                                artwork,
                                                position_ms,
                                                duration_ms,
                                                seek_enabled,
                                                position_updated_at: now_ms,
                                            };
                                            if is_playing {
                                                best_info = Some(info);
                                                break;
                                            } else if best_info.is_none() {
                                                best_info = Some(info);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let current = best_info.unwrap_or(MediaInfo {
                        title: "".into(),
                        artist: "".into(),
                        is_playing: false,
                        has_media: false,
                        artwork: None,
                        position_ms: 0,
                        duration_ms: 0,
                        seek_enabled: false,
                        position_updated_at: 0,
                    });
                    let art_str = current.artwork.as_ref().and_then(|a| a.first()).cloned();
                    if last_emitted_info.as_ref().is_none_or(|(t, a, p, h, art, pos, _dur)| {
                        t != &current.title || a != &current.artist || p != &current.is_playing || h != &current.has_media || art != &art_str ||
                        // For position: emit if >1s difference (avoid spamming on every poll)
                        (*pos - current.position_ms).abs() > 1000
                    }) {
                        let _ = handle_system.emit("media-update", current.clone());
                        ANY_MEDIA_PLAYING.store(current.is_playing, Ordering::Relaxed);
                        last_emitted_info = Some((current.title, current.artist, current.is_playing, current.has_media, art_str, current.position_ms, current.duration_ms));
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(64));
            }
        }
    });

    let handle_brightness = app_handle.clone();
    std::thread::spawn(move || {
        let com_lib = match COMLibrary::new() {
            Ok(lib) => lib,
            Err(_) => return,
        };
        let wmi_con = match WMIConnection::with_namespace_path("root\\WMI", com_lib) {
            Ok(con) => con,
            Err(_) => return,
        };
        let mut last_brightness = match wmi_con.query::<WmiMonitorBrightness>() {
            Ok(res) => res
                .first()
                .map(|b| b.current_brightness as u32)
                .unwrap_or(50),
            Err(_) => 50,
        };
        CURRENT_BRIGHTNESS.store(last_brightness, Ordering::Relaxed);
        // Brightness keys are handled by Windows or the firmware, so follow the
        // resulting changes as they happen; the overlay then appears at once.
        // Changes Zenith made itself (its slider) are skipped like the poll did.
        if let Ok(events) = wmi_con.raw_notification::<WmiMonitorBrightnessEvent>(
            "SELECT * FROM WmiMonitorBrightnessEvent",
        ) {
            for event in events {
                let Ok(event) = event else { break };
                let brightness = event.brightness as u32;
                if get_now_ms() - LAST_BRIGHTNESS_CHANGE.load(Ordering::Relaxed) < 2000
                    || brightness == last_brightness
                {
                    continue;
                }
                last_brightness = brightness;
                CURRENT_BRIGHTNESS.store(brightness, Ordering::Relaxed);
                let _ = handle_brightness
                    .emit("brightness-change", BrightnessChangeEvent { brightness });
            }
        }
        // Fall back to polling when the subscription is unavailable or ends.
        loop {
            if get_now_ms() - LAST_BRIGHTNESS_CHANGE.load(Ordering::Relaxed) < 2000 {
                std::thread::sleep(std::time::Duration::from_millis(500));
                continue;
            }
            if let Ok(results) = wmi_con.query::<WmiMonitorBrightness>() {
                if let Some(b) = results.first() {
                    let brightness = b.current_brightness as u32;
                    if brightness != last_brightness {
                        last_brightness = brightness;
                        CURRENT_BRIGHTNESS.store(brightness, Ordering::Relaxed);
                        let _ = handle_brightness
                            .emit("brightness-change", BrightnessChangeEvent { brightness });
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
    });

    let tx_clone = tx.clone();
    let handle_visibility = app_handle.clone();
    std::thread::spawn(move || {
        use windows::Win32::Foundation::{POINT, RECT};
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClientRect, GetForegroundWindow, GetWindowLongW, GetWindowRect, IsIconic, IsWindow,
            IsZoomed, GWL_STYLE, WS_CAPTION, WS_MAXIMIZE,
        };
        let mut last_visible = true;
        let mut last_dock_overlap: Option<bool> = None;
        let mut last_notch_overlap: Option<bool> = None;
        let mut notch_overlap_per_window: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        let mut dock_overlap_per_window: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        let mut dock_maximized_per_window: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        let mut last_dock_maximized: Option<bool> = None;
        let mut last_fg_maximized = false;
        let mut last_hwnd = HWND(std::ptr::null_mut());
        let mut last_emit = Instant::now();
        let mut is_known_shell = false;
        let my_process_id = std::process::id();
        let mut last_monitor_update = Instant::now() - Duration::from_secs(5);
        let mut cached_scale = 1.0f64;
        // Re-check the native flyout every ~1.5s: picks up setting changes and
        // a host window recreated by an Explorer restart.
        let mut osd_sync_ticks = 0u32;

        loop {
            if SHUTTING_DOWN.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(150));
                continue;
            }
            if MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            }
            unsafe {
                let now = Instant::now();
                if now.duration_since(last_monitor_update) > Duration::from_millis(1000) {
                    if let Some(m) = handle_visibility.primary_monitor().ok().flatten() {
                        cached_scale = m.scale_factor();
                        last_monitor_update = now;
                    }
                }
                use windows::Win32::Graphics::Gdi::{
                    GetMonitorInfoA, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
                };
                let mut hwnd = GetForegroundWindow();

                // Zenith's HUD and menus can briefly become the foreground
                // window while the user drags a control or right-clicks the
                // dock. Walking the Z-order from that window may select a
                // different app on every tick, making the smart dock flash.
                // Keep evaluating the last real foreground window until an
                // external app actually takes focus. Native popup menus use
                // the #32768 class and need the same treatment.
                let mut foreground_pid = 0u32;
                if !hwnd.is_invalid() {
                    GetWindowThreadProcessId(hwnd, Some(&mut foreground_pid));
                }
                if foreground_pid != 0 {
                    CURRENT_FOREGROUND_ELEVATED.store(is_pid_elevated(foreground_pid), Ordering::Relaxed);
                    let fg_exe = crate::utils::query_process_exe_name(foreground_pid)
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    let is_start_fg = matches!(
                        fg_exe.as_str(),
                        "startmenuexperiencehost.exe"
                            | "searchhost.exe"
                            | "searchapp.exe"
                            | "shellexperiencehost.exe"
                    );
                    CURRENT_START_MENU_OPEN.store(is_start_fg, Ordering::Relaxed);
                    if let Ok(mut guard) = CURRENT_FOREGROUND_EXE
                        .get_or_init(|| Mutex::new(String::new()))
                        .lock()
                    {
                        *guard = fg_exe;
                    }
                } else {
                    CURRENT_FOREGROUND_ELEVATED.store(false, Ordering::Relaxed);
                    CURRENT_START_MENU_OPEN.store(false, Ordering::Relaxed);
                    if let Ok(mut guard) = CURRENT_FOREGROUND_EXE
                        .get_or_init(|| Mutex::new(String::new()))
                        .lock()
                    {
                        guard.clear();
                    }
                }

                let mut foreground_class = [0u8; 256];
                let foreground_class_len = if hwnd.is_invalid() {
                    0
                } else {
                    windows::Win32::UI::WindowsAndMessaging::GetClassNameA(
                        hwnd,
                        &mut foreground_class,
                    )
                };
                let is_popup_menu = &foreground_class[..foreground_class_len as usize] == b"#32768";
                if (foreground_pid == my_process_id || is_popup_menu)
                    && !last_hwnd.is_invalid()
                    && IsWindow(Some(last_hwnd)).as_bool()
                    && IsWindowVisible(last_hwnd).as_bool()
                    && !IsIconic(last_hwnd).as_bool()
                {
                    hwnd = last_hwnd;
                }

                // Find the first meaningful window for overlap detection.
                // We skip Zenith windows, invisible windows, minimized windows, and 'cloaked' system ghosts.
                // On systems with many top-level shell/helper windows, the app can be
                // far down the Z-order. Keep a generous bound, but never treat the
                // unchecked window at the bound as a valid foreground window.
                let mut check_count = 0;
                let mut found_window = false;
                while !hwnd.is_invalid() && check_count < 512 {
                    let mut process_id = 0u32;
                    GetWindowThreadProcessId(hwnd, Some(&mut process_id));

                    let mut class_name = [0u8; 256];
                    let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameA(
                        hwnd,
                        &mut class_name,
                    );
                    let class_str = std::str::from_utf8(&class_name[..len as usize]).unwrap_or("");

                    let is_zenith = process_id == my_process_id
                        || class_str.contains("Zenith");
                    let is_popup_menu = class_str == "#32768";
                    let is_visible = IsWindowVisible(hwnd).as_bool();
                    let is_iconic = IsIconic(hwnd).as_bool();

                    let mut cloaked = 0u32;
                    let is_cloaked = DwmGetWindowAttribute(
                        hwnd,
                        windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
                        &mut cloaked as *mut _ as *mut _,
                        4,
                    )
                    .is_ok()
                        && cloaked != 0;

                    let mut rect = RECT::default();
                    let has_valid_rect = GetWindowRect(hwnd, &mut rect).is_ok()
                        && (rect.right - rect.left) > 0
                        && (rect.bottom - rect.top) > 0;

                    if is_zenith
                        || is_popup_menu
                        || !is_visible
                        || is_iconic
                        || is_cloaked
                        || !has_valid_rect
                    {
                        hwnd = windows::Win32::UI::WindowsAndMessaging::GetWindow(
                            hwnd,
                            windows::Win32::UI::WindowsAndMessaging::GW_HWNDNEXT,
                        )
                        .unwrap_or_default();
                        check_count += 1;
                    } else {
                        found_window = true;
                        break;
                    }
                }
                if !found_window {
                    hwnd = HWND(std::ptr::null_mut());
                }

                let mut should_overlap = false;
                let mut should_notch_overlap = false;
                let mut should_maximized = false;
                let mut current_is_fs = false;

                // Cheap check every tick: the foreground hwnd doesn't change when
                // the user clicks maximize, so without this the adaptive dock
                // would wait for the 3s fallback recompute to react.
                let fg_is_maximized = !hwnd.is_invalid() && IsZoomed(hwnd).as_bool();

                if !hwnd.is_invalid()
                    && (hwnd != last_hwnd
                        || fg_is_maximized != last_fg_maximized
                        || last_emit.elapsed() >= Duration::from_secs(3))
                {
                    last_hwnd = hwnd;
                    last_fg_maximized = fg_is_maximized;
                    let mut class_name = [0u8; 256];
                    let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameA(
                        hwnd,
                        &mut class_name,
                    );
                    let class_str = std::str::from_utf8(&class_name[..len as usize]).unwrap_or("");
                    let mut text = [0u16; 512];
                    let text_len =
                        windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut text);
                    let title = String::from_utf16_lossy(&text[..text_len as usize]);

                    let is_desktop = class_str == "Progman" || class_str == "WorkerW";
                    let is_start_class =
                        class_str == "Windows.UI.Core.CoreWindow" || class_str == "SimpleWindow";
                    let mut process_id = 0u32;
                    GetWindowThreadProcessId(hwnd, Some(&mut process_id));
                    let is_start = is_start_class
                        && ((title == "Start" || title == "Search")
                            || is_start_menu_process(process_id));
                    let is_shell = class_str == "Shell_TrayWnd"
                        || class_str == "Shell_SecondaryTrayWnd"
                        || is_start;

                    is_known_shell = is_desktop || is_shell;
                }

                if !hwnd.is_invalid() {
                    if is_known_shell {
                        should_overlap = false;
                        current_is_fs = false;
                        let shell_hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                        if let Ok(notch_hwnds) = crate::state::NOTCH_HWNDS.lock() {
                            for (label, hwnd_val) in notch_hwnds.iter() {
                                let notch_hwnd = HWND(*hwnd_val as *mut _);
                                let notch_hmon = MonitorFromWindow(notch_hwnd, MONITOR_DEFAULTTONEAREST);
                                if shell_hmon == notch_hmon {
                                    let prev = notch_overlap_per_window.get(label).copied();
                                    if prev != Some(false) || last_emit.elapsed() >= Duration::from_secs(3) {
                                        notch_overlap_per_window.insert(label.clone(), false);
                                        let _ = handle_visibility.emit_to(label, "notch-overlap", serde_json::json!({
                                            "target": label,
                                            "overlapped": false
                                        }));
                                    }
                                }
                            }
                        }
                        if let Ok(dock_hwnds) = crate::state::DOCK_HWNDS.lock() {
                            for (label, hwnd_val) in dock_hwnds.iter() {
                                let dock_hwnd = HWND(*hwnd_val as *mut _);
                                let dock_hmon = MonitorFromWindow(dock_hwnd, MONITOR_DEFAULTTONEAREST);
                                if shell_hmon == dock_hmon {
                                    let prev_ov = dock_overlap_per_window.get(label).copied();
                                    if prev_ov != Some(false) || last_emit.elapsed() >= Duration::from_secs(3) {
                                        dock_overlap_per_window.insert(label.clone(), false);
                                        let _ = handle_visibility.emit_to(label, "dock-overlap", serde_json::json!({
                                            "target": label,
                                            "overlapped": false
                                        }));
                                    }
                                    let prev_max = dock_maximized_per_window.get(label).copied();
                                    if prev_max != Some(false) || last_emit.elapsed() >= Duration::from_secs(3) {
                                        dock_maximized_per_window.insert(label.clone(), false);
                                        let _ = handle_visibility.emit_to(label, "dock-maximized", serde_json::json!({
                                            "target": label,
                                            "maximized": false
                                        }));
                                    }
                                }
                            }
                        }
                    } else {
                        // Current hwnd is now guaranteed to be visible, non-iconic and non-cloaked
                        use windows::Win32::UI::WindowsAndMessaging::{
                            GWL_EXSTYLE, WS_EX_TOOLWINDOW,
                        };
                        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;

                        let is_transient = (ex_style & WS_EX_TOOLWINDOW.0) != 0;

                        if !is_transient {
                            let mut rect = RECT::default();
                            let dwm_res = DwmGetWindowAttribute(
                                hwnd,
                                DWMWA_EXTENDED_FRAME_BOUNDS,
                                &mut rect as *mut _ as *mut _,
                                std::mem::size_of::<RECT>() as u32,
                            );
                            let has_rect =
                                dwm_res.is_ok() || GetWindowRect(hwnd, &mut rect).is_ok();

                            if has_rect {
                                let h_monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                                let mut mi = MONITORINFO {
                                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                                    ..Default::default()
                                };

                                if GetMonitorInfoA(h_monitor, &mut mi).as_bool() {
                                    let screen_rect = mi.rcMonitor;
                                    let is_primary = is_primary_monitor(mi.dwFlags);
                                    let is_maximized =
                                        IsZoomed(hwnd).as_bool() || (style & WS_MAXIMIZE.0) != 0;
                                    let is_maximized_standard =
                                        is_maximized && (style & WS_CAPTION.0) != 0;

                                    let mut is_client_fullscreen = false;
                                    let mut client_rect = RECT::default();
                                    if GetClientRect(hwnd, &mut client_rect).is_ok() {
                                        let mut top_left = POINT {
                                            x: client_rect.left,
                                            y: client_rect.top,
                                        };
                                        let mut bottom_right = POINT {
                                            x: client_rect.right,
                                            y: client_rect.bottom,
                                        };
                                        let _ = ClientToScreen(hwnd, &mut top_left);
                                        let _ = ClientToScreen(hwnd, &mut bottom_right);

                                        is_client_fullscreen = top_left.x <= screen_rect.left
                                            && top_left.y <= screen_rect.top
                                            && bottom_right.x >= screen_rect.right
                                            && bottom_right.y >= screen_rect.bottom;
                                    }

                                    let is_matches_screen = rect.left <= screen_rect.left
                                        && rect.top <= screen_rect.top
                                        && rect.right >= screen_rect.right
                                        && rect.bottom >= screen_rect.bottom;

                                    // Truly fullscreen means client covers screen, OR window matches screen but is not just a standard maximized window
                                    current_is_fs = is_primary
                                        && (is_client_fullscreen || is_matches_screen)
                                        && !is_maximized_standard;

                                    if is_primary && (current_is_fs || is_maximized) {
                                        should_overlap = true;
                                        should_notch_overlap = true;
                                        // Standard maximized windows leave the dock's
                                        // reserved strip empty on both sides, so the dock
                                        // can stretch to a full taskbar. True fullscreen
                                        // windows cover the screen and should not.
                                        should_maximized = is_maximized && !current_is_fs;
                                    } else if is_primary {
                                        should_overlap = false;
                                        if let Ok(dock_rect_lock) = DOCK_RECT.lock() {
                                            if let Some(dr) = *dock_rect_lock {
                                                let scale = cached_scale;
                                                let d_left = (dr.x as f64 * scale) as i32;
                                                let d_right =
                                                    d_left + (dr.width as f64 * scale) as i32;
                                                let res_h = (crate::utils::get_dock_reserved_logical_height(&handle_visibility) * (scale / cached_scale.max(0.1))) as i32;
                                                let trigger_y = screen_rect.bottom - res_h;

                                                if rect.left < d_right - 4
                                                    && rect.right > d_left + 4
                                                    && rect.bottom > trigger_y + 4
                                                {
                                                    should_overlap = true;
                                                }
                                            }
                                        }

                                        if let Ok(notch_rect_lock) = NOTCH_RECT.lock() {
                                            if let Some(nr) = *notch_rect_lock {
                                                let scale = cached_scale;
                                                let n_left = (nr.x as f64 * scale) as i32;
                                                let n_right =
                                                    n_left + (nr.width as f64 * scale) as i32;
                                                let res_h = (36.0 * scale) as i32;
                                                let trigger_y = screen_rect.top + res_h;

                                                if rect.left < n_right - 4
                                                    && rect.right > n_left + 4
                                                    && rect.top < trigger_y - 4
                                                {
                                                    should_notch_overlap = true;
                                                }
                                            }
                                        }
                                    }

                                    // Multi-monitor notch overlap: evaluate overlap per monitor
                                    if let Ok(notch_hwnds) = crate::state::NOTCH_HWNDS.lock() {
                                        for (label, hwnd_val) in notch_hwnds.iter() {
                                            let notch_hwnd = HWND(*hwnd_val as *mut _);
                                            let notch_hmon = MonitorFromWindow(notch_hwnd, MONITOR_DEFAULTTONEAREST);

                                            if h_monitor == notch_hmon {
                                                let mut this_notch_overlap = false;
                                                if is_maximized || is_matches_screen || is_client_fullscreen {
                                                    this_notch_overlap = true;
                                                } else {
                                                    let mut notch_win_rect = RECT::default();
                                                    let _ = GetWindowRect(notch_hwnd, &mut notch_win_rect);
                                                    let notch_scale = windows::Win32::UI::HiDpi::GetDpiForWindow(notch_hwnd) as f64 / 96.0;
                                                    let nr_opt = crate::state::NOTCH_RECTS
                                                        .lock()
                                                        .ok()
                                                        .and_then(|m| m.get(label).copied())
                                                        .or_else(|| NOTCH_RECT.lock().ok().and_then(|g| *g));

                                                    if let Some(nr) = nr_opt {
                                                        let n_left = notch_win_rect.left + (nr.x as f64 * notch_scale) as i32;
                                                        let n_right = n_left + (nr.width as f64 * notch_scale) as i32;
                                                        let res_h = (36.0 * notch_scale) as i32;
                                                        let trigger_y = screen_rect.top + res_h;

                                                        if rect.left < n_right - 4
                                                            && rect.right > n_left + 4
                                                            && rect.top < trigger_y - 4
                                                        {
                                                            this_notch_overlap = true;
                                                        }
                                                    }
                                                }

                                                let prev = notch_overlap_per_window.get(label).copied();
                                                if prev != Some(this_notch_overlap) || last_emit.elapsed() >= Duration::from_secs(3) {
                                                    notch_overlap_per_window.insert(label.clone(), this_notch_overlap);
                                                    let _ = handle_visibility.emit_to(label, "notch-overlap", serde_json::json!({
                                                        "target": label,
                                                        "overlapped": this_notch_overlap
                                                    }));
                                                    if label == "main" {
                                                        should_notch_overlap = this_notch_overlap;
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    // Multi-monitor dock overlap & maximized: evaluate per monitor
                                    if let Ok(dock_hwnds) = crate::state::DOCK_HWNDS.lock() {
                                        for (label, hwnd_val) in dock_hwnds.iter() {
                                            let dock_hwnd = HWND(*hwnd_val as *mut _);
                                            let dock_hmon = MonitorFromWindow(dock_hwnd, MONITOR_DEFAULTTONEAREST);
                                            if h_monitor != dock_hmon {
                                                continue;
                                            }
                                            let this_dock_visible = handle_visibility
                                                .get_webview_window(label)
                                                .is_some_and(|w| w.is_visible().unwrap_or(false));
                                            let this_is_fs =
                                                (is_client_fullscreen || is_matches_screen) && !is_maximized_standard;
                                            let this_dock_maximized = is_maximized && !this_is_fs;
                                            let mut this_dock_overlap = false;
                                            if this_dock_visible {
                                                if this_is_fs || is_maximized {
                                                    this_dock_overlap = true;
                                                } else {
                                                    let mut dock_win_rect = RECT::default();
                                                    let _ = GetWindowRect(dock_hwnd, &mut dock_win_rect);
                                                    let dock_scale = windows::Win32::UI::HiDpi::GetDpiForWindow(dock_hwnd) as f64 / 96.0;
                                                    let dr_opt = crate::state::DOCK_RECTS
                                                        .lock()
                                                        .ok()
                                                        .and_then(|m| m.get(label).copied())
                                                        .or_else(|| DOCK_RECT.lock().ok().and_then(|g| *g));
                                                    if let Some(dr) = dr_opt {
                                                        let res = (crate::utils::get_dock_reserved_logical_height(&handle_visibility) * dock_scale) as i32;
                                                        let d_left = dock_win_rect.left + (dr.x as f64 * dock_scale) as i32;
                                                        let d_top = dock_win_rect.top + (dr.y as f64 * dock_scale) as i32;
                                                        let d_right = d_left + (dr.width as f64 * dock_scale) as i32;
                                                        let d_bottom = d_top + (dr.height as f64 * dock_scale) as i32;
                                                        match crate::utils::dock_position(&handle_visibility) {
                                                            "left" => {
                                                                if rect.top < d_bottom - 4
                                                                    && rect.bottom > d_top + 4
                                                                    && rect.left < screen_rect.left + res - 4
                                                                {
                                                                    this_dock_overlap = true;
                                                                }
                                                            }
                                                            "right" => {
                                                                if rect.top < d_bottom - 4
                                                                    && rect.bottom > d_top + 4
                                                                    && rect.right > screen_rect.right - res + 4
                                                                {
                                                                    this_dock_overlap = true;
                                                                }
                                                            }
                                                            _ => {
                                                                let trigger_y = screen_rect.bottom - res;
                                                                if rect.left < d_right - 4
                                                                    && rect.right > d_left + 4
                                                                    && rect.bottom > trigger_y + 4
                                                                {
                                                                    this_dock_overlap = true;
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            let prev_ov = dock_overlap_per_window.get(label).copied();
                                            if prev_ov != Some(this_dock_overlap) || last_emit.elapsed() >= Duration::from_secs(3) {
                                                dock_overlap_per_window.insert(label.clone(), this_dock_overlap);
                                                let _ = handle_visibility.emit_to(label, "dock-overlap", serde_json::json!({
                                                    "target": label,
                                                    "overlapped": this_dock_overlap
                                                }));
                                            }
                                            let prev_max = dock_maximized_per_window.get(label).copied();
                                            if prev_max != Some(this_dock_maximized) || last_emit.elapsed() >= Duration::from_secs(3) {
                                                dock_maximized_per_window.insert(label.clone(), this_dock_maximized);
                                                let _ = handle_visibility.emit_to(label, "dock-maximized", serde_json::json!({
                                                    "target": label,
                                                    "maximized": this_dock_maximized
                                                }));
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            should_overlap = false;
                            current_is_fs = false;
                        }
                    }
                } else {
                    last_hwnd = hwnd;
                    should_overlap = false;
                    current_is_fs = false;
                    is_known_shell = false;
                }

                // Only report dock overlap when the dock window is actually visible.
                // On autostart, the overlap thread starts before init_dock shows the window,
                // and without this guard it emits dock-overlap:true which hides the dock
                // right after init_dock emits dock-overlap:false.
                let dock_visible = handle_visibility
                    .get_webview_window("dock")
                    .is_some_and(|w| w.is_visible().unwrap_or(false));
                let effective_dock_overlap = should_overlap && dock_visible;

                // Update overlap state
                CURRENT_DOCK_OVERLAP.store(
                    if effective_dock_overlap { 1 } else { 0 },
                    Ordering::Relaxed,
                );
                CURRENT_NOTCH_OVERLAP
                    .store(if should_notch_overlap { 1 } else { 0 }, Ordering::Relaxed);
                CURRENT_FOREGROUND_FULLSCREEN.store(current_is_fs, Ordering::Relaxed);

                let no_dock_hwnds = crate::state::DOCK_HWNDS
                    .lock()
                    .map(|g| g.is_empty())
                    .unwrap_or(true);
                let periodic_emit = last_emit.elapsed() >= Duration::from_secs(3);
                if no_dock_hwnds && (Some(effective_dock_overlap) != last_dock_overlap || periodic_emit) {
                    let _ = handle_visibility.emit("dock-overlap", effective_dock_overlap);
                    last_dock_overlap = Some(effective_dock_overlap);
                }

                let no_notch_hwnds = crate::state::NOTCH_HWNDS
                    .lock()
                    .map(|g| g.is_empty())
                    .unwrap_or(true);
                if no_notch_hwnds && (Some(should_notch_overlap) != last_notch_overlap || periodic_emit) {
                    let _ = handle_visibility.emit("notch-overlap", should_notch_overlap);
                    last_notch_overlap = Some(should_notch_overlap);
                }
                // Adaptive dock signal: a standard maximized foreground window.
                // Unlike dock-overlap this is not guarded by dock visibility, so
                // init_dock can emit the current value when the dock is enabled.
                CURRENT_FOREGROUND_MAXIMIZED.store(should_maximized, Ordering::Relaxed);
                if no_dock_hwnds && (Some(should_maximized) != last_dock_maximized || periodic_emit) {
                    let _ = handle_visibility.emit("dock-maximized", should_maximized);
                    last_dock_maximized = Some(should_maximized);
                }
                if periodic_emit {
                    last_emit = Instant::now();
                }

                // Update full-screen visibility (hides TopBar/Corners)
                if current_is_fs && last_visible {
                    let _ = tx_clone.send(SystemCommand::ToggleVisibility(false));
                    last_visible = false;
                } else if !current_is_fs && !last_visible {
                    let _ = tx_clone.send(SystemCommand::ToggleVisibility(true));
                    last_visible = true;
                }

                osd_sync_ticks += 1;
                if osd_sync_ticks >= 10 {
                    osd_sync_ticks = 0;
                    sync_native_osd(&handle_visibility);
                }

                // Enforce native taskbar hiding (periodic check)
                if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
                    && (refresh_taskbar_owner() || any_native_taskbar_visible())
                {
                    set_taskbar_visibility(false, false);
                }
            }

            // Capture UI state is event-driven: WinEvent callbacks set the
            // recheck flag on top-level window show/hide/destroy and foreground
            // changes, so the scan below only runs when something changed
            // (throttled to coalesce bursts of window events).
            let scan_now = now_ms();
            if CAPTURE_RECHECK.load(Ordering::Relaxed)
                && scan_now - CAPTURE_LAST_SCAN_MS.load(Ordering::Relaxed) >= 400
            {
                CAPTURE_RECHECK.store(false, Ordering::Relaxed);
                CAPTURE_LAST_SCAN_MS.store(scan_now, Ordering::Relaxed);
                let active = is_capture_ui_present();
                if active != CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) {
                    CAPTURE_UI_ACTIVE.store(active, Ordering::Relaxed);
                    apply_capture_ui_state(&handle_visibility, active);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    });

    tx
}

fn set_physical_monitors_brightness(brightness: u32) {
    unsafe {
        use windows::core::BOOL;
        use windows::Win32::Foundation::{LPARAM, RECT};
        use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};

        unsafe extern "system" fn monitor_enum_proc(
            hmonitor: HMONITOR,
            _: HDC,
            _: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let brightness = lparam.0 as u32;
            #[repr(C)]
            #[derive(Clone, Copy)]
            struct PHYSICAL_MONITOR {
                h_physical_monitor: usize,
                sz_physical_monitor_description: [u16; 128],
            }
            #[link(name = "dxva2")]
            extern "system" {
                fn GetNumberOfPhysicalMonitorsFromHMONITOR(
                    hMonitor: HMONITOR,
                    pdwNumberOfPhysicalMonitors: *mut u32,
                ) -> BOOL;
                fn GetPhysicalMonitorsFromHMONITOR(
                    hMonitor: HMONITOR,
                    dwPhysicalMonitorArraySize: u32,
                    pPhysicalMonitorArray: *mut PHYSICAL_MONITOR,
                ) -> BOOL;
                fn DestroyPhysicalMonitors(
                    dwPhysicalMonitorArraySize: u32,
                    pPhysicalMonitorArray: *mut PHYSICAL_MONITOR,
                ) -> BOOL;
                fn SetMonitorBrightness(hMonitor: usize, dwNewBrightness: u32) -> BOOL;
            }

            let mut count = 0u32;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count).as_bool() && count > 0
            {
                let mut monitors = vec![std::mem::zeroed::<PHYSICAL_MONITOR>(); count as usize];
                if GetPhysicalMonitorsFromHMONITOR(hmonitor, count, monitors.as_mut_ptr()).as_bool()
                {
                    for mon in &monitors {
                        if mon.h_physical_monitor != 0 {
                            let _ = SetMonitorBrightness(mon.h_physical_monitor, brightness);
                        }
                    }
                    let _ = DestroyPhysicalMonitors(count, monitors.as_mut_ptr());
                }
            }
            true.into()
        }

        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(monitor_enum_proc),
            LPARAM(brightness as isize),
        );
    }
}

/// Explorer-owned windows that host the Windows 11 volume/brightness flyout.
/// The flyout lives in a small, non-activating `XamlExplorerHostIslandWindow`;
/// the same class also hosts full-screen surfaces (Alt+Tab, Task View), which
/// the size check excludes.
fn native_osd_windows() -> Vec<HWND> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowA, FindWindowExW, GetSystemMetrics, GetWindowRect, SM_CXSCREEN, SM_CYSCREEN,
        WS_EX_NOACTIVATE,
    };
    let mut found = Vec::new();
    unsafe {
        let tray_class = windows::core::PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8);
        let Ok(tray) = FindWindowA(tray_class, windows::core::PCSTR::null()) else {
            return found;
        };
        let mut explorer_pid = 0u32;
        GetWindowThreadProcessId(tray, Some(&mut explorer_pid));
        let (screen_w, screen_h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));

        let mut after: Option<HWND> = None;
        while let Ok(hwnd) = FindWindowExW(
            None,
            after,
            windows::core::w!("XamlExplorerHostIslandWindow"),
            windows::core::PCWSTR::null(),
        ) {
            after = Some(hwnd);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let mut rect = RECT::default();
            let small = GetWindowRect(hwnd, &mut rect).is_ok()
                && (rect.right - rect.left) < screen_w / 2
                && (rect.bottom - rect.top) < screen_h / 2;
            if pid == explorer_pid && (ex_style & WS_EX_NOACTIVATE.0) != 0 && small {
                found.push(hwnd);
            }
        }
    }
    found
}

/// Laptop brightness keys bypass input hooks (the firmware changes brightness
/// and notifies the display driver directly), so unlike the volume keys they
/// cannot be swallowed to keep Windows from drawing its own flyout. While
/// Zenith's overlay replaces it, the flyout host is kept fully transparent and
/// click-through instead; Explorer may still show it, but nothing is visible.
pub fn set_native_osd_suppressed(suppress: bool) {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetLayeredWindowAttributes, SetLayeredWindowAttributes, SetWindowLongW, LWA_ALPHA,
        WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };
    for hwnd in native_osd_windows() {
        unsafe {
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let mut alpha = 255u8;
            // Explorer never makes this window layered itself, so a layered
            // window at alpha 0 is Zenith's doing, including from a crashed run.
            let suppressed = (ex_style & WS_EX_LAYERED.0) != 0
                && GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), None).is_ok()
                && alpha == 0;
            if suppress && !suppressed {
                SetWindowLongW(
                    hwnd,
                    GWL_EXSTYLE,
                    (ex_style | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as i32,
                );
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
            } else if !suppress && suppressed {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                SetWindowLongW(
                    hwnd,
                    GWL_EXSTYLE,
                    (ex_style & !(WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)) as i32,
                );
            }
        }
    }
}

/// The volume and brightness flyouts share one host window, so it is only
/// suppressed while Zenith replaces both. With either overlay turned off, the
/// user asked for the native flyout and it must stay visible.
fn sync_native_osd(app_handle: &AppHandle) {
    let enabled = |key: &str| {
        get_setting_str(app_handle, key)
            .map(|v| v != "false")
            .unwrap_or(true)
    };
    set_native_osd_suppressed(
        enabled("zenith-brightness-overlay-enabled") && enabled("zenith-volume-overlay-enabled"),
    );
}

pub fn setup_brightness_worker() {
    let (tx, rx) = channel::<u32>();
    let _ = BRIGHTNESS_SENDER.set(tx);
    std::thread::spawn(move || unsafe {
        // Direct WMI COM + DXVA2 implementation (zero child processes spawned).
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_ALL,
            COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
        };
        use windows::Win32::System::Variant::{VariantClear, VARENUM, VARIANT};
        use windows::Win32::System::Wmi::{
            IWbemClassObject, IWbemLocator, WbemLocator, WBEM_GENERIC_FLAG_TYPE,
        };

        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

        let locator: IWbemLocator = match CoCreateInstance(&WbemLocator, None, CLSCTX_ALL) {
            Ok(l) => l,
            Err(_) => {
                CoUninitialize();
                return;
            }
        };
        let ns = windows::core::BSTR::from("root\\WMI");
        let empty_bstr = windows::core::BSTR::new();
        let services = match locator.ConnectServer(
            &ns,
            &empty_bstr,
            &empty_bstr,
            &empty_bstr,
            0,
            &empty_bstr,
            None,
        ) {
            Ok(s) => s,
            Err(_) => {
                CoUninitialize();
                return;
            }
        };

        // Without impersonation on the proxy, WMI rejects the query with
        // WBEM_E_ACCESS_DENIED whenever process-wide COM security was not
        // initialized for it, so every write was silently dropped.
        // 10 = RPC_C_AUTHN_WINNT, 0 = RPC_C_AUTHZ_NONE (Win32_System_Rpc is not enabled).
        let _ = CoSetProxyBlanket(
            &services,
            10,
            0,
            windows::core::PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );

        // GetMethod only works on the class definition; on an instance it
        // fails with WBEM_E_ILLEGAL_OPERATION. Resolve the input signature once.
        let set_brightness_params = {
            let mut class_def: Option<IWbemClassObject> = None;
            let mut in_cls: Option<IWbemClassObject> = None;
            if services
                .GetObject(
                    &windows::core::BSTR::from("WmiMonitorBrightnessMethods"),
                    WBEM_GENERIC_FLAG_TYPE(0),
                    None,
                    Some(&mut class_def),
                    None,
                )
                .is_ok()
            {
                if let Some(ref class_def) = class_def {
                    let _ = class_def.GetMethod(
                        windows::core::w!("WmiSetBrightness"),
                        0i32,
                        &mut in_cls,
                        std::ptr::null_mut(),
                    );
                }
            }
            in_cls
        };

        while let Ok(mut brightness) = rx.recv() {
            // A slider drag queues a value per input event, and each write is
            // slow (WMI plus DDC/CI per monitor). Only the latest value matters.
            while let Ok(newer) = rx.try_recv() {
                brightness = newer;
            }
            let brightness = brightness.min(100);
            // 1. Laptop internal panel via WMI WmiMonitorBrightnessMethods
            let wql = windows::core::BSTR::from("WQL");
            let q = windows::core::BSTR::from("SELECT * FROM WmiMonitorBrightnessMethods");
            if let Ok(enum_obj) = services.ExecQuery(&wql, &q, WBEM_GENERIC_FLAG_TYPE(0), None) {
                let mut row = [None::<IWbemClassObject>; 1];
                let mut returned = 0u32;
                while enum_obj.Next(-1i32, &mut row, &mut returned).is_ok() && returned > 0 {
                    if let Some(obj) = row[0].take() {
                        let mut var = VARIANT::default();
                        if obj
                            .Get(windows::core::w!("__RELPATH"), 0i32, &mut var, None, None)
                            .is_ok()
                        {
                            let relpath_str = var.Anonymous.Anonymous.Anonymous.bstrVal.to_string();
                            let _ = VariantClear(&mut var);
                            if !relpath_str.is_empty() {
                                let obj_path = windows::core::BSTR::from(relpath_str.as_str());
                                let method_name = windows::core::BSTR::from("WmiSetBrightness");

                                if let Some(ref in_cls) = set_brightness_params {
                                    if let Ok(in_params) = in_cls.SpawnInstance(0i32) {
                                        let mut b_var = VARIANT::default();
                                        let b_anon = &mut b_var.Anonymous.Anonymous;
                                        b_anon.vt = VARENUM(17); // VT_UI1
                                        b_anon.Anonymous.bVal = brightness as u8;
                                        let _ = in_params.Put(
                                            windows::core::w!("Brightness"),
                                            0i32,
                                            &b_var,
                                            0,
                                        );

                                        let mut t_var = VARIANT::default();
                                        let t_anon = &mut t_var.Anonymous.Anonymous;
                                        t_anon.vt = VARENUM(3); // VT_I4
                                        t_anon.Anonymous.lVal = 0i32;
                                        let _ = in_params.Put(
                                            windows::core::w!("Timeout"),
                                            0i32,
                                            &t_var,
                                            0,
                                        );

                                        let _ = services.ExecMethod(
                                            &obj_path,
                                            &method_name,
                                            WBEM_GENERIC_FLAG_TYPE(0),
                                            None,
                                            Some(&in_params),
                                            None,
                                            None,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 2. Desktop external monitor via Physical Monitor API (DXVA2 DDC/CI)
            set_physical_monitors_brightness(brightness);
        }
        CoUninitialize();
    });
}

static MOUSE_HOOK_UPDATES: OnceLock<SyncSender<()>> = OnceLock::new();
static MOUSE_HOOK_CURSOR: AtomicI64 = AtomicI64::new(0);
static MOUSE_HOOK_LAST_EVENT_MS: AtomicI64 = AtomicI64::new(0);
static MH_LAST_MAIN_IGNORE: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_DOCK_IGNORE: AtomicI32 = AtomicI32::new(-1);
pub static MH_LAST_OV_IGNORE: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_TOP_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_LEFT_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_RIGHT_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_OVERLAY_CYCLE_KEY_DOWN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MH_LEFT_EXPIRY_MS: AtomicI64 = AtomicI64::new(0);
static MH_RIGHT_EXPIRY_MS: AtomicI64 = AtomicI64::new(0);
static MH_LAST_MONITOR_UPDATE_MS: AtomicI64 = AtomicI64::new(0);
static MH_CACHED_MON_POS: Mutex<Option<(i32, i32)>> = Mutex::new(None);
static MH_CACHED_MON_SIZE: Mutex<Option<(u32, u32)>> = Mutex::new(None);
static CAPTURE_UI_ACTIVE: AtomicBool = AtomicBool::new(false);
static CAPTURE_RECHECK: AtomicBool = AtomicBool::new(true);
static CAPTURE_LAST_SCAN_MS: AtomicI64 = AtomicI64::new(0);

/// Recognizes the native Start/Search surface by its host process. Its window
/// title is localized, so title-only checks make Smart dock overlap detection
/// hide the dock on non-English Windows.
fn is_start_menu_process(process_id: u32) -> bool {
    if process_id == 0 {
        return false;
    }
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) else {
            return false;
        };
        let mut buffer = [0u16; 512];
        let mut length = buffer.len() as u32;
        let found = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
        .is_ok()
            && is_start_menu_process_path(&String::from_utf16_lossy(&buffer[..length as usize]));
        let _ = CloseHandle(process);
        found
    }
}

fn is_start_menu_process_path(path: &str) -> bool {
    let name = Path::new(path).file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| {
        name.eq_ignore_ascii_case("StartMenuExperienceHost.exe")
            || name.eq_ignore_ascii_case("SearchHost.exe")
    })
}

fn is_primary_monitor(flags: u32) -> bool {
    const PRIMARY_MONITOR_FLAG: u32 = 1;
    flags & PRIMARY_MONITOR_FLAG != 0
}

/// Hover-intent ("pressure") gate for the top edge. Contact with the top band
/// only starts a dwell clock; the edge is armed — and only then peeks the notch
/// or claims cursor input — after the cursor has rested in the band for the
/// configured delay. A pass-through to a maximized window's tab/title-bar
/// controls never arms it. The delay is user-tunable via
/// `zenith-notch-edge-delay` (ms); `0` restores the old instant behavior.
const TOP_EDGE_BAND_PX: f64 = 8.0;
const TOP_EDGE_DWELL_MS: i64 = 200;
/// The mouse hook only fires on WM_MOUSEMOVE, so a pending dwell is completed
/// by a watchdog that re-checks at this cadence.
const TOP_EDGE_POLL_MS: u64 = 40;
static MH_TOP_EDGE_ENTER_MS: AtomicI64 = AtomicI64::new(0);
static MH_TOP_EDGE_ARMED: AtomicBool = AtomicBool::new(false);

/// Hover-intent ("pressure") gate for the bottom edge, the dock-side mirror of
/// the top-edge gate. Contact with the bottom band only starts a dwell clock;
/// the edge is armed — and only then reveals the dock or claims cursor input —
/// after the cursor has rested in the band for the configured delay. A
/// pass-through along the bottom strip never arms it. The delay is user-tunable
/// via `zenith-dock-edge-delay` (ms); `0` restores the old instant behavior.
const BOTTOM_EDGE_BAND_PX: f64 = 8.0;
const BOTTOM_EDGE_DWELL_MS: i64 = 200;
/// The mouse hook only fires on WM_MOUSEMOVE, so a pending dwell is completed
/// by a watchdog that re-checks at this cadence.
const BOTTOM_EDGE_POLL_MS: u64 = 20;
static MH_DOCK_EDGE_ENTER_MS: AtomicI64 = AtomicI64::new(0);
static MH_DOCK_EDGE_ARMED: AtomicBool = AtomicBool::new(false);

/// Physical bounds `(x, y, width, height)` of the expanded per-app volume
/// mixer (notch + panel), if it is open. The frontend reports the card in
/// overlay CSS pixels; scale and monitor offset convert it to virtual-desktop
/// coordinates.
fn volume_mixer_physical_rect_for(_app: &AppHandle) -> Option<(i32, i32, i32, i32)> {
    let (x, y, width, height) = (*crate::state::VOLUME_MIXER_RECT.lock().ok()?)?;
    let overlay_hwnd = crate::state::OVERLAY_HWND.load(Ordering::Relaxed);
    if overlay_hwnd == 0 {
        return None;
    }
    let hwnd = HWND(overlay_hwnd as *mut _);
    let hmon = unsafe { windows::Win32::Graphics::Gdi::MonitorFromWindow(hwnd, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST) };
    let mut mon_info = windows::Win32::Graphics::Gdi::MONITORINFO {
        cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
        ..Default::default()
    };
    let mon_ok = unsafe { windows::Win32::Graphics::Gdi::GetMonitorInfoW(hmon, &mut mon_info) }.as_bool();
    let (pos_x, pos_y) = if mon_ok {
        (mon_info.rcMonitor.left, mon_info.rcMonitor.top)
    } else {
        (0, 0)
    };
    let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as f64 / 96.0 };
    Some((
        pos_x + (x * scale) as i32,
        pos_y + (y * scale) as i32,
        (width * scale) as i32,
        (height * scale) as i32,
    ))
}

/// The mouse hook only runs on mouse movement, so a cursor that stops just
/// outside the mixer would leave it open indefinitely. This watchdog re-checks
/// the position and closes the card as soon as the cursor is off it.
fn setup_volume_mixer_watchdog(app_handle: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(200));
        if SHUTTING_DOWN.load(Ordering::Relaxed) {
            continue;
        }
        let Some((rx, ry, rw, rh)) = volume_mixer_physical_rect_for(&app_handle) else {
            continue;
        };
        let mut pt = windows::Win32::Foundation::POINT::default();
        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) }.is_err() {
            continue;
        }
        let inside = pt.x >= rx && pt.x <= rx + rw && pt.y >= ry && pt.y <= ry + rh;
        if inside {
            continue;
        }
        let at_left_edge = {
            let cached_pos = MH_CACHED_MON_POS.lock().ok().and_then(|g| *g);
            let cached_size = MH_CACHED_MON_SIZE.lock().ok().and_then(|g| *g);
            let mon_bounds = match (cached_pos, cached_size) {
                (Some((mx, my)), Some((mw, mh))) => Some((mx, my, mh as i32, mw)),
                _ => app_handle.primary_monitor().ok().flatten().map(|m| {
                    let p = m.position();
                    let s = m.size();
                    (p.x, p.y, s.height as i32, s.width)
                }),
            };
            mon_bounds.is_some_and(|(mx, my, mh, _)| {
                is_at_monitor_left_edge(pt.x, pt.y, mx, my, mh, 8)
            })
        };
        if !at_left_edge && MH_LAST_LEFT_EDGE_HOVER.swap(0, Ordering::Relaxed) != 0 {
            MH_LEFT_EXPIRY_MS.store(0, Ordering::Relaxed);
            let _ = app_handle.emit("volume-edge-hover", false);
        }
    });
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Re-runs notch hit-testing immediately. Called when the frontend's hover
/// flag changes so edge-hover state cannot go stale while the cursor is
/// stationary — a native drag-out ends with the pointer outside the notch but
/// the webview never saw it leave.
pub fn refresh_main_interaction(app_handle: &AppHandle) {
    let mut pt = windows::Win32::Foundation::POINT::default();
    if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) }.is_err() {
        return;
    }
    let fg_fs = CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed);
    update_main_interaction(app_handle, pt, now_ms(), fg_fs);
}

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
        if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
            {
                let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
                let name = path.rsplit('\\').next().unwrap_or("");
                if name == "snippingtool.exe"
                    || name == "screenclippinghost.exe"
                    || name == "screensketch.exe"
                {
                    *found = true;
                }
            }
            let _ = CloseHandle(handle);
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

fn is_capture_ui_present() -> bool {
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

fn apply_capture_ui_state(app: &AppHandle, active: bool) {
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

const PASSTHROUGH_MAX_MS: i64 = 250;
const PASSTHROUGH_SLOP_PX: i32 = 6;
const HOLD_TRIGGER_DELAY_MS: i64 = 150;
const HOLD_SLOP_PX: i32 = 8;
const CLICK_HOLD_MS: i64 = 400;
const CLICK_DRAG_PX: i32 = 30;
const SYNTHETIC_TAG: usize = 0x524F_5659;

static MOUSE_HOOK_APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static MOUSE_RADIAL_RECORDING: AtomicBool = AtomicBool::new(false);
pub static MOUSE_RADIAL_MENU_OPEN: AtomicBool = AtomicBool::new(false);
static MOUSE_RADIAL_HOLD_ARMED: AtomicBool = AtomicBool::new(false);
static MOUSE_RADIAL_DOWN_TIME: AtomicI64 = AtomicI64::new(0);
static MOUSE_RADIAL_DOWN_POINT: AtomicI64 = AtomicI64::new(0);
static MOUSE_RADIAL_CLICK_ARMED: AtomicBool = AtomicBool::new(false);
static MOUSE_RADIAL_CLICK_INJECTED: AtomicU32 = AtomicU32::new(0);
static MOUSE_RADIAL_ARMED_BTN: AtomicU32 = AtomicU32::new(0);
static RADIAL_MON_ORIGIN_X: AtomicI32 = AtomicI32::new(0);
static RADIAL_MON_ORIGIN_Y: AtomicI32 = AtomicI32::new(0);
static RADIAL_MON_SCALE_MILLI: AtomicI32 = AtomicI32::new(1000);
static LAST_RADIAL_EMIT_CURSOR: AtomicI64 = AtomicI64::new(-1);

static CONVERTER_DRAG_ARMED: AtomicBool = AtomicBool::new(false);
static CONVERTER_DRAG_TRIGGERED: AtomicBool = AtomicBool::new(false);
static CONVERTER_DRAG_BUTTON: AtomicU32 = AtomicU32::new(0);
static CONVERTER_DRAG_DOWN_POINT: AtomicI64 = AtomicI64::new(0);
static CONVERTER_DRAG_DOWN_TIME: AtomicI64 = AtomicI64::new(0);
static CONVERTER_DRAG_ATTEMPT_ID: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

fn is_vk_down(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe {
        (windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk.0 as i32) as u16
            & 0x8000)
            != 0
    }
}

fn is_converter_trigger_held(
    trigger: crate::converter::ConverterTriggerKey,
    drag_btn: u32,
) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT};
    match trigger {
        crate::converter::ConverterTriggerKey::Ctrl => drag_btn == 1 && is_vk_down(VK_CONTROL),
        crate::converter::ConverterTriggerKey::Alt => drag_btn == 1 && is_vk_down(VK_MENU),
        crate::converter::ConverterTriggerKey::Shift => drag_btn == 1 && is_vk_down(VK_SHIFT),
        crate::converter::ConverterTriggerKey::RightDrag => drag_btn == 2,
    }
}

pub(crate) fn is_point_over_notch_window(pt: windows::Win32::Foundation::POINT) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetWindowRect, IsWindowVisible, WindowFromPoint, GA_ROOT,
    };

    let notch_hwnds = crate::state::NOTCH_HWNDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    unsafe {
        let pt_hwnd = WindowFromPoint(pt);
        if !pt_hwnd.0.is_null() {
            let root = GetAncestor(pt_hwnd, GA_ROOT);
            let check = if !root.0.is_null() { root } else { pt_hwnd };
            if notch_hwnds.iter().any(|(_, h)| *h == check.0 as isize) {
                return true;
            }
        }
    }

    let notch_rects = crate::state::NOTCH_RECTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let fallback_rect = *crate::state::NOTCH_RECT
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    for (label, hwnd_val) in notch_hwnds {
        let hwnd = HWND(hwnd_val as *mut _);
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            continue;
        }
        let mut win_rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut win_rect) }.is_err() {
            continue;
        }
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let scale = if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 };
        let nr_opt = notch_rects.get(&label).copied().or(fallback_rect);

        if let Some(r) = nr_opt {
            if r.width <= 0 || r.height <= 0 {
                continue;
            }
            let pad_x = (50.0 * scale) as i32;
            let pad_y_bottom = (8.0 * scale) as i32;
            let hyst = (15.0 * scale) as i32;
            let rx = win_rect.left + (r.x as f64 * scale) as i32 - pad_x - hyst;
            let rw = (r.width as f64 * scale) as i32 + (pad_x * 2) + (hyst * 2);
            let ry_top = win_rect.top;
            let ry_bottom = win_rect.top
                + (r.y.max(0) as f64 * scale) as i32
                + (r.height as f64 * scale) as i32
                + pad_y_bottom
                + hyst;

            if pt.x >= rx && pt.x <= (rx + rw) && pt.y >= ry_top && pt.y <= ry_bottom {
                return true;
            }
        }
    }
    false
}

fn process_name_for_pid(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let res = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        if res.is_ok() {
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
        } else {
            None
        }
    }
}

fn inspect_converter_source_at_point(
    pt: windows::Win32::Foundation::POINT,
    browser_drag_enabled: bool,
) -> (bool, bool) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetClassNameA, GetForegroundWindow, WindowFromPoint, GA_ROOT,
    };

    if is_point_over_notch_window(pt) {
        return (false, false);
    }

    unsafe {
        let raw_hwnd = WindowFromPoint(pt);
        let target_hwnd = if !raw_hwnd.0.is_null() {
            let root = GetAncestor(raw_hwnd, GA_ROOT);
            if !root.0.is_null() { root } else { raw_hwnd }
        } else {
            GetForegroundWindow()
        };
        if target_hwnd.0.is_null() {
            return (false, false);
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(target_hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return (false, false);
        }

        let mut class_buf = [0u8; 128];
        let class_len = GetClassNameA(target_hwnd, &mut class_buf);
        let class_str = if class_len > 0 {
            std::str::from_utf8(&class_buf[..class_len as usize]).ok()
        } else {
            None
        };

        let proc_name = process_name_for_pid(pid);
        let valid = crate::converter::is_converter_drag_source(
            class_str,
            proc_name.as_deref(),
            browser_drag_enabled,
        );
        let is_browser = valid
            && browser_drag_enabled
            && crate::converter::is_converter_browser_process(proc_name.as_deref());
        (valid, is_browser)
    }
}

/// Fast-path WH_MOUSE_LL button-down recording: stores only coordinates, button, and
/// light atomic flags without calling WindowFromPoint/OpenProcess/QueryFullProcessImageNameW.
fn arm_converter_drag_if_eligible(message: u32, pt: windows::Win32::Foundation::POINT) {
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONDBLCLK: u32 = 0x0206;

    let btn_num = if message == WM_LBUTTONDOWN || message == WM_LBUTTONDBLCLK {
        1u32
    } else if message == WM_RBUTTONDOWN || message == WM_RBUTTONDBLCLK {
        2u32
    } else {
        return;
    };

    if SHUTTING_DOWN.load(Ordering::Relaxed)
        || MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
        || MOUSE_RADIAL_RECORDING.load(Ordering::Relaxed)
        || CAPTURE_UI_ACTIVE.load(Ordering::Relaxed)
        || OVERLAY_IN_SPLASH.load(Ordering::Relaxed)
        || crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed)
    {
        return;
    }

    let cfg = crate::converter::get_converter_drag_config();
    if !cfg.enabled {
        return;
    }
    let matches_btn = match cfg.trigger_key {
        crate::converter::ConverterTriggerKey::RightDrag => btn_num == 2,
        _ => btn_num == 1,
    };
    if !matches_btn {
        return;
    }

    CONVERTER_DRAG_DOWN_POINT.store(pack_cursor(pt), Ordering::Relaxed);
    CONVERTER_DRAG_DOWN_TIME.store(hook_tick_ms(), Ordering::Relaxed);
    CONVERTER_DRAG_BUTTON.store(btn_num, Ordering::Relaxed);
    CONVERTER_DRAG_TRIGGERED.store(false, Ordering::Relaxed);
    CONVERTER_DRAG_ARMED.store(true, Ordering::Release);
}

fn maybe_trigger_converter_drag(cursor: windows::Win32::Foundation::POINT) {
    if !CONVERTER_DRAG_ARMED.load(Ordering::Acquire)
        || CONVERTER_DRAG_TRIGGERED.load(Ordering::Relaxed)
    {
        return;
    }
    if MOUSE_RADIAL_HOLD_ARMED.load(Ordering::Relaxed)
        || MOUSE_RADIAL_CLICK_ARMED.load(Ordering::Relaxed)
        || MOUSE_RADIAL_RECORDING.load(Ordering::Relaxed)
        || CAPTURE_UI_ACTIVE.load(Ordering::Relaxed)
        || OVERLAY_IN_SPLASH.load(Ordering::Relaxed)
        || MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
    {
        return;
    }

    let cfg = crate::converter::get_converter_drag_config();
    if !cfg.enabled {
        return;
    }

    let down_pt = unpack_cursor(CONVERTER_DRAG_DOWN_POINT.load(Ordering::Relaxed));
    let dx = cursor.x - down_pt.x;
    let dy = cursor.y - down_pt.y;
    let drag_distance_sq = dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy));
    let threshold_px = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows::Win32::UI::WindowsAndMessaging::SM_CXDRAG,
        )
    }
    .max(4);
    let min_dist = threshold_px as i64;
    if (drag_distance_sq as i64) < min_dist * min_dist {
        return;
    }

    let drag_btn = CONVERTER_DRAG_BUTTON.load(Ordering::Relaxed);
    let trigger_held = is_converter_trigger_held(cfg.trigger_key, drag_btn);
    if crate::converter::should_disarm_normal_drag(
        cfg.trigger_key,
        trigger_held,
        drag_distance_sq,
        threshold_px,
    ) {
        CONVERTER_DRAG_ARMED.store(false, Ordering::Release);
        return;
    }
    if !trigger_held {
        return;
    }

    if CONVERTER_DRAG_TRIGGERED.swap(true, Ordering::AcqRel) {
        return;
    }

    let Some(app) = MOUSE_HOOK_APP_HANDLE
        .get()
        .or_else(|| WINDOW_CHANGE_APP_HANDLE.get())
    else {
        CONVERTER_DRAG_TRIGGERED.store(false, Ordering::Release);
        return;
    };

    let attempt_id = CONVERTER_DRAG_ATTEMPT_ID.fetch_add(1, Ordering::AcqRel) + 1;
    let app_clone = app.clone();
    std::thread::spawn(move || {
        if !CONVERTER_DRAG_ARMED.load(Ordering::Acquire)
            || CONVERTER_DRAG_ATTEMPT_ID.load(Ordering::Acquire) != attempt_id
        {
            return;
        }

        let (source_valid, is_browser) = inspect_converter_source_at_point(down_pt, cfg.browser_drag);
        if !source_valid {
            return;
        }

        let over_notch_window =
            is_point_over_notch_window(down_pt) || is_point_over_notch_window(cursor);
        let radial_open = MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed);
        let trigger_still_held = is_converter_trigger_held(cfg.trigger_key, drag_btn);
        if !crate::converter::should_open_converter_drag(
            cfg.enabled,
            radial_open,
            over_notch_window,
            trigger_still_held,
            drag_distance_sq,
            threshold_px,
        ) {
            return;
        }

        if !CONVERTER_DRAG_ARMED.load(Ordering::Acquire)
            || CONVERTER_DRAG_ATTEMPT_ID.load(Ordering::Acquire) != attempt_id
        {
            return;
        }

        crate::converter::CONVERTER_DRAG_IS_BROWSER.store(is_browser, Ordering::Relaxed);
        let session_id = crate::converter::prepare_converter_overlay_open();
        if !CONVERTER_DRAG_ARMED.load(Ordering::Acquire)
            || CONVERTER_DRAG_ATTEMPT_ID.load(Ordering::Acquire) != attempt_id
        {
            crate::converter::close_converter_overlay_for_session(&app_clone, session_id);
            return;
        }
        crate::commands::show_overlay_for_converter(&app_clone, cursor.x, cursor.y, session_id);
    });
}

fn handle_converter_drag_release(app: &AppHandle) {
    CONVERTER_DRAG_ARMED.store(false, Ordering::Release);
    CONVERTER_DRAG_ATTEMPT_ID.fetch_add(1, Ordering::AcqRel);
    let was_triggered = CONVERTER_DRAG_TRIGGERED.swap(false, Ordering::AcqRel);
    if !was_triggered || !crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Acquire) {
        return;
    }

    let session_id = crate::converter::CONVERTER_DRAG_SESSION_ID.load(Ordering::Acquire);
    let app_clone = app.clone();
    std::thread::spawn(move || {
        // Give Windows OLE DoDragDrop a brief window to dispatch IDropTarget::Drop
        // after WM_LBUTTONUP/WM_RBUTTONUP arrives in the low-level mouse hook.
        std::thread::sleep(Duration::from_millis(120));
        crate::converter::close_converter_overlay_for_session(&app_clone, session_id);
    });
}

fn release_converter_drag_if_armed(message: u32) {
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONUP: u32 = 0x0205;

    if !CONVERTER_DRAG_ARMED.load(Ordering::Acquire) {
        return;
    }
    let expected_btn = CONVERTER_DRAG_BUTTON.load(Ordering::Relaxed);
    let matches_up = (expected_btn == 1 && message == WM_LBUTTONUP)
        || (expected_btn == 2 && message == WM_RBUTTONUP);
    if !matches_up {
        return;
    }
    if let Some(app) = MOUSE_HOOK_APP_HANDLE
        .get()
        .or_else(|| WINDOW_CHANGE_APP_HANDLE.get())
    {
        handle_converter_drag_release(app);
    } else {
        CONVERTER_DRAG_ARMED.store(false, Ordering::Release);
        CONVERTER_DRAG_TRIGGERED.store(false, Ordering::Release);
        CONVERTER_DRAG_ATTEMPT_ID.fetch_add(1, Ordering::AcqRel);
    }
}

pub fn set_radial_monitor_metrics(origin_x: i32, origin_y: i32, scale_factor: f64) {
    RADIAL_MON_ORIGIN_X.store(origin_x, Ordering::Relaxed);
    RADIAL_MON_ORIGIN_Y.store(origin_y, Ordering::Relaxed);
    let scale_milli = (scale_factor * 1000.0).round().max(250.0) as i32;
    RADIAL_MON_SCALE_MILLI.store(scale_milli, Ordering::Relaxed);
    LAST_RADIAL_EMIT_CURSOR.store(-1, Ordering::Relaxed);
}

pub fn screen_to_radial_css(cursor_x: i32, cursor_y: i32) -> (i32, i32) {
    let ox = RADIAL_MON_ORIGIN_X.load(Ordering::Relaxed);
    let oy = RADIAL_MON_ORIGIN_Y.load(Ordering::Relaxed);
    let scale = (RADIAL_MON_SCALE_MILLI.load(Ordering::Relaxed).max(250) as f64) / 1000.0;
    (
        ((cursor_x - ox) as f64 / scale).round() as i32,
        ((cursor_y - oy) as f64 / scale).round() as i32,
    )
}

static CURRENT_FOREGROUND_ELEVATED: AtomicBool = AtomicBool::new(false);
static CURRENT_START_MENU_OPEN: AtomicBool = AtomicBool::new(false);
static CURRENT_FOREGROUND_EXE: OnceLock<Mutex<String>> = OnceLock::new();
static MOUSE_HOOK_CONFIG: OnceLock<std::sync::RwLock<MouseHookConfig>> = OnceLock::new();

#[derive(Clone)]
struct MouseHookConfig {
    radial_enabled: bool,
    trigger_btn: String,
    game_mode_enabled: bool,
    game_mode_scope: String,
    game_mode_auto_detect: bool,
    game_mode_blocked_apps: Vec<String>,
    trigger_mode: String,
}

impl Default for MouseHookConfig {
    fn default() -> Self {
        Self {
            radial_enabled: true,
            trigger_btn: "middle".to_string(),
            game_mode_enabled: true,
            game_mode_scope: "all".to_string(),
            game_mode_auto_detect: true,
            game_mode_blocked_apps: Vec::new(),
            trigger_mode: "hold".to_string(),
        }
    }
}

pub fn refresh_mouse_hook_config(app: &AppHandle) {
    let blocked_raw =
        crate::utils::get_setting_str(app, "zenith-mouse-game-mode-blocked-apps").unwrap_or_default();
    let cfg = MouseHookConfig {
        radial_enabled: crate::utils::get_setting_str(app, "zenith-mouse-radial-enabled").as_deref()
            != Some("false"),
        trigger_btn: crate::utils::get_setting_str(app, "zenith-mouse-trigger-button")
            .unwrap_or_else(|| "middle".into()),
        game_mode_enabled: crate::utils::get_setting_str(app, "zenith-mouse-game-mode-enabled")
            .as_deref()
            != Some("false"),
        game_mode_scope: crate::utils::get_setting_str(app, "zenith-mouse-game-mode-scope")
            .unwrap_or_else(|| "all".into()),
        game_mode_auto_detect: crate::utils::get_setting_str(
            app,
            "zenith-mouse-game-mode-auto-detect",
        )
        .as_deref()
            != Some("false"),
        game_mode_blocked_apps: blocked_raw
            .to_ascii_lowercase()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        trigger_mode: crate::utils::get_setting_str(app, "zenith-mouse-trigger-mode")
            .unwrap_or_else(|| "hold".into()),
    };
    let lock = MOUSE_HOOK_CONFIG.get_or_init(|| std::sync::RwLock::new(MouseHookConfig::default()));
    if let Ok(mut guard) = lock.write() {
        *guard = cfg;
    }
}

fn is_pid_elevated(pid: u32) -> bool {
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return false;
    }
    unsafe {
        let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return true;
        };
        let mut token = windows::Win32::Foundation::HANDLE::default();
        let mut elevated = false;
        if OpenProcessToken(proc_handle, TOKEN_QUERY, &mut token).is_ok() {
            let mut info = TOKEN_ELEVATION::default();
            let mut ret_len = 0u32;
            if GetTokenInformation(
                token,
                TokenElevation,
                Some(&mut info as *mut _ as *mut _),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut ret_len,
            )
            .is_ok()
            {
                elevated = info.TokenIsElevated != 0;
            }
            let _ = CloseHandle(token);
        }
        let _ = CloseHandle(proc_handle);
        elevated
    }
}

fn is_non_game_fullscreen_exe(exe_lower: &str) -> bool {
    matches!(
        exe_lower,
        "chrome.exe"
            | "msedge.exe"
            | "firefox.exe"
            | "brave.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "arc.exe"
            | "vlc.exe"
            | "mpv.exe"
            | "potplayermini64.exe"
            | "potplayermini.exe"
            | "mpc-hc64.exe"
            | "code.exe"
            | "explorer.exe"
            | "applicationframehost.exe"
            | "windowsterminal.exe"
            | "zenith.exe"
            | "dwm.exe"
    )
}

fn inject_synthetic_mouse(button: u32, want_down: bool, want_up: bool) {
    std::thread::spawn(move || {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
            MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN,
            MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
        };

        let (down_flag, up_flag, data) = match button {
            1 => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
            2 => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
            3 => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
            4 => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
            5 => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
            _ => return,
        };

        let make = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: SYNTHETIC_TAG,
                },
            },
        };

        let mut inputs: Vec<INPUT> = Vec::with_capacity(2);
        if want_down {
            inputs.push(make(down_flag));
        }
        if want_up {
            inputs.push(make(up_flag));
        }
        if !inputs.is_empty() {
            unsafe {
                let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            }
        }
    });
}

pub fn set_mouse_recording(enabled: bool) {
    MOUSE_RADIAL_RECORDING.store(enabled, Ordering::Relaxed);
}

pub fn set_radial_menu_open(open: bool) {
    MOUSE_RADIAL_MENU_OPEN.store(open, Ordering::Relaxed);
}

pub fn setup_mouse_hook(app_handle: AppHandle) {
    let _ = MOUSE_HOOK_APP_HANDLE.set(app_handle.clone());
    let _ = CURRENT_FOREGROUND_EXE.get_or_init(|| Mutex::new(String::new()));
    refresh_mouse_hook_config(&app_handle);
    let (updates, receiver) = sync_channel::<()>(1);
    if MOUSE_HOOK_UPDATES.set(updates).is_err() {
        return;
    }
    setup_volume_mixer_watchdog(app_handle.clone());
    setup_dock_edge_watchdog(app_handle.clone());
    setup_top_edge_watchdog(app_handle.clone());
    std::thread::Builder::new()
        .name("zenith-cursor-worker".into())
        .spawn(move || {
            let mut last_processed = Instant::now() - Duration::from_millis(32);
            while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                match receiver.recv_timeout(Duration::from_millis(500)) {
                    Ok(()) => {
                        let frame = if MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed) {
                            Duration::from_millis(8)
                        } else {
                            Duration::from_millis(32)
                        };
                        if let Some(remaining) = frame.checked_sub(last_processed.elapsed()) {
                            std::thread::sleep(remaining);
                        }
                        let cursor = unpack_cursor(MOUSE_HOOK_CURSOR.load(Ordering::Relaxed));
                        process_mouse_position(&app_handle, cursor);
                        last_processed = Instant::now();
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("Failed to start cursor worker");
    std::thread::Builder::new()
        .name("zenith-mouse-hook".into())
        .spawn(|| {
            while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                run_mouse_hook_thread();
                if !SHUTTING_DOWN.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        })
        .expect("Failed to start mouse hook thread");
}

fn pack_cursor(point: windows::Win32::Foundation::POINT) -> i64 {
    ((point.x as u32 as u64) << 32 | point.y as u32 as u64) as i64
}

fn unpack_cursor(packed: i64) -> windows::Win32::Foundation::POINT {
    windows::Win32::Foundation::POINT {
        x: (packed as u64 >> 32) as u32 as i32,
        y: packed as u32 as i32,
    }
}

fn queue_cursor(point: windows::Win32::Foundation::POINT) {
    MOUSE_HOOK_CURSOR.store(pack_cursor(point), Ordering::Relaxed);
    if let Some(updates) = MOUSE_HOOK_UPDATES.get() {
        let _ = updates.try_send(());
    }
}

fn hook_tick_ms() -> i64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() as i64 }
}

fn run_mouse_hook_thread() {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetCursorPos, GetMessageW, KillTimer, PeekMessageW, SetTimer,
        TranslateMessage, UnhookWindowsHookEx, MSG, PM_NOREMOVE, WM_TIMER,
    };
    unsafe {
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        // A 20 ms timer handles click-mode drag/hold thresholds (Rovyl state machine),
        // wakes GetMessageW when the mouse is idle, and detects when Windows removes the hook.
        let timer = SetTimer(None, 1, 20, None);
        if timer == 0 {
            eprintln!("Zenith mouse hook: timer creation failed; retrying");
            return;
        }
        let mut hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0).ok();
        crate::diagnostics::record(
            "mouse_hook",
            if hook.is_some() {
                "installed"
            } else {
                "install failed; retrying"
            },
        );
        let mut point = windows::Win32::Foundation::POINT::default();
        if GetCursorPos(&mut point).is_ok() {
            queue_cursor(point);
            MOUSE_HOOK_LAST_EVENT_MS.store(hook_tick_ms(), Ordering::Relaxed);
        }
        let mut last_reinstall_ms: i64 = hook_tick_ms();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_TIMER && message.wParam.0 == timer {
                if SHUTTING_DOWN.load(Ordering::Relaxed) {
                    break;
                }

                // Hold-mode tick: if user held without releasing or moving for HOLD_TRIGGER_DELAY_MS,
                // open the radial menu so they see the wheel while holding in place
                if MOUSE_RADIAL_HOLD_ARMED.load(Ordering::Acquire)
                    && !MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
                {
                    let down_time = MOUSE_RADIAL_DOWN_TIME.load(Ordering::Relaxed);
                    let held_ms = hook_tick_ms() - down_time;
                    let cur_packed = MOUSE_HOOK_CURSOR.load(Ordering::Relaxed);
                    let cur_pt = unpack_cursor(cur_packed);
                    let down_pt = unpack_cursor(MOUSE_RADIAL_DOWN_POINT.load(Ordering::Relaxed));
                    let dx = cur_pt.x - down_pt.x;
                    let dy = cur_pt.y - down_pt.y;
                    let dist_sq = dx * dx + dy * dy;
                    if held_ms >= HOLD_TRIGGER_DELAY_MS || dist_sq >= HOLD_SLOP_PX * HOLD_SLOP_PX {
                        MOUSE_RADIAL_MENU_OPEN.store(true, Ordering::Relaxed);
                        if let Some(app) = MOUSE_HOOK_APP_HANDLE.get() {
                            let app_clone = app.clone();
                            std::thread::spawn(move || {
                                crate::commands::show_overlay_for_radial(&app_clone, down_pt.x, down_pt.y);
                            });
                        }
                    }
                }

                // Click-mode tick: if DOWN was swallowed, check if user is holding or dragging
                // so we can hand the button back to the underlying app (autoscroll, CAD pan, terminal paste)
                if MOUSE_RADIAL_CLICK_ARMED.load(Ordering::Acquire)
                    && MOUSE_RADIAL_CLICK_INJECTED.load(Ordering::Acquire) == 0
                {
                    let down_time = MOUSE_RADIAL_DOWN_TIME.load(Ordering::Relaxed);
                    let held_ms = hook_tick_ms() - down_time;
                    let mut overdue = held_ms >= CLICK_HOLD_MS;
                    if !overdue {
                        let cur_packed = MOUSE_HOOK_CURSOR.load(Ordering::Relaxed);
                        let cur_pt = unpack_cursor(cur_packed);
                        let down_pt = unpack_cursor(MOUSE_RADIAL_DOWN_POINT.load(Ordering::Relaxed));
                        let dx = cur_pt.x - down_pt.x;
                        let dy = cur_pt.y - down_pt.y;
                        overdue = (dx * dx + dy * dy) >= (CLICK_DRAG_PX * CLICK_DRAG_PX);
                    }
                    if overdue {
                        let btn_ordinal = MOUSE_RADIAL_ARMED_BTN.load(Ordering::Acquire);
                        if btn_ordinal != 0 {
                            MOUSE_RADIAL_CLICK_INJECTED.store(btn_ordinal, Ordering::Release);
                            inject_synthetic_mouse(btn_ordinal, true, false);
                        }
                    }
                }

                // Converter overlay Esc cancellation and stale drag-release watchdog
                if crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed)
                    && is_vk_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE)
                {
                    if let Some(app) = MOUSE_HOOK_APP_HANDLE
                        .get()
                        .or_else(|| WINDOW_CHANGE_APP_HANDLE.get())
                    {
                        crate::converter::request_close_converter_overlay_once(app);
                    }
                }
                if CONVERTER_DRAG_ARMED.load(Ordering::Acquire) {
                    let btn = CONVERTER_DRAG_BUTTON.load(Ordering::Relaxed);
                    let btn_still_down = match btn {
                        1 => is_vk_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON),
                        2 => is_vk_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_RBUTTON),
                        _ => false,
                    };
                    if !btn_still_down
                        && hook_tick_ms() - CONVERTER_DRAG_DOWN_TIME.load(Ordering::Relaxed) > 60
                    {
                        if let Some(app) = MOUSE_HOOK_APP_HANDLE
                            .get()
                            .or_else(|| WINDOW_CHANGE_APP_HANDLE.get())
                        {
                            handle_converter_drag_release(app);
                        }
                    }
                }

                let mut current = windows::Win32::Foundation::POINT::default();
                let now_tick = hook_tick_ms();
                let cursor_moved_without_hook = !CURRENT_FOREGROUND_ELEVATED.load(Ordering::Relaxed)
                    && GetCursorPos(&mut current).is_ok()
                    && pack_cursor(current) != MOUSE_HOOK_CURSOR.load(Ordering::Relaxed)
                    && now_tick - MOUSE_HOOK_LAST_EVENT_MS.load(Ordering::Relaxed) > 1500
                    && now_tick - last_reinstall_ms > 3000;
                if hook.is_none() || cursor_moved_without_hook {
                    last_reinstall_ms = now_tick;
                    if let Some(old) = hook.take() {
                        let _ = UnhookWindowsHookEx(old);
                    }
                    hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0).ok();
                    crate::diagnostics::record(
                        "mouse_hook",
                        if hook.is_some() {
                            "reinstalled"
                        } else {
                            "reinstall failed"
                        },
                    );
                    if hook.is_some() {
                        queue_cursor(current);
                        MOUSE_HOOK_LAST_EVENT_MS.store(hook_tick_ms(), Ordering::Relaxed);
                    }
                }
            } else {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if timer != 0 {
            let _ = KillTimer(None, timer);
        }
        if let Some(hook) = hook {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
}

type MonitorBounds = (i32, i32, i32, i32);
type CachedMonitors = (String, Vec<MonitorBounds>, i64);

static CACHED_DOCK_MONITORS: Mutex<Option<CachedMonitors>> = Mutex::new(None);
static CACHED_NOTCH_MONITORS: Mutex<Option<CachedMonitors>> = Mutex::new(None);
const MONITOR_CACHE_TTL_MS: i64 = 1000;

fn resolve_active_monitors_cached(
    app: &AppHandle,
    setting_key: &str,
    cache: &Mutex<Option<CachedMonitors>>,
) -> Vec<MonitorBounds> {
    let mode = crate::utils::get_setting_str(app, setting_key).unwrap_or_else(|| "all".to_string());
    let now = now_ms();
    if let Ok(guard) = cache.lock() {
        if let Some((cached_mode, bounds, updated_at)) = guard.as_ref() {
            if cached_mode == &mode && (now - *updated_at) < MONITOR_CACHE_TTL_MS {
                return bounds.clone();
            }
        }
    }

    let mut bounds = Vec::new();
    if let Ok(monitors) = app.available_monitors() {
        if mode == "all" {
            for m in monitors {
                let p = m.position();
                let s = m.size();
                bounds.push((p.x, p.y, s.width as i32, s.height as i32));
            }
        } else if let Some(target) = crate::utils::get_target_monitor(app, setting_key) {
            let p = target.position();
            let s = target.size();
            bounds.push((p.x, p.y, s.width as i32, s.height as i32));
        }
    }
    if bounds.is_empty() {
        bounds.push((0, 0, 1920, 1080));
    }
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((mode, bounds.clone(), now));
    }
    bounds
}

pub fn get_active_dock_monitors(app: &AppHandle) -> Vec<(i32, i32, i32, i32)> {
    resolve_active_monitors_cached(app, "zenith-dock-display", &CACHED_DOCK_MONITORS)
}

pub fn get_active_notch_monitors(app: &AppHandle) -> Vec<(i32, i32, i32, i32)> {
    resolve_active_monitors_cached(app, "zenith-notch-display", &CACHED_NOTCH_MONITORS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TopEdgePolicy {
    DisabledFixed,
    Dwell {
        dwell_ms: i64,
        allow_ceiling_instant: bool,
    },
    NeverReveal,
    WorkCtrlRequired {
        dwell_ms: i64,
    },
}

const WORK_MODE_DEFAULT_DWELL_MS: i64 = 0;

/// Resolve top-edge reveal behavior for the notch from its mode and delay settings.
/// - `fixed` (or unset): always visible via AppBar, top-edge reveal disabled.
/// - `work`: hides behind maximized/overlapping windows; strictly requires holding
///   the `Ctrl` key while moving the cursor to the top edge to reveal. If `work_delay == "never"`,
///   it never reveals over full windows.
/// - `smart` / `peek` / other: uses `edge_delay` ms (default 200ms, 0..=2000) and
///   keeps the 2px ceiling slam shortcut.
pub(crate) fn resolve_top_edge_policy(
    notch_mode: Option<&str>,
    edge_delay: Option<&str>,
    work_delay: Option<&str>,
) -> TopEdgePolicy {
    match notch_mode.map(str::trim) {
        None | Some("") | Some("fixed") => TopEdgePolicy::DisabledFixed,
        Some("work") => {
            if work_delay
                .map(str::trim)
                .is_some_and(|v| v.eq_ignore_ascii_case("never"))
            {
                return TopEdgePolicy::NeverReveal;
            }
            let dwell_ms = work_delay
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(WORK_MODE_DEFAULT_DWELL_MS)
                .clamp(0, 10_000);
            TopEdgePolicy::WorkCtrlRequired { dwell_ms }
        }
        Some(_) => {
            let dwell_ms = edge_delay
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(TOP_EDGE_DWELL_MS)
                .clamp(0, 2000);
            TopEdgePolicy::Dwell {
                dwell_ms,
                allow_ceiling_instant: true,
            }
        }
    }
}

fn in_top_edge_band_with(
    monitors: &[(i32, i32, i32, i32)],
    cursor: windows::Win32::Foundation::POINT,
    scale: f64,
) -> bool {
    monitors.iter().any(|&(mon_x, mon_y, mon_w, _)| {
        cursor.y <= (mon_y + (TOP_EDGE_BAND_PX * scale) as i32)
            && cursor.x >= mon_x
            && cursor.x <= (mon_x + mon_w)
    })
}

/// True once the cursor has stayed inside the top band long enough to count as
/// a deliberate reveal. Mere contact does not arm: a pass through the top strip
/// on the way to a maximized window's tab/title-bar controls must not peek the
/// notch. Leaving the band disarms and restarts the clock.
///
/// The mouse hook only fires on movement, so `setup_top_edge_watchdog` also
/// calls this while a dwell is pending so it can complete on a stationary
/// cursor.
fn top_edge_armed_for(
    app_handle: &AppHandle,
    cursor: windows::Win32::Foundation::POINT,
    now: i64,
    scale: f64,
    policy: TopEdgePolicy,
) -> bool {
    if matches!(
        policy,
        TopEdgePolicy::DisabledFixed | TopEdgePolicy::NeverReveal
    ) {
        MH_TOP_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
        MH_TOP_EDGE_ARMED.store(false, Ordering::Relaxed);
        return false;
    }

    if let TopEdgePolicy::WorkCtrlRequired { .. } = policy {
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;
        if !is_vk_down(VK_CONTROL) {
            MH_TOP_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
            MH_TOP_EDGE_ARMED.store(false, Ordering::Relaxed);
            return false;
        }
    }

    let monitors = get_active_notch_monitors(app_handle);
    if !in_top_edge_band_with(&monitors, cursor, scale) {
        MH_TOP_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
        MH_TOP_EDGE_ARMED.store(false, Ordering::Relaxed);
        return false;
    }
    if MH_TOP_EDGE_ARMED.load(Ordering::Relaxed) {
        return true;
    }
    let (dwell_ms, allow_ceiling_instant) = match policy {
        TopEdgePolicy::WorkCtrlRequired { dwell_ms } => (dwell_ms, true),
        TopEdgePolicy::Dwell {
            dwell_ms,
            allow_ceiling_instant,
        } => (dwell_ms, allow_ceiling_instant),
        TopEdgePolicy::DisabledFixed | TopEdgePolicy::NeverReveal => return false,
    };
    // Instant reveal when slammed against the top ceiling (within 2px of screen top)
    let is_at_ceiling = allow_ceiling_instant
        && monitors
            .iter()
            .any(|&(_, mon_y, _, _)| cursor.y <= mon_y + (2.0 * scale) as i32);
    if dwell_ms <= 0 || is_at_ceiling {
        MH_TOP_EDGE_ARMED.store(true, Ordering::Relaxed);
        return true;
    }
    let enter = MH_TOP_EDGE_ENTER_MS.load(Ordering::Relaxed);
    if enter == 0 {
        MH_TOP_EDGE_ENTER_MS.store(now, Ordering::Relaxed);
        return false;
    }
    if now - enter >= dwell_ms {
        MH_TOP_EDGE_ARMED.store(true, Ordering::Relaxed);
        return true;
    }
    false
}

static DOCK_HOVER_CACHE: Mutex<Option<std::collections::HashMap<String, bool>>> = Mutex::new(None);
static NOTCH_HOVER_CACHE: Mutex<Option<std::collections::HashMap<String, bool>>> = Mutex::new(None);

fn update_cached_dock_hover(label: &str, hovered: bool) -> bool {
    let mut lock = crate::utils::lock_recover(&DOCK_HOVER_CACHE);
    let map = lock.get_or_insert_with(std::collections::HashMap::new);
    let prev = map.insert(label.to_string(), hovered);
    prev != Some(hovered)
}

fn update_cached_notch_hover(label: &str, hovered: bool) -> bool {
    let mut lock = crate::utils::lock_recover(&NOTCH_HOVER_CACHE);
    let map = lock.get_or_insert_with(std::collections::HashMap::new);
    let prev = map.insert(label.to_string(), hovered);
    prev != Some(hovered)
}

/// Hover + click-through state for the notch windows. Evaluated independently
/// for each notch window ("main", "main-2", ...) on its respective monitor.
fn update_main_interaction(
    app_handle: &AppHandle,
    cursor: windows::Win32::Foundation::POINT,
    now: i64,
    fg_fs: bool,
) {
    if fg_fs {
        MH_TOP_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
        MH_TOP_EDGE_ARMED.store(false, Ordering::Relaxed);
        if let Ok(windows) = crate::state::NOTCH_HWNDS.lock() {
            for (label, hwnd_val) in windows.iter() {
                let hwnd = HWND(*hwnd_val as *mut _);
                set_click_through(hwnd, true);
                let changed = update_cached_notch_hover(label, false);
                if changed {
                    let _ = app_handle.emit_to(label, "notch-edge-hover", serde_json::json!({
                        "target": label,
                        "hovered": false
                    }));
                }
            }
        }
        if NOTCH_IS_HOVERED.swap(false, Ordering::Relaxed) {
            let _ = app_handle.emit("notch-pointer-left", ());
        }
        return;
    }

    let drag_held = unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
    };

    let notch_rect = NOTCH_RECT.lock().ok().and_then(|g| *g);
    let notch_mode = get_setting_str(app_handle, "zenith-notch-mode");
    let edge_delay = get_setting_str(app_handle, "zenith-notch-edge-delay");
    let work_delay = get_setting_str(app_handle, "zenith-notch-work-delay");
    let top_policy = resolve_top_edge_policy(
        notch_mode.as_deref(),
        edge_delay.as_deref(),
        work_delay.as_deref(),
    );
    let is_fixed = matches!(top_policy, TopEdgePolicy::DisabledFixed);
    let is_work_mode = notch_mode.as_deref().map(str::trim) == Some("work");
    let notch_visible = NOTCH_IS_VISIBLE.load(Ordering::Relaxed);

    let notch_hwnds = match crate::state::NOTCH_HWNDS.lock() {
        Ok(guard) => guard.clone(),
        Err(_) => return,
    };

    for (label, hwnd_val) in notch_hwnds {
        let hwnd = HWND(hwnd_val as *mut _);
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            continue;
        }
        let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as f64 / 96.0 };

        let mut win_rect = windows::Win32::Foundation::RECT::default();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut win_rect) };

        let hmon = unsafe { windows::Win32::Graphics::Gdi::MonitorFromWindow(hwnd, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST) };
        let mut mon_info = windows::Win32::Graphics::Gdi::MONITORINFO {
            cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
            ..Default::default()
        };
        let mon_ok = unsafe { windows::Win32::Graphics::Gdi::GetMonitorInfoW(hmon, &mut mon_info) }.as_bool();
        let mon_rc = if mon_ok { mon_info.rcMonitor } else { win_rect };

        let in_mon_x = cursor.x >= mon_rc.left && cursor.x <= mon_rc.right;
        let at_top_edge = in_mon_x && cursor.y <= (mon_rc.top + (TOP_EDGE_BAND_PX * scale) as i32);

        let edge_armed = !is_fixed
            && top_edge_armed_for(app_handle, cursor, now, scale, top_policy)
            && at_top_edge;

        let notch_rect = crate::state::NOTCH_RECTS
            .lock()
            .ok()
            .and_then(|m| m.get(&label).copied())
            .or(notch_rect);

        let notch_visible = crate::state::NOTCH_VISIBLE_MAP
            .lock()
            .ok()
            .and_then(|m| m.get(&label).copied())
            .unwrap_or(notch_visible);

        let mut is_click_interactive = false;
        let mut in_notch_rect = false;
        let mut in_top_span = false;

        let is_ctrl_down = is_vk_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL);
        let work_never_hidden =
            is_work_mode && !notch_visible && top_policy == TopEdgePolicy::NeverReveal;
        let work_ctrl_blocked = is_work_mode && !notch_visible && !is_ctrl_down;
        let work_waiting_dwell = is_work_mode
            && !notch_visible
            && matches!(
                top_policy,
                TopEdgePolicy::Dwell { .. } | TopEdgePolicy::WorkCtrlRequired { .. }
            )
            && (!edge_armed || !is_ctrl_down);

        if let Some(r) = notch_rect {
            let pad_x = (50.0 * scale) as i32;
            let pad_y_bottom = (8.0 * scale) as i32;
            let hyst = (15.0 * scale) as i32;
            let rx = win_rect.left + (r.x as f64 * scale) as i32 - pad_x - hyst;
            let rw = (r.width as f64 * scale) as i32 + (pad_x * 2) + (hyst * 2);
            let ry_top = win_rect.top;
            let ry_bottom = win_rect.top
                + (r.y.max(0) as f64 * scale) as i32
                + (r.height as f64 * scale) as i32
                + pad_y_bottom
                + hyst;

            in_notch_rect = cursor.x >= rx && cursor.x <= (rx + rw) && cursor.y >= ry_top && cursor.y <= ry_bottom;

            let edge_pad = (160.0 * scale) as i32;
            in_top_span = at_top_edge && cursor.x >= rx - edge_pad && cursor.x <= rx + rw + edge_pad;

            if !work_never_hidden && !work_ctrl_blocked && !work_waiting_dwell {
                let hover_active = in_notch_rect || edge_armed || in_top_span;
                if (notch_visible || hover_active) && (in_notch_rect || in_top_span) {
                    is_click_interactive = true;
                }
            }
            if !work_never_hidden && !work_ctrl_blocked && drag_held && (in_notch_rect || in_top_span) {
                is_click_interactive = true;
            }
        }

        let should_ignore = !is_click_interactive;
        let flipped = set_click_through(hwnd, should_ignore);
        if flipped && !should_ignore {
            re_assert_topmost(hwnd);
        }

        // In non-fixed modes, if the notch is not currently visible (i.e. hidden due to smart/peek overlap),
        // only hovering the top edge ceiling (edge_armed) should reveal it.
        let is_hovered = if is_fixed || notch_visible {
            in_notch_rect || in_top_span || edge_armed
        } else {
            edge_armed
        };
        let changed = update_cached_notch_hover(&label, is_hovered);
        if changed {
            let _ = app_handle.emit_to(&label, "notch-edge-hover", serde_json::json!({
                "target": label,
                "hovered": is_hovered,
                "in_top_span": in_top_span
            }));
            if !is_hovered {
                let _ = app_handle.emit_to(&label, "notch-pointer-left", serde_json::json!({
                    "target": label
                }));
            }
        }
    }
}

/// Keeps notch hit-testing fresh while the cursor is stationary: completes a
/// pending top-edge dwell, forces interactivity during a held-button drag, and
/// catches boundary crossings the movement-only hook misses (so the click-
/// through flip — and its hover-clear — always happens).
fn setup_top_edge_watchdog(app_handle: AppHandle) {
    std::thread::spawn(move || {
        let mut last_pt: Option<(i32, i32)> = None;
        let mut last_fg_fs = false;
        let mut last_ctrl = false;
        loop {
            std::thread::sleep(Duration::from_millis(TOP_EDGE_POLL_MS));
            if CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) || SHUTTING_DOWN.load(Ordering::Relaxed) {
                continue;
            }
            let mut pt = windows::Win32::Foundation::POINT::default();
            if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) }.is_err() {
                continue;
            }
            let fg_fs = CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed);
            let moved = last_pt != Some((pt.x, pt.y));
            let is_ctrl = is_vk_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL);
            let ctrl_changed = last_ctrl != is_ctrl;
            let dwell_pending = MH_TOP_EDGE_ENTER_MS.load(Ordering::Relaxed) != 0
                && !MH_TOP_EDGE_ARMED.load(Ordering::Relaxed);
            if !moved && !ctrl_changed && fg_fs == last_fg_fs && !dwell_pending {
                continue;
            }
            last_pt = Some((pt.x, pt.y));
            last_fg_fs = fg_fs;
            last_ctrl = is_ctrl;
            update_main_interaction(&app_handle, pt, now_ms(), fg_fs);
        }
    });
}

/// Bottom-edge hover-intent delay in milliseconds. `0` disables the gate so the
/// dock reveals the moment the band is touched (the pre-fix behavior).
fn dock_edge_dwell_ms(app_handle: &AppHandle) -> i64 {
    crate::utils::get_setting_str(app_handle, "zenith-dock-edge-delay")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(BOTTOM_EDGE_DWELL_MS)
        .clamp(0, 2000)
}

/// True once the cursor has stayed inside the bottom band long enough to count
/// as a deliberate reveal. Mere contact does not arm: a pass along the bottom
/// strip on the way to a maximized window's bottom controls must not reveal the
/// dock. Leaving the band disarms and restarts the clock.
///
/// The mouse hook only fires on movement, so `setup_dock_edge_watchdog` also
/// calls this while a dwell is pending so it can complete on a stationary
/// cursor.
fn dock_edge_armed_for(
    app_handle: &AppHandle,
    cursor: windows::Win32::Foundation::POINT,
    now: i64,
    scale: f64,
) -> bool {
    let monitors = get_active_dock_monitors(app_handle);
    let dock_pos = crate::utils::dock_position(app_handle);
    let in_band = monitors.into_iter().any(|(mon_x, mon_y, mon_w, mon_h)| {
        let band = (BOTTOM_EDGE_BAND_PX * scale) as i32;
        match dock_pos {
            "left" => {
                cursor.x >= mon_x
                    && cursor.x <= (mon_x + band)
                    && cursor.y >= mon_y
                    && cursor.y <= (mon_y + mon_h)
            }
            "right" => {
                cursor.x >= (mon_x + mon_w - band)
                    && cursor.x <= (mon_x + mon_w)
                    && cursor.y >= mon_y
                    && cursor.y <= (mon_y + mon_h)
            }
            _ => {
                cursor.y >= (mon_y + mon_h - band)
                    && cursor.x >= mon_x
                    && cursor.x <= (mon_x + mon_w)
            }
        }
    });

    if !in_band {
        MH_DOCK_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
        MH_DOCK_EDGE_ARMED.store(false, Ordering::Relaxed);
        return false;
    }
    if MH_DOCK_EDGE_ARMED.load(Ordering::Relaxed) {
        return true;
    }
    let dwell_ms = dock_edge_dwell_ms(app_handle);
    if dwell_ms <= 0 {
        MH_DOCK_EDGE_ARMED.store(true, Ordering::Relaxed);
        return true;
    }
    let enter = MH_DOCK_EDGE_ENTER_MS.load(Ordering::Relaxed);
    if enter == 0 {
        MH_DOCK_EDGE_ENTER_MS.store(now, Ordering::Relaxed);
        return false;
    }
    if now - enter >= dwell_ms {
        MH_DOCK_EDGE_ARMED.store(true, Ordering::Relaxed);
        return true;
    }
    false
}

/// Hover + click-through state for the dock windows. Evaluated independently
/// for each dock window ("dock", "dock-2", ...) on its respective monitor.
fn update_dock_interaction(
    app_handle: &AppHandle,
    cursor: windows::Win32::Foundation::POINT,
    now: i64,
    fg_fs: bool,
) {
    if !crate::utils::dock_enabled() {
        MH_DOCK_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
        MH_DOCK_EDGE_ARMED.store(false, Ordering::Relaxed);
        if let Ok(windows) = crate::state::DOCK_HWNDS.lock() {
            for (label, hwnd_val) in windows.iter() {
                let hwnd = HWND(*hwnd_val as *mut _);
                set_click_through(hwnd, true);
                let changed = update_cached_dock_hover(label, false);
                if changed {
                    let _ = app_handle.emit_to(label, "dock-edge-hover", serde_json::json!({
                        "target": label,
                        "hovered": false
                    }));
                }
            }
        }
        return;
    }

    let menu_rect = if MENU_IS_OPEN.load(Ordering::Relaxed) {
        MENU_RECT.lock().ok().and_then(|g| *g)
    } else {
        None
    };

    let dock_hwnds = match crate::state::DOCK_HWNDS.lock() {
        Ok(guard) => guard.clone(),
        Err(_) => return,
    };

    for (label, hwnd_val) in dock_hwnds {
        let hwnd = HWND(hwnd_val as *mut _);
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            continue;
        }
        let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as f64 / 96.0 };

        let mut win_rect = windows::Win32::Foundation::RECT::default();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut win_rect) };

        let hmon = unsafe { windows::Win32::Graphics::Gdi::MonitorFromWindow(hwnd, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST) };
        let mut mon_info = windows::Win32::Graphics::Gdi::MONITORINFO {
            cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
            ..Default::default()
        };
        let mon_ok = unsafe { windows::Win32::Graphics::Gdi::GetMonitorInfoW(hmon, &mut mon_info) }.as_bool();
        if fg_fs && mon_ok && is_primary_monitor(mon_info.dwFlags) {
            set_click_through(hwnd, true);
            let changed = update_cached_dock_hover(&label, false);
            if changed {
                let _ = app_handle.emit_to(&label, "dock-edge-hover", serde_json::json!({
                    "target": label,
                    "hovered": false
                }));
            }
            continue;
        }
        let mon_rc = if mon_ok { mon_info.rcMonitor } else { win_rect };

        let dock_pos = crate::utils::dock_position(app_handle);
        let edge_band = (BOTTOM_EDGE_BAND_PX * scale) as i32;
        let in_mon_x = cursor.x >= mon_rc.left && cursor.x <= mon_rc.right;
        let in_mon_y = cursor.y >= mon_rc.top && cursor.y <= mon_rc.bottom;
        let at_bottom_edge = match dock_pos {
            "left" => in_mon_y && cursor.x >= mon_rc.left && cursor.x <= (mon_rc.left + edge_band),
            "right" => {
                in_mon_y && cursor.x >= (mon_rc.right - edge_band) && cursor.x <= mon_rc.right
            }
            _ => in_mon_x && cursor.y >= (mon_rc.bottom - edge_band) && cursor.y <= mon_rc.bottom,
        };

        let edge_armed = at_bottom_edge && dock_edge_armed_for(app_handle, cursor, now, scale);

        let mut is_click_interactive = false;
        let mut in_dock_bar = false;
        let mut dock_span: Option<(i32, i32)> = None;

        let dock_rect = crate::state::DOCK_RECTS
            .lock()
            .ok()
            .and_then(|m| m.get(&label).copied())
            .or_else(|| DOCK_RECT.lock().ok().and_then(|g| *g));

        if let Some(r) = dock_rect {
            let pad_x = (5.0 * scale) as i32;
            let pad_y_top = (8.0 * scale) as i32;
            let pad_y_bottom = (5.0 * scale) as i32;
            let hyst = (10.0 * scale) as i32;

            let rx = win_rect.left + (r.x as f64 * scale) as i32 - pad_x - hyst;
            let ry = win_rect.top + (r.y as f64 * scale) as i32 - pad_y_top - hyst;
            let rw = (r.width as f64 * scale) as i32 + (pad_x * 2) + (hyst * 2);
            let rh = (r.height as f64 * scale) as i32 + pad_y_top + pad_y_bottom + (hyst * 2);

            if cursor.x >= rx && cursor.x <= (rx + rw) && cursor.y >= ry && cursor.y <= (ry + rh) {
                in_dock_bar = true;
                is_click_interactive = true;
            }
            dock_span = Some(match dock_pos {
                "left" | "right" => (ry, ry + rh),
                _ => (rx, rx + rw),
            });
        }

        if !is_click_interactive {
            if let Some(r) = menu_rect {
                let rx = win_rect.left + (r.x as f64 * scale) as i32 - (5.0 * scale) as i32;
                let ry = win_rect.top + (r.y as f64 * scale) as i32 - (5.0 * scale) as i32;
                let rw = (r.width as f64 * scale) as i32 + (10.0 * scale) as i32;
                let rh = (r.height as f64 * scale) as i32 + (10.0 * scale) as i32;
                if cursor.x >= rx && cursor.x <= (rx + rw) && cursor.y >= ry && cursor.y <= (ry + rh) {
                    is_click_interactive = true;
                }
            }
        }

        if at_bottom_edge && edge_armed {
            if let Some((span_start, span_end)) = dock_span {
                let edge_pad = (60.0 * scale) as i32;
                let axis = match dock_pos {
                    "left" | "right" => cursor.y,
                    _ => cursor.x,
                };
                if axis >= span_start - edge_pad && axis <= span_end + edge_pad {
                    is_click_interactive = true;
                }
            }
        }

        let should_ignore = !is_click_interactive;
        let flipped = set_click_through(hwnd, should_ignore);
        if flipped && !should_ignore {
            re_assert_topmost(hwnd);
        }

        let is_hovered = in_dock_bar || (at_bottom_edge && edge_armed);
        let changed = update_cached_dock_hover(&label, is_hovered);
        if changed {
            let _ = app_handle.emit_to(&label, "dock-edge-hover", serde_json::json!({
                "target": label,
                "hovered": is_hovered
            }));
        }
    }
}

/// Keeps dock hit-testing fresh while the cursor is stationary: completes a
/// pending bottom-edge dwell and catches boundary crossings the movement-only
/// hook misses (so the click-through flip always happens).
fn setup_dock_edge_watchdog(app_handle: AppHandle) {
    std::thread::spawn(move || {
        let mut last_pt: Option<(i32, i32)> = None;
        let mut last_fg_fs = false;
        loop {
            std::thread::sleep(Duration::from_millis(BOTTOM_EDGE_POLL_MS));
            if CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) || SHUTTING_DOWN.load(Ordering::Relaxed) {
                continue;
            }
            let mut pt = windows::Win32::Foundation::POINT::default();
            if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) }.is_err() {
                continue;
            }
            let fg_fs = CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed);
            let moved = last_pt != Some((pt.x, pt.y));
            let dwell_pending = MH_DOCK_EDGE_ENTER_MS.load(Ordering::Relaxed) != 0
                && !MH_DOCK_EDGE_ARMED.load(Ordering::Relaxed);
            if !moved && fg_fs == last_fg_fs && !dwell_pending {
                continue;
            }
            last_pt = Some((pt.x, pt.y));
            last_fg_fs = fg_fs;
            update_dock_interaction(&app_handle, pt, now_ms(), fg_fs);
        }
    });
}

fn get_modifier_keys() -> (bool, bool, bool, bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    unsafe {
        let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        let alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
        let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
        let win = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0;
        (ctrl, alt, shift, win)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MouseBtn {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

fn mouse_btn_ordinal(btn: MouseBtn) -> u32 {
    match btn {
        MouseBtn::Left => 1,
        MouseBtn::Right => 2,
        MouseBtn::Middle => 3,
        MouseBtn::X1 => 4,
        MouseBtn::X2 => 5,
    }
}

fn classify_mouse_msg(msg: u32, mouse_data: u32) -> Option<(MouseBtn, bool)> {
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONDOWN: u32 = 0x0204;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_RBUTTONDBLCLK: u32 = 0x0206;
    const WM_MBUTTONDOWN: u32 = 0x0207;
    const WM_MBUTTONUP: u32 = 0x0208;
    const WM_MBUTTONDBLCLK: u32 = 0x0209;
    const WM_XBUTTONDOWN: u32 = 0x020B;
    const WM_XBUTTONUP: u32 = 0x020C;
    const WM_XBUTTONDBLCLK: u32 = 0x020D;
    const XBUTTON2: u16 = 0x0002;

    match msg {
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => Some((MouseBtn::Middle, true)),
        WM_MBUTTONUP => Some((MouseBtn::Middle, false)),
        WM_XBUTTONDOWN | WM_XBUTTONDBLCLK => {
            let btn = if (mouse_data >> 16) as u16 == XBUTTON2 {
                MouseBtn::X2
            } else {
                MouseBtn::X1
            };
            Some((btn, true))
        }
        WM_XBUTTONUP => {
            let btn = if (mouse_data >> 16) as u16 == XBUTTON2 {
                MouseBtn::X2
            } else {
                MouseBtn::X1
            };
            Some((btn, false))
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Some((MouseBtn::Left, true)),
        WM_LBUTTONUP => Some((MouseBtn::Left, false)),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => Some((MouseBtn::Right, true)),
        WM_RBUTTONUP => Some((MouseBtn::Right, false)),
        _ => None,
    }
}

fn matches_mouse_trigger(btn: MouseBtn, trigger_setting: &str) -> bool {
    let lower = trigger_setting.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('+').map(|s| s.trim()).collect();
    let (ctrl, alt, shift, win) = get_modifier_keys();
    let req_ctrl = parts.contains(&"ctrl") || parts.contains(&"control");
    let req_alt = parts.contains(&"alt") || parts.contains(&"option");
    let req_shift = parts.contains(&"shift");
    let req_win = parts.contains(&"win") || parts.contains(&"super");

    if ctrl != req_ctrl || alt != req_alt || shift != req_shift || win != req_win {
        return false;
    }

    match btn {
        MouseBtn::Middle => parts.contains(&"middle") || parts.contains(&"wheel") || parts.contains(&"mouse3"),
        MouseBtn::X1 => parts.contains(&"x1") || parts.contains(&"mouse4") || parts.contains(&"back"),
        MouseBtn::X2 => parts.contains(&"x2") || parts.contains(&"mouse5") || parts.contains(&"forward"),
        MouseBtn::Left => parts.contains(&"left") || parts.contains(&"mouse1"),
        MouseBtn::Right => parts.contains(&"right") || parts.contains(&"mouse2"),
    }
}

fn format_recorded_trigger(btn: MouseBtn) -> String {
    let (ctrl, alt, shift, win) = get_modifier_keys();
    let mut parts = Vec::new();
    if ctrl { parts.push("Ctrl"); }
    if alt { parts.push("Alt"); }
    if shift { parts.push("Shift"); }
    if win { parts.push("Win"); }
    let btn_name = match btn {
        MouseBtn::Middle => "middle",
        MouseBtn::X1 => "x1",
        MouseBtn::X2 => "x2",
        MouseBtn::Left => "left",
        MouseBtn::Right => "right",
    };
    parts.push(btn_name);
    parts.join("+")
}


unsafe extern "system" fn mouse_hook_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    let chain = || CallNextHookEx(None, code, wparam, lparam);
    if code < 0 {
        return chain();
    }

    let message = wparam.0 as u32;
    let data = &*(lparam.0 as *const MSLLHOOKSTRUCT);

    // Rovyl safeguard: our own handed-back synthetic clicks go through without being swallowed or reinterpreted
    if data.dwExtraInfo == SYNTHETIC_TAG {
        return chain();
    }

    if !SHUTTING_DOWN.load(Ordering::Relaxed) {
        MOUSE_HOOK_LAST_EVENT_MS.store(hook_tick_ms(), Ordering::Relaxed);
    }

    if message == WM_MOUSEMOVE && !SHUTTING_DOWN.load(Ordering::Relaxed) {
        let cursor = data.pt;
        queue_cursor(cursor);
        // WM_MOUSEMOVE hold-mode trigger check: flick/drag opens the wheel immediately
        if MOUSE_RADIAL_HOLD_ARMED.load(Ordering::Acquire)
            && !MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
        {
            let down_pt = unpack_cursor(MOUSE_RADIAL_DOWN_POINT.load(Ordering::Relaxed));
            let dx = cursor.x - down_pt.x;
            let dy = cursor.y - down_pt.y;
            let dist_sq = dx * dx + dy * dy;
            let down_time = MOUSE_RADIAL_DOWN_TIME.load(Ordering::Relaxed);
            let held_ms = hook_tick_ms() - down_time;
            if dist_sq >= HOLD_SLOP_PX * HOLD_SLOP_PX || held_ms >= HOLD_TRIGGER_DELAY_MS {
                MOUSE_RADIAL_MENU_OPEN.store(true, Ordering::Relaxed);
                if let Some(app) = MOUSE_HOOK_APP_HANDLE.get().or_else(|| WINDOW_CHANGE_APP_HANDLE.get()) {
                    let app_clone = app.clone();
                    std::thread::spawn(move || {
                        crate::commands::show_overlay_for_radial(&app_clone, down_pt.x, down_pt.y);
                    });
                }
            }
        }
        maybe_trigger_converter_drag(cursor);
    }

    // 1. Mouse Button Recording (when user clicks Record in Settings)
    if MOUSE_RADIAL_RECORDING.load(Ordering::Relaxed) {
        if let Some((btn, true)) = classify_mouse_msg(message, data.mouseData) {
            let (ctrl, alt, shift, win) = get_modifier_keys();
            let is_bare_left_or_right = matches!(btn, MouseBtn::Left | MouseBtn::Right) && !ctrl && !alt && !shift && !win;
            if !is_bare_left_or_right {
                let recorded = format_recorded_trigger(btn);
                MOUSE_RADIAL_RECORDING.store(false, Ordering::Relaxed);
                if let Some(app) = MOUSE_HOOK_APP_HANDLE.get().or_else(|| WINDOW_CHANGE_APP_HANDLE.get()) {
                    let app_clone = app.clone();
                    std::thread::spawn(move || {
                        let _ = crate::commands::save_setting(
                            app_clone.clone(),
                            "zenith-mouse-trigger-button".into(),
                            serde_json::Value::String(recorded.clone()),
                        );
                        let _ = app_clone.emit("mouse-trigger-recorded", recorded);
                    });
                }
                return windows::Win32::Foundation::LRESULT(1);
            }
        }
    }

    // 1b. Converter Donut wheel & optional right-click flip while overlay is open
    // (intercepted at hook level so OLE DoDragDrop never swallows WM_MOUSEWHEEL).
    if !SHUTTING_DOWN.load(Ordering::Relaxed)
        && crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed)
    {
        const WM_MOUSEWHEEL_MSG: u32 = 0x020A;
        const WM_RBUTTONDOWN_MSG: u32 = 0x0204;
        const WM_RBUTTONUP_MSG: u32 = 0x0205;

        if message == WM_MOUSEWHEEL_MSG {
            let delta = ((data.mouseData >> 16) & 0xFFFF) as i16;
            if delta != 0 {
                if let Some(app) = MOUSE_HOOK_APP_HANDLE
                    .get()
                    .or_else(|| WINDOW_CHANGE_APP_HANDLE.get())
                {
                    crate::converter::emit_converter_flip_throttled(app);
                }
                return windows::Win32::Foundation::LRESULT(1);
            }
        }

        let cfg = crate::converter::get_converter_drag_config();
        if cfg.flip_key == crate::converter::ConverterFlipKey::RightClick
            && cfg.trigger_key != crate::converter::ConverterTriggerKey::RightDrag
        {
            if message == WM_RBUTTONDOWN_MSG {
                crate::converter::CONVERTER_FLIP_RIGHT_SWALLOWED.store(true, Ordering::Release);
                if let Some(app) = MOUSE_HOOK_APP_HANDLE
                    .get()
                    .or_else(|| WINDOW_CHANGE_APP_HANDLE.get())
                {
                    crate::converter::emit_converter_flip_throttled(app);
                }
                return windows::Win32::Foundation::LRESULT(1);
            }
            if message == WM_RBUTTONUP_MSG
                && crate::converter::CONVERTER_FLIP_RIGHT_SWALLOWED.swap(false, Ordering::AcqRel)
            {
                return windows::Win32::Foundation::LRESULT(1);
            }
        }
    }

    // 2. Mouse Radial Menu Trigger (Rovyl state machine)
    if let Some((btn, is_down)) = classify_mouse_msg(message, data.mouseData) {
        if let Some(app) = MOUSE_HOOK_APP_HANDLE.get().or_else(|| WINDOW_CHANGE_APP_HANDLE.get()) {
            let cfg = MOUSE_HOOK_CONFIG
                .get()
                .and_then(|lock| lock.try_read().ok().map(|g| g.clone()))
                .unwrap_or_default();
            if cfg.radial_enabled {
                if matches_mouse_trigger(btn, &cfg.trigger_btn) {
                    // Game mode protection
                    let fg_fs = CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed);
                    let blocked = if cfg.game_mode_enabled && fg_fs {
                        if cfg.game_mode_scope == "all" {
                            true
                        } else {
                            let fg_exe = CURRENT_FOREGROUND_EXE
                                .get()
                                .and_then(|m| m.try_lock().ok().map(|g| g.clone()))
                                .unwrap_or_default();
                            (!fg_exe.is_empty()
                                && cfg.game_mode_blocked_apps.iter().any(|b| b == &fg_exe))
                                || (cfg.game_mode_auto_detect
                                    && !fg_exe.is_empty()
                                    && !is_non_game_fullscreen_exe(&fg_exe))
                        }
                    } else {
                        false
                    };

                    if !blocked {
                        let cursor_pt = data.pt;
                        let btn_ordinal = mouse_btn_ordinal(btn);

                        if cfg.trigger_mode == "hold" {
                            if is_down {
                                MOUSE_RADIAL_DOWN_TIME.store(hook_tick_ms(), Ordering::Relaxed);
                                MOUSE_RADIAL_DOWN_POINT.store(pack_cursor(cursor_pt), Ordering::Relaxed);
                                MOUSE_RADIAL_ARMED_BTN.store(btn_ordinal, Ordering::Relaxed);
                                MOUSE_RADIAL_HOLD_ARMED.store(true, Ordering::Release);
                                MOUSE_RADIAL_MENU_OPEN.store(false, Ordering::Relaxed);
                                return windows::Win32::Foundation::LRESULT(1);
                            } else if MOUSE_RADIAL_HOLD_ARMED.swap(false, Ordering::AcqRel) || MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed) {
                                if MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed) {
                                    let down_time = MOUSE_RADIAL_DOWN_TIME.load(Ordering::Relaxed);
                                    let elapsed = hook_tick_ms() - down_time;
                                    let down_pt = unpack_cursor(MOUSE_RADIAL_DOWN_POINT.load(Ordering::Relaxed));
                                    let dx = cursor_pt.x - down_pt.x;
                                    let dy = cursor_pt.y - down_pt.y;
                                    let dist_sq = dx * dx + dy * dy;

                                    // Short stationary tap: user wanted a native click (e.g. middle-click link/tab)
                                    if elapsed <= PASSTHROUGH_MAX_MS && dist_sq <= PASSTHROUGH_SLOP_PX * PASSTHROUGH_SLOP_PX {
                                        MOUSE_RADIAL_MENU_OPEN.store(false, Ordering::Relaxed);
                                        let app_clone = app.clone();
                                        std::thread::spawn(move || {
                                            crate::commands::close_radial_menu(app_clone);
                                        });
                                        inject_synthetic_mouse(btn_ordinal, true, true);
                                    } else {
                                        // Gesture confirmed: let RadialMenu resolve aim at release point, run Launch Echo / folder nav, or cancel on hub
                                        let (rel_x, rel_y) = screen_to_radial_css(cursor_pt.x, cursor_pt.y);
                                        let app_clone = app.clone();
                                        std::thread::spawn(move || {
                                            let _ = app_clone.emit(
                                                "radial-release",
                                                serde_json::json!({
                                                    "x": rel_x,
                                                    "y": rel_y,
                                                    "elapsed": elapsed
                                                }),
                                            );
                                        });
                                    }
                                } else {
                                    // Released before hold threshold without drag: pass through native click with ZERO overlay flash!
                                    inject_synthetic_mouse(btn_ordinal, true, true);
                                }
                                return windows::Win32::Foundation::LRESULT(1);
                            }
                        } else {
                            // Click mode
                            if is_down {
                                MOUSE_RADIAL_DOWN_TIME.store(hook_tick_ms(), Ordering::Relaxed);
                                MOUSE_RADIAL_DOWN_POINT.store(pack_cursor(cursor_pt), Ordering::Relaxed);
                                MOUSE_RADIAL_ARMED_BTN.store(btn_ordinal, Ordering::Relaxed);
                                MOUSE_RADIAL_CLICK_ARMED.store(true, Ordering::Release);
                                MOUSE_RADIAL_CLICK_INJECTED.store(0, Ordering::Release);
                                return windows::Win32::Foundation::LRESULT(1);
                            } else {
                                let was_armed = MOUSE_RADIAL_CLICK_ARMED.swap(false, Ordering::AcqRel);
                                let injected = MOUSE_RADIAL_CLICK_INJECTED.swap(0, Ordering::AcqRel);

                                if injected != 0 {
                                    // The DOWN was already injected mid-press: release the UP owed
                                    inject_synthetic_mouse(injected, false, true);
                                    if MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed) {
                                        MOUSE_RADIAL_MENU_OPEN.store(false, Ordering::Relaxed);
                                        let app_clone = app.clone();
                                        std::thread::spawn(move || {
                                            crate::commands::close_radial_menu(app_clone);
                                        });
                                    }
                                } else if was_armed {
                                    let down_time = MOUSE_RADIAL_DOWN_TIME.load(Ordering::Relaxed);
                                    let elapsed = hook_tick_ms() - down_time;
                                    let down_pt = unpack_cursor(MOUSE_RADIAL_DOWN_POINT.load(Ordering::Relaxed));
                                    let dx = cursor_pt.x - down_pt.x;
                                    let dy = cursor_pt.y - down_pt.y;
                                    let dist_sq = dx * dx + dy * dy;

                                    if elapsed < CLICK_HOLD_MS && dist_sq < CLICK_DRAG_PX * CLICK_DRAG_PX {
                                        let currently_open = MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed);
                                        let app_clone = app.clone();
                                        std::thread::spawn(move || {
                                            if !currently_open {
                                                crate::commands::show_overlay_for_radial(&app_clone, cursor_pt.x, cursor_pt.y);
                                            } else {
                                                crate::commands::close_radial_menu(app_clone);
                                            }
                                        });
                                    }
                                }
                                return windows::Win32::Foundation::LRESULT(1);
                            }
                        }
                    }
                } else if MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
                    && btn == MouseBtn::Right
                    && is_down
                {
                    // Right-click cancels and closes
                    let app_clone = app.clone();
                    std::thread::spawn(move || {
                        let _ = app_clone.emit("radial-cancel", ());
                    });
                    return windows::Win32::Foundation::LRESULT(1);
                }
            }
        }
    }

    // When Radial Menu is open, prevent background clicks from right/middle/x-buttons.
    // WM_LBUTTONDOWN is allowed through so it reaches the fullscreen overlay window and clicks radial items/scrim.
    if code >= 0 && MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed) {
        if wparam.0 == WM_RBUTTONDOWN as usize {
            if let Some(app) = MOUSE_HOOK_APP_HANDLE.get() {
                let app_clone = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = app_clone.emit("radial-cancel", ());
                });
            }
            return windows::Win32::Foundation::LRESULT(1);
        } else if wparam.0 == 0x0207 /* WM_MBUTTONDOWN */
            || wparam.0 == 0x020B /* WM_XBUTTONDOWN */
        {
            return windows::Win32::Foundation::LRESULT(1);
        }
    }

    // 3. Converter Ctrl+Drag / Right-Drag detection (never consumes underlying events)
    arm_converter_drag_if_eligible(message, data.pt);
    release_converter_drag_if_armed(message);

    // Start closes itself on the press of a click outside it, the dock's
    // Start button included, before that click reaches Zenith. The hook sees
    // the press first, so it records whether Start was open for the click to
    // use. A cheap foreground check, and only on presses.
    if code >= 0 && wparam.0 == WM_LBUTTONDOWN as usize {
        START_OPEN_AT_PRESS.store(CURRENT_START_MENU_OPEN.load(Ordering::Relaxed), Ordering::Relaxed);
    }
    // A dock menu or the Add App popup closes when you press outside it. The
    // dock window's region keeps it from catching that press, so the dock
    // can't see it; tell it here. The flag is cleared now, so it can't be left
    // set even if the dock webview never answers.
    if code >= 0
        && (wparam.0 == WM_LBUTTONDOWN as usize || wparam.0 == WM_RBUTTONDOWN as usize)
        && MENU_IS_OPEN.load(Ordering::Relaxed)
    {
        let point = (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt;
        if !dock_takes_press(point) {
            MENU_IS_OPEN.store(false, Ordering::Relaxed);
            if let Some(app) = WINDOW_CHANGE_APP_HANDLE.get().cloned() {
                // Off the hook thread: a low-level hook must return quickly.
                std::thread::spawn(move || {
                    let _ = app.emit("dock-dismiss-menu", ());
                });
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Whether the dock window takes a press at `point`: it isn't click-through
/// and the point is inside its window region. Such a press reaches the dock,
/// which closes its menus itself.
unsafe fn dock_takes_press(point: windows::Win32::Foundation::POINT) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    let hwnd = HWND(DOCK_HWND.load(Ordering::Relaxed) as *mut _);
    if hwnd.0.is_null() || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0 {
        return false;
    }
    let mut bounds = RECT::default();
    if GetWindowRect(hwnd, &mut bounds).is_err() {
        return false;
    }
    let region = CreateRectRgn(0, 0, 0, 0);
    // No region yet means the whole window.
    let inside = if GetWindowRgn(hwnd, region).0 == 0 {
        point.x >= bounds.left
            && point.x < bounds.right
            && point.y >= bounds.top
            && point.y < bounds.bottom
    } else {
        PtInRegion(region, point.x - bounds.left, point.y - bounds.top).as_bool()
    };
    let _ = DeleteObject(region.into());
    inside
}

fn cursor_over_converter_ring(ov_win: &tauri::WebviewWindow, cursor: windows::Win32::Foundation::POINT) -> bool {
    if !crate::converter::has_converter_progress_rect() {
        return false;
    }
    if let Ok(hwnd) = ov_win.hwnd() {
        let mut ov_rect = windows::Win32::Foundation::RECT::default();
        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut ov_rect) }
            .is_ok()
        {
            let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
            let scale = if dpi > 0 { (dpi as f64 / 96.0).max(0.25) } else { 1.0 };
            let rel_x = (cursor.x - ov_rect.left) as f64 / scale;
            let rel_y = (cursor.y - ov_rect.top) as f64 / scale;
            return crate::converter::is_point_in_converter_progress_rect(rel_x, rel_y);
        }
    }
    let (rx, ry) = screen_to_radial_css(cursor.x, cursor.y);
    crate::converter::is_point_in_converter_progress_rect(rx as f64, ry as f64)
}

fn is_at_monitor_left_edge(
    cursor_x: i32,
    cursor_y: i32,
    mon_x: i32,
    mon_y: i32,
    mon_h: i32,
    band_px: i32,
) -> bool {
    cursor_x >= mon_x
        && cursor_x <= mon_x + band_px
        && cursor_y >= mon_y
        && cursor_y <= mon_y + mon_h
}

fn is_at_monitor_right_edge(
    cursor_x: i32,
    cursor_y: i32,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_h: i32,
    band_px: i32,
) -> bool {
    cursor_x >= mon_x + mon_w - band_px
        && cursor_x < mon_x + mon_w
        && cursor_y >= mon_y
        && cursor_y <= mon_y + mon_h
}

fn cursor_crossed_past_left_edge(cursor_x: i32, mon_x: i32) -> bool {
    cursor_x < mon_x
}

fn cursor_crossed_past_right_edge(cursor_x: i32, mon_x: i32, mon_w: i32) -> bool {
    cursor_x >= mon_x + mon_w
}

fn process_mouse_position(app_handle: &AppHandle, cursor: windows::Win32::Foundation::POINT) {
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    let now = now_ms();
    {
        // While a capture UI (Snipping Tool) is up, Zenith is fully
        // click-through and skipped entirely so the tool owns the screen.
        if CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) {
            if let Some(hwnd) = app_handle
                .get_webview_window("main")
                .and_then(|w| w.hwnd().ok())
            {
                set_click_through(hwnd, true);
            }
            MH_LAST_MAIN_IGNORE.store(1, Ordering::Relaxed);
            if let Some(hwnd) = app_handle
                .get_webview_window("dock")
                .and_then(|w| w.hwnd().ok())
            {
                set_click_through(hwnd, true);
            }
            MH_LAST_DOCK_IGNORE.store(1, Ordering::Relaxed);
            if MH_LAST_OV_IGNORE.load(Ordering::Relaxed) != 1 {
                if let Some(hwnd) = app_handle
                    .get_webview_window("overlay")
                    .and_then(|w| w.hwnd().ok())
                {
                    set_click_through(hwnd, true);
                }
                MH_LAST_OV_IGNORE.store(1, Ordering::Relaxed);
            }
            if MH_LAST_EDGE_HOVER.swap(0, Ordering::Relaxed) != 0 {
                let _ = app_handle.emit("dock-edge-hover", false);
            }
            if MH_LAST_TOP_EDGE_HOVER.swap(0, Ordering::Relaxed) != 0 {
                let _ = app_handle.emit("notch-edge-hover", false);
            }
            return;
        }

        // Refresh cached monitor info every 1s
        if now - MH_LAST_MONITOR_UPDATE_MS.load(Ordering::Relaxed) > 1000 {
            if let Ok(Some(monitor)) = app_handle.primary_monitor() {
                let pos = *monitor.position();
                let size = *monitor.size();
                *crate::utils::lock_recover(&MH_CACHED_MON_POS) = Some((pos.x, pos.y));
                *crate::utils::lock_recover(&MH_CACHED_MON_SIZE) = Some((size.width, size.height));
                MH_LAST_MONITOR_UPDATE_MS.store(now, Ordering::Relaxed);
            }
        }

        let cached_pos = crate::utils::lock_recover(&MH_CACHED_MON_POS).unwrap_or((0, 0));
        let cached_size = crate::utils::lock_recover(&MH_CACHED_MON_SIZE).unwrap_or((1920, 1080));
        let mon_x = cached_pos.0;
        let mon_y = cached_pos.1;
        let mon_w = cached_size.0 as i32;
        let mon_h = cached_size.1 as i32;

        let fg_fs = CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed);

        // --- Dock Interaction ---
        update_dock_interaction(app_handle, cursor, now, fg_fs);

        // --- Main (TopBar) Interaction ---
        update_main_interaction(app_handle, cursor, now, fg_fs);

        // Expanded per-app volume mixer (if open) — the reported rect covers
        // the notch plus panel, so it keeps the card alive and clickable.
        let mixer_rect = volume_mixer_physical_rect_for(app_handle);
        let in_mixer = mixer_rect.is_some_and(|(rx, ry, rw, rh)| {
            cursor.x >= rx && cursor.x <= rx + rw && cursor.y >= ry && cursor.y <= ry + rh
        });

        let radial_menu_open = MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed);
        let converter_open = crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed);
        let overlays_work_mode =
            get_setting_str(app_handle, "zenith-overlays-work-mode").as_deref() == Some("true");
        let ctrl_held = !overlays_work_mode
            || is_vk_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL);

        // --- Left Edge (Volume) ---
        let dock_blocks_left =
            crate::utils::dock_enabled() && crate::utils::dock_position(app_handle) == "left";
        if !fg_fs && !radial_menu_open && !converter_open && !dock_blocks_left {
            let at_left_edge =
                is_at_monitor_left_edge(cursor.x, cursor.y, mon_x, mon_y, mon_h, 8);

            // The collapsed card extends past the 8px edge band, so once the
            // edge hover is established, keep it alive while the cursor is
            // over the card too (otherwise pausing on the mixer button lets
            // the hover expire and the HUD hides mid-click).
            let over_card = !at_left_edge
                && !in_mixer
                && MH_LAST_LEFT_EDGE_HOVER.load(Ordering::Relaxed) != 0
                && app_handle
                    .primary_monitor()
                    .ok()
                    .flatten()
                    .is_some_and(|m| {
                        let zenith_scale = crate::utils::get_zenith_scale(app_handle);
                        let ms = m.size();
                        let mp = m.position();
                        let sc = m.scale_factor() * zenith_scale;
                        let nw = (42.0 * sc) as i32;
                        let nh = (196.0 * sc) as i32;
                        let nx = mp.x;
                        let ny = mp.y + (ms.height as i32 / 2) - (nh / 2);
                        cursor.x >= nx
                            && cursor.x <= nx + nw
                            && cursor.y >= ny
                            && cursor.y <= ny + nh
                    });

            let left_edge_trigger =
                at_left_edge && (ctrl_held || MH_LAST_LEFT_EDGE_HOVER.load(Ordering::Relaxed) != 0);
            if left_edge_trigger || in_mixer || over_card {
                MH_LEFT_EXPIRY_MS.store(now + 500, Ordering::Relaxed);
            } else if cursor_crossed_past_left_edge(cursor.x, mon_x) {
                MH_LEFT_EXPIRY_MS.store(0, Ordering::Relaxed);
            }

            let final_left_hover = now < MH_LEFT_EXPIRY_MS.load(Ordering::Relaxed);
            let prev = MH_LAST_LEFT_EDGE_HOVER.load(Ordering::Relaxed);
            let new_val = if final_left_hover { 1 } else { 0 };
            if prev != new_val {
                let _ = app_handle.emit("volume-edge-hover", final_left_hover);
                MH_LAST_LEFT_EDGE_HOVER.store(new_val, Ordering::Relaxed);
            }
        } else {
            let prev = MH_LAST_LEFT_EDGE_HOVER.load(Ordering::Relaxed);
            if prev != 0 {
                let _ = app_handle.emit("volume-edge-hover", false);
                MH_LAST_LEFT_EDGE_HOVER.store(0, Ordering::Relaxed);
            }
        }

        // --- Right Edge (Brightness) ---
        let dock_blocks_right =
            crate::utils::dock_enabled() && crate::utils::dock_position(app_handle) == "right";
        if !fg_fs && !radial_menu_open && !converter_open && !dock_blocks_right {
            let at_right_edge =
                is_at_monitor_right_edge(cursor.x, cursor.y, mon_x, mon_y, mon_w, mon_h, 8);

            let right_edge_trigger =
                at_right_edge && (ctrl_held || MH_LAST_RIGHT_EDGE_HOVER.load(Ordering::Relaxed) != 0);
            let over_right_card = !at_right_edge
                && MH_LAST_RIGHT_EDGE_HOVER.load(Ordering::Relaxed) != 0
                && app_handle
                    .primary_monitor()
                    .ok()
                    .flatten()
                    .is_some_and(|m| {
                        let zenith_scale = crate::utils::get_zenith_scale(app_handle);
                        let ms = m.size();
                        let mp = m.position();
                        let sc = m.scale_factor() * zenith_scale;
                        let nw = (42.0 * sc) as i32;
                        let nh = (196.0 * sc) as i32;
                        let nx = mp.x + ms.width as i32 - nw;
                        let ny = mp.y + (ms.height as i32 / 2) - (nh / 2);
                        cursor.x >= nx
                            && cursor.x <= nx + nw
                            && cursor.y >= ny
                            && cursor.y <= ny + nh
                    });

            if right_edge_trigger || over_right_card {
                MH_RIGHT_EXPIRY_MS.store(now + 500, Ordering::Relaxed);
            } else if cursor_crossed_past_right_edge(cursor.x, mon_x, mon_w) {
                MH_RIGHT_EXPIRY_MS.store(0, Ordering::Relaxed);
            }

            let final_right_hover = now < MH_RIGHT_EXPIRY_MS.load(Ordering::Relaxed);
            let prev = MH_LAST_RIGHT_EDGE_HOVER.load(Ordering::Relaxed);
            let new_val = if final_right_hover { 1 } else { 0 };
            if prev != new_val {
                let _ = app_handle.emit("brightness-edge-hover", final_right_hover);
                MH_LAST_RIGHT_EDGE_HOVER.store(new_val, Ordering::Relaxed);
            }
        } else {
            let prev = MH_LAST_RIGHT_EDGE_HOVER.load(Ordering::Relaxed);
            if prev != 0 {
                let _ = app_handle.emit("brightness-edge-hover", false);
                MH_LAST_RIGHT_EDGE_HOVER.store(0, Ordering::Relaxed);
            }
        }

        // --- Overlay Cycle Key (for same-side overlays) ---
        if crate::state::OVERLAY_ACTIVE_SIDE.load(Ordering::Relaxed) != 0
            && !radial_menu_open
            && !converter_open
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                VK_MENU, VK_SHIFT, VK_SPACE, VK_TAB,
            };
            let cycle_vk = match get_setting_str(app_handle, "zenith-overlays-cycle-key")
                .as_deref()
                .unwrap_or("alt")
            {
                "alt" => Some(VK_MENU),
                "tab" => Some(VK_TAB),
                "shift" => Some(VK_SHIFT),
                "space" => Some(VK_SPACE),
                _ => None,
            };
            if let Some(vk) = cycle_vk {
                let down = is_vk_down(vk);
                let was_down = MH_OVERLAY_CYCLE_KEY_DOWN.swap(down, Ordering::Relaxed);
                if down && !was_down {
                    let _ = app_handle.emit_to("overlay", "overlay-cycle", ());
                }
            } else {
                MH_OVERLAY_CYCLE_KEY_DOWN.store(false, Ordering::Relaxed);
            }
        } else {
            MH_OVERLAY_CYCLE_KEY_DOWN.store(false, Ordering::Relaxed);
        }

        // --- Overlay cursor passthrough ---
        if let Some(ov_win) = app_handle.get_webview_window("overlay") {
            let radial_open = MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed);
            if radial_open || converter_open {
                // When Radial Menu or Converter Donut is open, overlay must capture clicks/hovers/OLE drops (NEVER click-through!)
                let prev = MH_LAST_OV_IGNORE.load(Ordering::Relaxed);
                if prev != 0 {
                    if let Ok(hwnd) = ov_win.hwnd() {
                        re_assert_topmost(hwnd);
                        set_click_through(hwnd, false);
                    }
                    if converter_open && !radial_open {
                        crate::commands::keep_notch_above_overlay();
                    }
                    MH_LAST_OV_IGNORE.store(0, Ordering::Relaxed);
                }
                if radial_open {
                    // Forward live OS cursor coordinates to RadialMenu (crucial for Hold mode where OS mouse capture is on the background window)
                    let packed = pack_cursor(cursor);
                    if LAST_RADIAL_EMIT_CURSOR.swap(packed, Ordering::Relaxed) != packed {
                        let (rel_x, rel_y) = screen_to_radial_css(cursor.x, cursor.y);
                        let _ = app_handle.emit(
                            "radial-move",
                            serde_json::json!({ "x": rel_x, "y": rel_y }),
                        );
                    }
                }
            } else if fg_fs {
                let prev = MH_LAST_OV_IGNORE.load(Ordering::Relaxed);
                if let Ok(hwnd) = ov_win.hwnd() {
                    if prev != 1 {
                        re_assert_topmost(hwnd);
                    }
                    set_click_through(hwnd, true);
                }
                MH_LAST_OV_IGNORE.store(1, Ordering::Relaxed);
            } else {
                // The overlay applies `zenith-scale` as CSS zoom, so the cards
                // are larger than 42x196 CSS px for non-default scales.
                let zenith_scale = crate::utils::get_zenith_scale(app_handle);
                let over_left = in_mixer
                    || if let Ok(Some(m)) = ov_win.primary_monitor() {
                        let ms = m.size();
                        let mp = m.position();
                        let sc = m.scale_factor() * zenith_scale;
                        let nw = (42.0 * sc) as i32;
                        let nh = (196.0 * sc) as i32;
                        let nx = mp.x;
                        let ny = mp.y + (ms.height as i32 / 2) - (nh / 2);
                        cursor.x >= nx
                            && cursor.x <= nx + nw
                            && cursor.y >= ny
                            && cursor.y <= ny + nh
                    } else {
                        false
                    };

                let over_right = if let Ok(Some(m)) = ov_win.primary_monitor() {
                    let ms = m.size();
                    let mp = m.position();
                    let sc = m.scale_factor() * zenith_scale;
                    let nw = (42.0 * sc) as i32;
                    let nh = (196.0 * sc) as i32;
                    let nx = mp.x + ms.width as i32 - nw;
                    let ny = mp.y + (ms.height as i32 / 2) - (nh / 2);
                    cursor.x >= nx && cursor.x <= nx + nw && cursor.y >= ny && cursor.y <= ny + nh
                } else {
                    false
                };

                let over_converter_ring = cursor_over_converter_ring(&ov_win, cursor);
                let should_ignore = !(over_left || over_right || over_converter_ring);
                let prev = MH_LAST_OV_IGNORE.load(Ordering::Relaxed);
                let new_val = if should_ignore { 1 } else { 0 };
                if prev != new_val {
                    if let Ok(hwnd) = ov_win.hwnd() {
                        re_assert_topmost(hwnd);
                    }
                    MH_LAST_OV_IGNORE.store(new_val, Ordering::Relaxed);
                }
                // Every update, as for the notch and dock.
                if let Ok(hwnd) = ov_win.hwnd() {
                    set_click_through(hwnd, should_ignore);
                }
            }
        }
    }
}

pub fn trigger_app_scan() {
    if IS_SCANNING.load(Ordering::Relaxed) {
        return;
    }
    IS_SCANNING.store(true, Ordering::Relaxed);

    std::thread::spawn(|| {
        use windows::Win32::System::Com::{
            CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
        };
        use windows::Win32::UI::Shell::{
            FOLDERID_AppsFolder, IEnumIDList, ILCombine, ILFree, IShellFolder, SHGetDesktopFolder,
            SHGetKnownFolderIDList, SHGetNameFromIDList, SIGDN_DESKTOPABSOLUTEPARSING,
            SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_URL,
        };
        let mut apps = Vec::new();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            // Use a scope to ensure COM objects are dropped before CoUninitialize
            {
                if let Ok(pidl_apps) = SHGetKnownFolderIDList(&FOLDERID_AppsFolder, 0, None) {
                    if let Ok(desktop) = SHGetDesktopFolder() {
                        if let Ok(apps_folder) =
                            desktop.BindToObject::<_, IShellFolder>(pidl_apps, None)
                        {
                            let mut enum_id: Option<IEnumIDList> = None;
                            let res = apps_folder.EnumObjects(
                                HWND(std::ptr::null_mut()),
                                (windows::Win32::UI::Shell::SHCONTF_FOLDERS.0
                                    | windows::Win32::UI::Shell::SHCONTF_NONFOLDERS.0)
                                    as u32,
                                &mut enum_id,
                            );

                            if res.is_ok() {
                                if let Some(enum_id) = enum_id {
                                    // Must be a real array the enumerator can write into;
                                    // `&mut [pidl_item]` would write into a temporary copy.
                                    let mut pidl_buf: [*mut windows::Win32::UI::Shell::Common::ITEMIDLIST; 1] =
										[std::ptr::null_mut()];
                                    let mut fetched = 0;
                                    while enum_id.Next(&mut pidl_buf, Some(&mut fetched)).is_ok()
                                        && fetched > 0
                                    {
                                        let pidl_item = pidl_buf[0];
                                        pidl_buf[0] = std::ptr::null_mut();
                                        if pidl_item.is_null() {
                                            continue;
                                        }

                                        // Child PIDLs from EnumObjects are relative; SHGetNameFromIDList
                                        // needs an absolute PIDL, otherwise every call fails with E_INVALIDARG.
                                        let absolute_pidl = ILCombine(
                                            Some(pidl_apps as *const _),
                                            Some(pidl_item as *const _),
                                        );
                                        if absolute_pidl.is_null() {
                                            CoTaskMemFree(Some(pidl_item as *const _));
                                            continue;
                                        }

                                        let name = if let Ok(n_ptr) =
                                            SHGetNameFromIDList(absolute_pidl, SIGDN_NORMALDISPLAY)
                                        {
                                            let s = String::from_utf16_lossy(
                                                windows::core::PCWSTR(n_ptr.0).as_wide(),
                                            );
                                            CoTaskMemFree(Some(n_ptr.0 as *const _));
                                            s
                                        } else {
                                            "Unknown".to_string()
                                        };

                                        // Parsing name: a full exe path for Win32 apps, an
                                        // AppUserModelID for packaged apps (Store/UWP/PWAs).
                                        let path = if let Ok(p_ptr) = SHGetNameFromIDList(
                                            absolute_pidl,
                                            SIGDN_DESKTOPABSOLUTEPARSING,
                                        ) {
                                            let s = String::from_utf16_lossy(
                                                windows::core::PCWSTR(p_ptr.0).as_wide(),
                                            );
                                            CoTaskMemFree(Some(p_ptr.0 as *const _));
                                            s
                                        } else if let Ok(p_ptr) =
                                            SHGetNameFromIDList(absolute_pidl, SIGDN_FILESYSPATH)
                                        {
                                            let s = String::from_utf16_lossy(
                                                windows::core::PCWSTR(p_ptr.0).as_wide(),
                                            );
                                            CoTaskMemFree(Some(p_ptr.0 as *const _));
                                            s
                                        } else if let Ok(p_ptr) =
                                            SHGetNameFromIDList(absolute_pidl, SIGDN_URL)
                                        {
                                            let s = String::from_utf16_lossy(
                                                windows::core::PCWSTR(p_ptr.0).as_wide(),
                                            );
                                            CoTaskMemFree(Some(p_ptr.0 as *const _));
                                            s
                                        } else {
                                            name.clone()
                                        };
                                        // Classic programs under Program Files come back as
                                        // `{known-folder GUID}\…\app.exe`; store the real path
                                        // so launching, icons and exe matching all work.
                                        let path = if path.starts_with('{') {
                                            crate::tray::resolve_path(&path)
                                                .filter(|p| std::path::Path::new(p).exists())
                                                .unwrap_or(path)
                                        } else {
                                            path
                                        };

                                        if is_launchable_entry(&name, &path) {
                                            // AUMIDs have no executable of their own; storing the
                                            // whole id here would make exe-name matching think any
                                            // browser window belongs to this app.
                                            let executable =
                                                if path.contains('\\') || path.contains('/') {
                                                    std::path::Path::new(&path)
                                                        .file_name()
                                                        .and_then(|n| n.to_str())
                                                        .map(|s| s.to_string())
                                                } else {
                                                    None
                                                };
                                            apps.push(AppInfo {
                                                name,
                                                path,
                                                icon: None,
                                                is_running: false,
                                                hwnd: None,
                                                executable,
                                                all_hwnds: None,
                                                monitor_id: None,
                                                all_monitors: None,
                                            });
                                        }
                                        ILFree(Some(absolute_pidl as *const _));
                                        CoTaskMemFree(Some(pidl_item as *const _));
                                    }
                                }
                            }
                        }
                    }
                    CoTaskMemFree(Some(pidl_apps as *const _));
                }
            } // Close COM scope
            CoUninitialize();
        }

        // Scan Start Menu .lnk shortcuts (depth-limited, no .exe scanning)
        // This catches Win32 apps that FOLDERID_AppsFolder may miss
        let mut start_menu_dirs: Vec<String> = Vec::new();
        if let Ok(programdata) = std::env::var("PROGRAMDATA") {
            start_menu_dirs.push(format!(
                r"{}\Microsoft\Windows\Start Menu\Programs",
                programdata
            ));
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            start_menu_dirs.push(format!(
                r"{}\Microsoft\Windows\Start Menu\Programs",
                appdata
            ));
        }

        // Shortcut resolution uses IShellLinkW, which needs COM on this thread.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        for dir in &start_menu_dirs {
            let root = std::path::Path::new(dir);
            if root.exists() {
                collect_shortcuts(root, &mut apps, 0);
            }
        }
        unsafe {
            CoUninitialize();
        }

        if let Some(c) = INSTALLED_APPS_CACHE.get() {
            if let Ok(mut lock) = c.lock() {
                *lock = apps;
            }
        }
        IS_SCANNING.store(false, Ordering::Relaxed);
        // Pinned dock items saved under their executable's name pick up their
        // Start menu name once this list exists (see refresh_pinned_names).
        if let Some(app) = crate::state::DISPLAY_MONITOR_HANDLE.get() {
            let _ = app.emit("installed-apps-updated", ());
        }
    });
}

/// Filters out shell entries that are not real launchable apps (web links,
/// documents, protocol handlers, helpers) so the add-app list stays clean.
fn is_launchable_entry(name: &str, path: &str) -> bool {
    if name.is_empty() || name == "Unknown" || is_helper_name(name) {
        return false;
    }
    let lower = path.to_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file:")
        || lower.starts_with("steam:")
        || lower.starts_with("::{")
        || (lower.starts_with("shell:") && !lower.starts_with("shell:appsfolder"))
    {
        return false;
    }
    true
}

/// Companion/helper entries nobody pins: uninstallers, installers, help and
/// documentation, troubleshooters. Matched on whole words only — substring
/// matching would nuke legit names like "Helper" or "Remover".
fn is_helper_name(name: &str) -> bool {
    const HELPER_WORDS: &[&str] = &[
        "uninstall",
        "uninstaller",
        "installer",
        "setup",
        "help",
        "readme",
        "manual",
        "documentation",
        "troubleshoot",
        "troubleshooting",
        "repair",
    ];
    let lower = name.to_lowercase();
    if lower.contains("release notes") {
        return true;
    }
    lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|token| HELPER_WORDS.contains(&token))
}

fn collect_shortcuts(dir: &std::path::Path, apps: &mut Vec<AppInfo>, depth: i32) {
    if depth > 3 {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_shortcuts(&path, apps, depth + 1);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            {
                let Some(stem) = path.file_stem() else {
                    continue;
                };
                let name = stem.to_string_lossy().to_string();
                if is_helper_name(&name) || name.starts_with("Install") {
                    continue;
                }

                // Keep the .lnk itself: its args identify PWAs and arguments must be
                // passed through when launching. The resolved target is stored as the
                // executable name so pinned entries still match running windows.
                let path_str = path.to_string_lossy().to_string();
                let executable =
                    crate::utils::resolve_shortcut(&path_str).and_then(|(target, _args)| {
                        let file = std::path::Path::new(&target)
                            .file_name()
                            .and_then(|n| n.to_str())?
                            .to_string();
                        // UWP shortcuts launch explorer.exe with a shell:AppsFolder argument;
                        // storing that would wrongly match File Explorer windows.
                        if file.eq_ignore_ascii_case("explorer.exe") {
                            None
                        } else {
                            Some(file)
                        }
                    });

                if !apps.iter().any(|a| a.name == name || a.path == path_str) {
                    apps.push(AppInfo {
                        name,
                        path: path_str,
                        icon: None,
                        is_running: false,
                        hwnd: None,
                        executable,
                        all_hwnds: None,
                        monitor_id: None,
                        all_monitors: None,
                    });
                }
            }
        }
    }
}

pub fn sync_overlays(app: &AppHandle) {
    // Don't reposition while splash is playing
    if crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed) {
        return;
    }
    // Full-screen overlay — notches render at left/right edges via CSS
    // The window covers the entire primary monitor so it never needs repositioning
    if let Some(ov_win) = app.get_webview_window("overlay") {
        if let Some(monitor) = crate::utils::get_target_monitor(app, "zenith-notch-display") {
            let size = monitor.size();
            let pos = monitor.position();
            let _ = ov_win.set_position(tauri::PhysicalPosition::new(pos.x, pos.y));
            let _ = ov_win.set_size(tauri::PhysicalSize::new(size.width, size.height));
            if let Ok(hwnd) = ov_win.hwnd() {
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::{
                        SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
                    };
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        pos.x,
                        pos.y,
                        size.width as i32,
                        size.height as i32,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
            }
        }
        if let Ok(hwnd) = ov_win.hwnd() {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::SetWindowTextW;
                use windows::core::w;
                let _ = SetWindowTextW(hwnd, w!(""));
            }
            re_assert_topmost(hwnd);
        }
    }
}

pub fn register_appbar(window: tauri::WebviewWindow) {
    if let Some(monitor) = crate::utils::get_target_monitor(window.app_handle(), "zenith-notch-display") {
        let m_size = monitor.size();
        let m_pos = monitor.position();
        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        let scale = monitor.scale_factor();
        let zenith_scale =
            crate::utils::notch_scale_for(crate::utils::get_zenith_scale(window.app_handle()), &monitor);
        let ph = ((420.0 * zenith_scale) * scale) as i32;
        // Scale the reserved top screen space; a floating notch sits lower.
        let fixed_wings =
            crate::utils::get_setting_str(window.app_handle(), "zenith-notch-fixed-wings")
                .map(|v| v == "true")
                .unwrap_or(false);
        let reserved = if fixed_wings {
            36.0
        } else {
            crate::utils::notch_reserved_height(crate::utils::notch_floating(window.app_handle()))
        };
        let pr = ((reserved * zenith_scale) * scale) as i32;

        unsafe {
            use windows::Win32::Foundation::RECT;
            use windows::Win32::UI::Shell::{
                SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
            };
            use windows::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, GetWindowRect, RegisterWindowMessageW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, WS_EX_NOACTIVATE as WS_EX_NA,
                WS_EX_TOOLWINDOW,
            };

            // Set styles first
            let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
            ex_style |= (WS_EX_TOOLWINDOW.0 | WS_EX_NA.0) as usize;
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);

            let callback_message = RegisterWindowMessageW(windows::core::w!("ZenithNotchAppBar"));
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: hwnd,
                uCallbackMessage: if callback_message != 0 { callback_message } else { 0x8041 },
                ..Default::default()
            };

            let frontend_ready = NOTCH_FRONTEND_READY.load(Ordering::Relaxed);
            if !frontend_ready {
                crate::diagnostics::record(
                    "main_appbar",
                    "deferred until the notch frontend reports ready",
                );
            }
            if frontend_ready && !MAIN_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
                let registered = SHAppBarMessage(ABM_NEW, &mut abd);
                crate::diagnostics::record(
                    "main_appbar",
                    &format!("registration_result={registered}"),
                );
                if registered == 0 {
                    eprintln!("Zenith: notch AppBar registration failed");
                } else {
                    MAIN_APPBAR_REGISTERED.store(true, Ordering::Relaxed);
                }
            }

            abd.uEdge = ABE_TOP;
            abd.rc = RECT {
                left: m_pos.x,
                top: m_pos.y,
                right: m_pos.x + m_size.width as i32,
                bottom: m_pos.y + pr,
            };

            if MAIN_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                SHAppBarMessage(ABM_SETPOS, &mut abd);
            }

            // Use the shell-approved rect for the final position, but keep our ph height for the window
            let final_width = abd.rc.right - abd.rc.left;

            let mut current_rect = RECT::default();
            let mut already_positioned = false;
            if GetWindowRect(hwnd, &mut current_rect).is_ok() {
                let current_width = current_rect.right - current_rect.left;
                let current_height = current_rect.bottom - current_rect.top;
                if current_rect.left == abd.rc.left
                    && current_rect.top == abd.rc.top
                    && current_width == final_width
                    && current_height == ph
                {
                    already_positioned = true;
                }
            }

            if !already_positioned {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    abd.rc.left,
                    abd.rc.top,
                    final_width,
                    ph,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }

            // Re-assert topmost after repositioning — use re_assert_topmost instead of
            // set_always_on_top(true) to include SWP_NOACTIVATE and re-stamp WS_EX_NOACTIVATE.
            // This prevents WM_ACTIVATE from reaching WebView2, which caused zenith windows
            // to blank/hide when other windows were minimized or closed.
            re_assert_topmost(hwnd);

            if !window.is_visible().unwrap_or(false) {
                let _ = window.show();
            }
        }
    } else {
        let w = window.clone();
        tauri::async_runtime::spawn(async move {
            for _ in 0..10 {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                if crate::utils::get_target_monitor(w.app_handle(), "zenith-notch-display").is_some() {
                    // Reconcile rather than register directly: the notch mode
                    // may have changed while waiting for the monitor.
                    reconcile_main_appbar(w.app_handle());
                    break;
                }
            }
        });
    }
}

/// Serializes main AppBar register/unregister decisions. Mode switches and
/// display/power events can otherwise interleave between reading the notch mode
/// and applying it, leaving the reservation in the wrong state until the next
/// reconcile.
static MAIN_APPBAR_LOCK: Mutex<()> = Mutex::new(());

fn lock_main_appbar() -> std::sync::MutexGuard<'static, ()> {
    MAIN_APPBAR_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Apply a reservation decision to the main window. Callers must hold
/// `MAIN_APPBAR_LOCK`.
fn set_main_appbar_reservation(main_win: tauri::WebviewWindow, reserve: bool) {
    if reserve {
        register_appbar(main_win);
    } else if let Ok(hwnd) = main_win.hwnd() {
        // Ask the shell to remove the reservation unconditionally: the flag
        // may look clean while the shell still holds the strip.
        unregister_appbar_native(hwnd);
        MAIN_APPBAR_REGISTERED.store(false, Ordering::Relaxed);

        if let Some(monitor) = crate::utils::get_target_monitor(main_win.app_handle(), "zenith-notch-display") {
            let m_pos = monitor.position();
            let m_size = monitor.size();
            let scale = monitor.scale_factor();
            let zenith_scale =
                crate::utils::notch_scale_for(crate::utils::get_zenith_scale(main_win.app_handle()), &monitor);
            let target_height = (420.0 * zenith_scale * scale) as i32;
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{
                    SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
                };
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    m_pos.x,
                    m_pos.y,
                    m_size.width as i32,
                    target_height,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
        re_assert_topmost(hwnd);
    }
}

/// Whether the notch's 40px top strip should currently be reserved as an AppBar.
/// Only fixed mode reserves screen space; smart and peek hide the notch freely.
/// An unset mode defaults to fixed, matching SETTINGS.md and `re_register_appbars`.
pub(crate) fn notch_mode_reserves_work_area(mode: Option<&str>) -> bool {
    mode.map(|m| m == "fixed").unwrap_or(true)
}

/// Bring the main AppBar registration in line with the configured notch mode.
///
/// `MAIN_APPBAR_REGISTERED` can drift from the setting: a DPI/scale change used
/// to register the window unconditionally, and subsequent power/display events
/// kept re-registering it from the stale flag, leaving the work-area gap in
/// smart/peek mode until restart (issue #109). Deciding from the mode makes
/// every re-registration path self-healing.
pub fn reconcile_main_appbar(app: &AppHandle) {
    let _guard = lock_main_appbar();
    let enabled = get_setting_str(app, "zenith-notch-enabled").as_deref() != Some("false");
    let mode = get_setting_str(app, "zenith-notch-mode");
    if let Some(main_win) = app.get_webview_window("main") {
        set_main_appbar_reservation(
            main_win,
            enabled && notch_mode_reserves_work_area(mode.as_deref()),
        );
    }
}

/// Apply an explicit mode to the main AppBar. `change_notch_mode` knows the
/// target mode even when the settings cache has not caught up yet, so it cannot
/// rely on a reconcile read.
pub fn apply_main_appbar_mode(app: &AppHandle, reserve: bool) {
    let _guard = lock_main_appbar();
    if let Some(main_win) = app.get_webview_window("main") {
        set_main_appbar_reservation(main_win, reserve);
    }
}

pub fn register_dock_appbar(window: tauri::WebviewWindow) {
    register_dock_appbar_inner(window, 0);
}

static DOCK_APPBAR_LOCK: Mutex<()> = Mutex::new(());
static DOCK_APPBAR_HWNDS: std::sync::LazyLock<Mutex<std::collections::HashSet<isize>>> =
    std::sync::LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));

fn lock_dock_appbar() -> std::sync::MutexGuard<'static, ()> {
    DOCK_APPBAR_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn unregister_dock_appbar_hwnd(hwnd: HWND) {
    unregister_appbar_native(hwnd);
    let empty = if let Ok(mut set) = DOCK_APPBAR_HWNDS.lock() {
        set.remove(&(hwnd.0 as isize));
        set.is_empty()
    } else {
        true
    };
    if empty {
        DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    }
}

pub fn unregister_dock_appbar_window(hwnd: HWND) {
    let _guard = lock_dock_appbar();
    unregister_dock_appbar_hwnd(hwnd);
}

pub fn disable_dock_appbar(window: tauri::WebviewWindow) {
    let _guard = lock_dock_appbar();
    let _ = window.hide();
    if let Ok(hwnd) = window.hwnd() {
        unregister_dock_appbar_hwnd(hwnd);
    } else {
        DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    }
}

pub fn register_dock_appbar_on_monitor(window: tauri::WebviewWindow, monitor: tauri::Monitor) {
    register_dock_appbar_on_monitor_inner(window, Some(monitor), 0);
}

pub fn register_all_dock_appbars(app: &AppHandle) {
    if !crate::utils::dock_enabled() {
        return;
    }
    let dock_display = crate::utils::get_setting_str(app, "zenith-dock-display")
        .unwrap_or_else(|| "all".to_string());
    let monitors = app.available_monitors().unwrap_or_default();
    if dock_display == "all" && monitors.len() > 1 {
        let count = monitors.len();
        for (idx, monitor) in monitors.into_iter().enumerate() {
            let win_label = if idx == 0 {
                "dock".to_string()
            } else {
                format!("dock-{}", idx + 1)
            };
            if let Some(win) = app.get_webview_window(&win_label) {
                register_dock_appbar_on_monitor(win, monitor);
            }
        }
        for idx in count..5 {
            let win_label = format!("dock-{}", idx + 1);
            if let Some(win) = app.get_webview_window(&win_label) {
                if let Ok(hwnd) = win.hwnd() {
                    let _guard = lock_dock_appbar();
                    unregister_dock_appbar_hwnd(hwnd);
                }
            }
        }
    } else {
        for (label, win) in app.webview_windows() {
            if label.starts_with("dock-") {
                if let Ok(hwnd) = win.hwnd() {
                    let _guard = lock_dock_appbar();
                    unregister_dock_appbar_hwnd(hwnd);
                }
            }
        }
        if let Some(dock_win) = app.get_webview_window("dock") {
            register_dock_appbar(dock_win);
        }
    }
}

pub fn unregister_all_dock_appbars(app: &AppHandle) {
    let _guard = lock_dock_appbar();
    for (label, win) in app.webview_windows() {
        if label == "dock" || label.starts_with("dock-") {
            if let Ok(hwnd) = win.hwnd() {
                unregister_appbar_native(hwnd);
            }
        }
    }
    if let Ok(mut set) = DOCK_APPBAR_HWNDS.lock() {
        for hwnd_val in set.drain() {
            unregister_appbar_native(HWND(hwnd_val as *mut _));
        }
    }
    DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
}

fn register_dock_appbar_inner(window: tauri::WebviewWindow, attempt: i32) {
    register_dock_appbar_on_monitor_inner(window, None, attempt);
}

fn register_dock_appbar_on_monitor_inner(
    window: tauri::WebviewWindow,
    explicit_monitor: Option<tauri::Monitor>,
    attempt: i32,
) {
    // Registration retries may outlive a settings change that disabled the dock.
    if !crate::utils::dock_enabled() {
        return;
    }
    if get_setting_str(window.app_handle(), "zenith-dock-mode").as_deref() != Some("fixed") {
        return;
    }
    let resolved_monitor = explicit_monitor
        .clone()
        .or_else(|| crate::utils::get_target_monitor(window.app_handle(), "zenith-dock-display"));
    if let Some(monitor) = resolved_monitor {
        let m_size = monitor.size();
        let m_pos = monitor.position();
        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        let scale = monitor.scale_factor();

        // ph = full physical window height. outer_size() can return 0 before the
        // window has rendered. Never guess a value — bail and let the retry wrapper handle it.
        let ph = window.outer_size().map(|s| s.height as i32).unwrap_or(0);
        if ph <= 0 {
            if attempt < 10 {
                let w = window.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    register_dock_appbar_on_monitor_inner(w, explicit_monitor, attempt + 1);
                });
            }
            return;
        }

        let pr = (crate::utils::get_dock_reserved_logical_height(window.app_handle()) * scale) as i32;

        // Serialize with disable_dock_appbar, then check the setting again.
        // A pending registration must not outlive a dock-disable request.
        let _guard = lock_dock_appbar();
        if !crate::utils::dock_enabled() {
            return;
        }

        unsafe {
            use windows::Win32::Foundation::RECT;
            use windows::Win32::UI::Shell::{
                SHAppBarMessage, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABM_NEW, ABM_QUERYPOS,
                ABM_REMOVE, ABM_SETPOS, APPBARDATA,
            };
            use windows::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, GetWindowRect, RegisterWindowMessageW, SetWindowLongPtrW,
                SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
                WS_EX_NOACTIVATE as WS_EX_NA, WS_EX_TOOLWINDOW,
            };

            // Set extended styles (ToolWindow and NoActivate)
            let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
            ex_style |= (WS_EX_TOOLWINDOW.0 | WS_EX_NA.0) as usize;
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);

            let callback_message = RegisterWindowMessageW(windows::core::w!("ZenithDockAppBar"));
            if callback_message == 0 {
                return;
            }
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: hwnd,
                uCallbackMessage: callback_message,
                ..Default::default()
            };

            let hwnd_key = hwnd.0 as isize;
            let mut is_registered = DOCK_APPBAR_HWNDS
                .lock()
                .map(|set| set.contains(&hwnd_key))
                .unwrap_or(false);

            if !is_registered {
                let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
                let registered = SHAppBarMessage(ABM_NEW, &mut abd);
                crate::diagnostics::record(
                    "dock_appbar",
                    &format!("registration_result={registered}"),
                );
                if registered == 0 {
                    eprintln!("Zenith: dock AppBar registration failed");
                } else {
                    is_registered = true;
                    if let Ok(mut set) = DOCK_APPBAR_HWNDS.lock() {
                        set.insert(hwnd_key);
                    }
                    DOCK_APPBAR_REGISTERED.store(true, Ordering::Relaxed);
                }
            }

            let dock_pos = crate::utils::dock_position(window.app_handle());
            let (win_x, win_y, win_w, win_h) = crate::utils::dock_window_geometry(
                window.app_handle(),
                *m_pos,
                *m_size,
                scale,
            );
            let (final_x, final_y, final_w, final_h) = match dock_pos {
                "left" => {
                    abd.uEdge = ABE_LEFT;
                    abd.rc = RECT {
                        left: m_pos.x,
                        top: m_pos.y,
                        right: m_pos.x + pr,
                        bottom: m_pos.y + m_size.height as i32,
                    };
                    if is_registered {
                        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                        abd.rc.right = abd.rc.left + pr;
                        SHAppBarMessage(ABM_SETPOS, &mut abd);
                    }
                    (
                        m_pos.x,
                        abd.rc.top,
                        win_w as i32,
                        (abd.rc.bottom - abd.rc.top).max(1),
                    )
                }
                "right" => {
                    abd.uEdge = ABE_RIGHT;
                    abd.rc = RECT {
                        left: m_pos.x + m_size.width as i32 - pr,
                        top: m_pos.y,
                        right: m_pos.x + m_size.width as i32,
                        bottom: m_pos.y + m_size.height as i32,
                    };
                    if is_registered {
                        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                        abd.rc.left = abd.rc.right - pr;
                        SHAppBarMessage(ABM_SETPOS, &mut abd);
                    }
                    (
                        win_x,
                        abd.rc.top,
                        win_w as i32,
                        (abd.rc.bottom - abd.rc.top).max(1),
                    )
                }
                _ => {
                    abd.uEdge = ABE_BOTTOM;
                    abd.rc = RECT {
                        left: m_pos.x,
                        top: m_pos.y + m_size.height as i32 - pr,
                        right: m_pos.x + m_size.width as i32,
                        bottom: m_pos.y + m_size.height as i32,
                    };
                    if is_registered {
                        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                        abd.rc.top = abd.rc.bottom - pr;
                        SHAppBarMessage(ABM_SETPOS, &mut abd);
                    }
                    (
                        abd.rc.left,
                        win_y,
                        abd.rc.right - abd.rc.left,
                        win_h as i32,
                    )
                }
            };
            let _ = ph;
            if final_w <= 0 || final_h <= 0 {
                return;
            }

            let mut current_rect = RECT::default();
            let mut already_positioned = false;
            if GetWindowRect(hwnd, &mut current_rect).is_ok() {
                let current_width = current_rect.right - current_rect.left;
                let current_height = current_rect.bottom - current_rect.top;
                if current_rect.left == final_x
                    && current_rect.top == final_y
                    && current_width == final_w
                    && current_height == final_h
                {
                    already_positioned = true;
                }
            }

            if !already_positioned
                && SetWindowPos(
                    hwnd,
                    None,
                    final_x,
                    final_y,
                    final_w,
                    final_h,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                )
                .is_err()
            {
                return;
            }
            let mut placed = RECT::default();
            if GetWindowRect(hwnd, &mut placed).is_err()
                || placed.left != final_x
                || placed.top != final_y
                || placed.right - placed.left != final_w
                || placed.bottom - placed.top != final_h
            {
                return;
            }

            // Re-assert topmost — same reason as register_appbar.
            re_assert_topmost(hwnd);

            // Always ensure the window is visible — show() is idempotent
            if !window.is_visible().unwrap_or(false) && window.show().is_err() {
                return;
            }
            if window.is_visible().unwrap_or(false) && set_taskbar_visibility(false, false) {
                NATIVE_TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
            }
        }
    } else {
        let w = window.clone();
        tauri::async_runtime::spawn(async move {
            for _ in 0..10 {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                if let Ok(Some(_monitor)) = w.app_handle().primary_monitor() {
                    register_dock_appbar(w);
                    break;
                }
            }
        });
    }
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

            if let Ok(process_handle) =
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id)
            {
                let mut path_buf = [0u16; 1024];
                let mut path_len = path_buf.len() as u32;
                if QueryFullProcessImageNameW(
                    process_handle,
                    PROCESS_NAME_WIN32,
                    windows::core::PWSTR(path_buf.as_mut_ptr()),
                    &mut path_len,
                )
                .is_ok()
                {
                    let path = String::from_utf16_lossy(&path_buf[..path_len as usize]);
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
                    if (lowercase_path.contains("zenith.exe") && title != "Settings" && title != "الإعدادات")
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

pub fn unregister_appbar_native(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_REMOVE, APPBARDATA};
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            ..Default::default()
        };
        SHAppBarMessage(ABM_REMOVE, &mut abd);

        // Tell Windows Shell and all top-level desktop windows that the work area changed
        // so maximized windows immediately expand to the full screen edge without waiting for restart
        use windows::Win32::UI::WindowsAndMessaging::{
            PostMessageW, SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
        };
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        let mut result = 0;
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0x002F /* SPI_SETWORKAREA */),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut result),
        );
        let _ = PostMessageW(
            Some(HWND_BROADCAST),
            WM_SETTINGCHANGE,
            WPARAM(0x002F),
            LPARAM(0),
        );
    }
}

fn reposition_all_windows(app_handle: &AppHandle) {
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    reconcile_main_appbar(app_handle);
    // Only reposition the dock if it's enabled in settings.
    // Without this guard, power events (plug/unplug, wake) would re-show
    // a dock that the user had previously disabled.
    if crate::utils::dock_enabled() {
        if get_setting_str(app_handle, "zenith-dock-mode").as_deref() == Some("fixed") {
            register_all_dock_appbars(app_handle);
        } else {
            unregister_all_dock_appbars(app_handle);
            if let Some(dock_win) = app_handle.get_webview_window("dock") {
                // Auto-hide mode: reposition dock at bottom of screen
                reposition_autohide_dock(app_handle, dock_win);
            }
        }
    }
    if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) {
        set_taskbar_visibility(false, false);
    }
    sync_overlays(app_handle);
    // Re-assert topmost on all windows after repositioning to recover from any z-order loss
    if let Some(main_win) = app_handle.get_webview_window("main") {
        if let Ok(hwnd) = main_win.hwnd() {
            re_assert_topmost(hwnd);
        }
    }
    if let Some(dock_win) = app_handle.get_webview_window("dock") {
        if let Ok(hwnd) = dock_win.hwnd() {
            re_assert_topmost(hwnd);
        }
    }
}

fn reposition_autohide_dock(app_handle: &AppHandle, dock_win: tauri::WebviewWindow) {
    let dock_clone = dock_win.clone();
    let ah = app_handle.clone();
    tauri::async_runtime::spawn(async move {
        for _attempt in 0..5 {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            if !crate::utils::dock_enabled() {
                return;
            }
            let hwnd_val = match dock_clone.hwnd() {
                Ok(h) => h.0 as isize,
                Err(_) => continue,
            };
            let ph = match dock_clone.outer_size() {
                Ok(s) => s.height as i32,
                Err(_) => continue,
            };
            if ph <= 10 {
                continue;
            }
            let monitor_info = crate::utils::get_target_monitor(dock_clone.app_handle(), "zenith-dock-display").map(|m| {
                let s = m.size();
                let p = m.position();
                (s.width as i32, s.height as i32, p.x, p.y)
            });
            if let Some((m_w, m_h, m_x, m_y)) = monitor_info {
                let final_y = m_y + m_h - ph;
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::UI::WindowsAndMessaging::{
                        SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
                    };
                    let _ = SetWindowPos(
                        HWND(hwnd_val as *mut _),
                        None,
                        m_x,
                        final_y,
                        m_w,
                        ph,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
                if let Ok(hwnd) = dock_clone.hwnd() {
                    re_assert_topmost(hwnd);
                }
                if crate::utils::dock_enabled() {
                    let _ = dock_clone.show();
                }
                break;
            }
        }
        if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed) {
            set_taskbar_visibility(false, false);
        }
        sync_overlays(&ah);
    });
}

static TASKBAR_CREATED_MESSAGE: AtomicU32 = AtomicU32::new(0);

pub fn setup_display_change_monitor(app_handle: AppHandle) {
    let _ = crate::state::DISPLAY_MONITOR_HANDLE.set(app_handle);

    std::thread::spawn(|| unsafe {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::*;

        let taskbar_created =
            RegisterWindowMessageA(windows::core::PCSTR(c"TaskbarCreated".as_ptr() as *const u8));
        TASKBAR_CREATED_MESSAGE.store(taskbar_created, Ordering::Relaxed);

        let class_name = windows::core::PCSTR(c"ZenithDisplayMonitor".as_ptr() as *const u8);
        let h_inst = GetModuleHandleW(None).unwrap_or_default().into();

        let wnd_class = WNDCLASSEXA {
            cbSize: std::mem::size_of::<WNDCLASSEXA>() as u32,
            lpfnWndProc: Some(display_monitor_proc),
            hInstance: h_inst,
            lpszClassName: class_name,
            ..Default::default()
        };

        if RegisterClassExA(&wnd_class) == 0 {
            return;
        }

        let hwnd = CreateWindowExA(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
            class_name,
            windows::core::PCSTR::null(),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(h_inst),
            None,
        );

        let hwnd = match hwnd {
            Ok(h) => h,
            Err(_) => return,
        };

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, Some(hwnd), 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

unsafe extern "system" fn display_monitor_proc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const WM_DISPLAYCHANGE: u32 = 0x007E;
    const WM_POWERBROADCAST: u32 = 0x0218;
    const PBT_APMPOWERSTATUSCHANGE: u32 = 0x000A;
    const PBT_APMRESUMESUSPEND: u32 = 0x0007;
    const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;
    const WM_SETTINGCHANGE: u32 = 0x001A;

    if msg != 0 && msg == TASKBAR_CREATED_MESSAGE.load(Ordering::Relaxed) {
        // Explorer has rebuilt its AppBar list. A primary-monitor DPI change
        // can send the same broadcast, so re-register in either case.
        MAIN_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
        DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
        if let Ok(mut set) = DOCK_APPBAR_HWNDS.lock() {
            set.clear();
        }
        if let Some(app_handle) = DISPLAY_MONITOR_HANDLE.get() {
            let ah = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                for delay in [300, 1200] {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    if SHUTTING_DOWN.load(Ordering::Relaxed) {
                        break;
                    }
                    refresh_taskbar_owner();
                    reposition_all_windows(&ah);
                }
            });
        }
        return LRESULT(0);
    }

    match msg {
        WM_DISPLAYCHANGE => {
            let now = get_now_ms();
            let last = LAST_DISPLAY_CHANGE_MS.load(Ordering::Relaxed);
            if now - last > 500 {
                LAST_DISPLAY_CHANGE_MS.store(now, Ordering::Relaxed);
                if let Some(app_handle) = DISPLAY_MONITOR_HANDLE.get() {
                    let ah = app_handle.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        reposition_all_windows(&ah);
                    });
                }
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            let pw = wparam.0 as u32;
            if pw == PBT_APMPOWERSTATUSCHANGE || pw == PBT_APMRESUMESUSPEND {
                let now = get_now_ms();
                let last = LAST_DISPLAY_CHANGE_MS.load(Ordering::Relaxed);
                if now - last > 1000 {
                    LAST_DISPLAY_CHANGE_MS.store(now, Ordering::Relaxed);
                    if let Some(app_handle) = DISPLAY_MONITOR_HANDLE.get() {
                        let ah = app_handle.clone();
                        tauri::async_runtime::spawn(async move {
                            // Longer delay for wake from sleep to allow display to fully initialize
                            let delay = if pw == PBT_APMRESUMESUSPEND { 500 } else { 300 };
                            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                            reposition_all_windows(&ah);
                        });
                    }
                }
            }
            LRESULT(0)
        }
        WM_DWMCOLORIZATIONCOLORCHANGED | WM_SETTINGCHANGE => {
            if let Some(app_handle) = DISPLAY_MONITOR_HANDLE.get() {
                let color_hex = if let Some(c) = crate::commands::get_windows_accent_color() {
                    c
                } else {
                    let mut color = 0u32;
                    let mut opaque = windows::core::BOOL(0);
                    if unsafe {
                        windows::Win32::Graphics::Dwm::DwmGetColorizationColor(
                            &mut color,
                            &mut opaque,
                        )
                        .is_ok()
                    } {
                        let r = ((color >> 16) & 0xff) as u8;
                        let g = ((color >> 8) & 0xff) as u8;
                        let b = (color & 0xff) as u8;
                        format!("#{:02x}{:02x}{:02x}", r, g, b)
                    } else {
                        "#0078d4".to_string()
                    }
                };
                let _ = app_handle.emit("system-accent-changed", color_hex);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

static WEBVIEWS_WATCHED_AT: OnceLock<Instant> = OnceLock::new();
static RECOVERING_FROM_WEBVIEW_FAILURE: AtomicBool = AtomicBool::new(false);
/// Marks a process started by the one automatic WebView2 startup retry.
const WEBVIEW_RETRY_ENV: &str = "ZENITH_WEBVIEW_RETRY";

fn show_webview_failure_message(arabic: bool) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
    };
    let (title, text) = if arabic {
        (
            "Zenith",
            "تعذّر تشغيل محرك العرض (WebView2) بعد محاولتين، لذلك أُغلق Zenith وأُعيد شريط مهام ويندوز.\n\nجرّب إعادة تشغيل الجهاز، أو إصلاح Microsoft Edge WebView2 Runtime من الإعدادات > التطبيقات، ثم افتح Zenith مجدداً.",
        )
    } else {
        (
            "Zenith",
            "Zenith could not start its display engine (WebView2) after two attempts, so it closed and restored the Windows taskbar.\n\nTry restarting your PC, or repair Microsoft Edge WebView2 Runtime from Settings > Apps, then open Zenith again.",
        )
    };
    unsafe {
        let _ = MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from(title),
            MB_OK | MB_ICONWARNING | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

/// If a webview's browser or renderer process exits (crash, or killed), the
/// notch and dock windows stay on screen with dead content. They also stop
/// switching click-through, so they keep swallowing clicks meant for the
/// windows under them. Zenith restarts itself when that happens.
pub fn watch_webview_processes(app: &AppHandle) {
    let _ = WEBVIEWS_WATCHED_AT.set(Instant::now());
    // A launch that survives the startup window no longer counts as a retry,
    // so a later failure gets its own retry again.
    if std::env::var_os(WEBVIEW_RETRY_ENV).is_some() {
        tauri::async_runtime::spawn(async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            std::env::remove_var(WEBVIEW_RETRY_ENV);
        });
    }
    for (_, window) in app.webview_windows() {
        let handle = app.clone();
        let _ = window.with_webview(move |webview| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                COREWEBVIEW2_PROCESS_FAILED_KIND,
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
            };
            use webview2_com::ProcessFailedEventHandler;

            let Ok(core) = webview.controller().CoreWebView2() else {
                return;
            };
            let mut token = 0i64;
            let _ = core.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                    args.ProcessFailedKind(&mut kind)?;
                    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                        || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                    {
                        crate::diagnostics::record(
                            "webview_failure",
                            &format!("process_kind={kind:?}"),
                        );
                        recover_from_webview_failure(&handle);
                    }
                    Ok(())
                })),
                &mut token,
            );
        });
    }
}

fn recover_from_webview_failure(handle: &AppHandle) {
    // Quitting destroys the webviews, which ends their processes too. And
    // every window reports the same browser exit, so act once.
    if SHUTTING_DOWN.load(Ordering::Relaxed)
        || RECOVERING_FROM_WEBVIEW_FAILURE.swap(true, Ordering::SeqCst)
    {
        return;
    }
    let started = WEBVIEWS_WATCHED_AT.get().map(Instant::elapsed);
    let handle = handle.clone();
    // Leave the WebView2 callback before touching windows.
    tauri::async_runtime::spawn(async move {
        // A webview that dies right after launch would die again after a
        // restart, so give the taskbar back and exit instead of looping.
        if started.is_some_and(|elapsed| elapsed < Duration::from_secs(30)) {
            // Right after an update the previous instance's WebView2 processes
            // can still hold the user data folder, so retry once before
            // giving up. The env var is inherited by the restarted process.
            if std::env::var_os(WEBVIEW_RETRY_ENV).is_none() {
                crate::diagnostics::record("webview_recovery", "startup failure; retrying once");
                std::env::set_var(WEBVIEW_RETRY_ENV, "1");
                tokio::time::sleep(Duration::from_millis(1500)).await;
                crate::commands::restart_zenith(handle).await;
            } else {
                crate::diagnostics::record(
                    "webview_recovery",
                    "startup failure after retry; exiting with a message",
                );
                set_taskbar_visibility(true, true);
                let arabic = get_setting_str(&handle, "zenith-language").as_deref() == Some("ar");
                let _ = tauri::async_runtime::spawn_blocking(move || {
                    show_webview_failure_message(arabic)
                })
                .await;
                crate::commands::restore_taskbar_and_exit(&handle);
            }
        } else {
            crate::diagnostics::record("webview_recovery", "restarting Zenith");
            crate::commands::restart_zenith(handle).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        is_helper_name, is_launchable_entry, is_primary_monitor, is_start_menu_process_path,
        notch_mode_reserves_work_area, pack_cursor, process_exe_name, resolve_top_edge_policy,
        trim_thumbnail_cache, unpack_cursor, win_number_index, TopEdgePolicy,
    };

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
    fn recognizes_start_menu_hosts_without_relying_on_localized_titles() {
        assert!(is_start_menu_process_path(
            r"C:\Windows\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe"
        ));
        assert!(is_start_menu_process_path(
            r"C:\Windows\SystemApps\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe"
        ));
        assert!(!is_start_menu_process_path(r"C:\Windows\explorer.exe"));
    }

    #[test]
    fn overlap_detection_is_limited_to_the_primary_monitor() {
        assert!(is_primary_monitor(1));
        assert!(!is_primary_monitor(0));
    }

    #[test]
    fn cursor_snapshot_preserves_negative_virtual_desktop_coordinates() {
        for (x, y) in [(0, 0), (-1920, 540), (3840, -1080), (i32::MIN, i32::MAX)] {
            let point = windows::Win32::Foundation::POINT { x, y };
            assert_eq!(unpack_cursor(pack_cursor(point)), point);
        }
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
    fn win_number_maps_top_row_digits_only() {
        assert_eq!(win_number_index(0x31), Some(0));
        assert_eq!(win_number_index(0x35), Some(4));
        assert_eq!(win_number_index(0x39), Some(8));
        // 0, letters and numpad digits are not dock slots
        assert_eq!(win_number_index(0x30), None);
        assert_eq!(win_number_index(0x41), None);
        assert_eq!(win_number_index(0x61), None);
    }

    #[test]
    fn only_fixed_notch_mode_reserves_the_work_area() {
        assert!(notch_mode_reserves_work_area(Some("fixed")));
        assert!(!notch_mode_reserves_work_area(Some("smart")));
        assert!(!notch_mode_reserves_work_area(Some("work")));
        assert!(!notch_mode_reserves_work_area(Some("peek")));
        // Legacy alias for smart
        assert!(!notch_mode_reserves_work_area(Some("auto-hide")));
        // Unset defaults to fixed, matching SETTINGS.md
        assert!(notch_mode_reserves_work_area(None));
    }

    #[test]
    fn resolve_top_edge_policy_handles_work_mode_defaults_never_and_smart() {
        assert_eq!(
            resolve_top_edge_policy(Some("fixed"), Some("200"), Some("2000")),
            TopEdgePolicy::DisabledFixed
        );
        assert_eq!(
            resolve_top_edge_policy(None, None, None),
            TopEdgePolicy::DisabledFixed
        );
        assert_eq!(
            resolve_top_edge_policy(Some("smart"), None, None),
            TopEdgePolicy::Dwell {
                dwell_ms: 200,
                allow_ceiling_instant: true,
            }
        );
        assert_eq!(
            resolve_top_edge_policy(Some("peek"), Some("3500"), None),
            TopEdgePolicy::Dwell {
                dwell_ms: 2000,
                allow_ceiling_instant: true,
            }
        );
        assert_eq!(
            resolve_top_edge_policy(Some("work"), None, None),
            TopEdgePolicy::WorkCtrlRequired {
                dwell_ms: 0,
            }
        );
        assert_eq!(
            resolve_top_edge_policy(Some("work"), Some("200"), Some("3500")),
            TopEdgePolicy::WorkCtrlRequired {
                dwell_ms: 3500,
            }
        );
        assert_eq!(
            resolve_top_edge_policy(Some("work"), Some("200"), Some("never")),
            TopEdgePolicy::NeverReveal
        );
        assert_eq!(
            resolve_top_edge_policy(Some("work"), None, Some("99999")),
            TopEdgePolicy::WorkCtrlRequired {
                dwell_ms: 10_000,
            }
        );
    }

    #[test]
    #[ignore = "Interactive Win32 experiment testing live shell AppBar registration"]
    fn test_appbar_experiment() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::Win32::UI::Shell::*;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::Foundation::{HWND, WPARAM, LPARAM, LRESULT};
        use windows::core::w;

        unsafe extern "system" fn test_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            DefWindowProcA(hwnd, msg, wparam, lparam)
        }

        unsafe {
            let h_inst = GetModuleHandleW(None).unwrap_or_default().into();
            let class_name = windows::core::PCSTR(c"ZenithTestAppBarClass".as_ptr() as *const u8);
            let wnd_class = WNDCLASSEXA {
                cbSize: std::mem::size_of::<WNDCLASSEXA>() as u32,
                lpfnWndProc: Some(test_wndproc),
                hInstance: h_inst,
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassExA(&wnd_class);

            let hwnd = CreateWindowExA(
                WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
                class_name,
                windows::core::PCSTR::null(),
                WS_POPUP,
                0, 0, 1920, 420,
                None, None, Some(h_inst), None,
            ).unwrap();

            let _ = ShowWindow(hwnd, SW_SHOW);

            let tray_hwnd = FindWindowA(windows::core::PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8), windows::core::PCSTR::null()).unwrap_or_default();
            eprintln!("TRAY HWND: {:?}", tray_hwnd);

            let msg = RegisterWindowMessageW(w!("ZenithNotchAppBar"));
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: hwnd,
                uCallbackMessage: msg,
                ..Default::default()
            };

            let res = SHAppBarMessage(ABM_NEW, &mut abd);
            let err = windows::Win32::Foundation::GetLastError();
            eprintln!("TEST RESULT: res={res}, msg={msg}, err={err:?}");
            if res != 0 {
                let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
            }
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn helper_shortcuts_are_not_launchable() {
        assert!(is_helper_name("Uninstall Brave"));
        assert!(is_helper_name("7-Zip Help"));
        assert!(is_helper_name("Readme"));
        assert!(is_helper_name("Get Help"));
        // Whole-word matching: legit names containing helper words survive.
        assert!(!is_helper_name("Helper"));
        assert!(!is_helper_name("Photo Remover"));
        assert!(!is_helper_name("7-Zip File Manager"));
        assert!(!is_helper_name("Brave"));
        assert!(!is_launchable_entry("Docs", "https://example.com"));
        assert!(is_launchable_entry(
            "Brave",
            "C:\\Program Files\\Brave\\brave.exe"
        ));
    }

    #[test]
    fn left_and_right_edge_bounds_respect_adjacent_monitors() {
        use super::{
            cursor_crossed_past_left_edge, cursor_crossed_past_right_edge,
            is_at_monitor_left_edge, is_at_monitor_right_edge,
        };
        // Primary monitor at (0, 0) 1920x1080
        assert!(is_at_monitor_left_edge(0, 500, 0, 0, 1080, 8));
        assert!(is_at_monitor_left_edge(8, 500, 0, 0, 1080, 8));
        // Adjacent monitor on the left (negative X) must not trigger primary's left edge
        assert!(!is_at_monitor_left_edge(-1, 500, 0, 0, 1080, 8));
        assert!(!is_at_monitor_left_edge(-500, 500, 0, 0, 1080, 8));
        // Outside Y range
        assert!(!is_at_monitor_left_edge(2, -10, 0, 0, 1080, 8));
        assert!(!is_at_monitor_left_edge(2, 1090, 0, 0, 1080, 8));

        // Right edge: [1912, 1920)
        assert!(is_at_monitor_right_edge(1912, 500, 0, 0, 1920, 1080, 8));
        assert!(is_at_monitor_right_edge(1919, 500, 0, 0, 1920, 1080, 8));
        // Adjacent monitor on the right (x >= 1920) must not trigger primary's right edge
        assert!(!is_at_monitor_right_edge(1920, 500, 0, 0, 1920, 1080, 8));
        assert!(!is_at_monitor_right_edge(2400, 500, 0, 0, 1920, 1080, 8));
        // Outside Y range
        assert!(!is_at_monitor_right_edge(1915, -5, 0, 0, 1920, 1080, 8));
        assert!(!is_at_monitor_right_edge(1915, 1090, 0, 0, 1920, 1080, 8));

        // Boundary crossing helpers
        assert!(cursor_crossed_past_left_edge(-1, 0));
        assert!(!cursor_crossed_past_left_edge(0, 0));
        assert!(cursor_crossed_past_right_edge(1920, 0, 1920));
        assert!(!cursor_crossed_past_right_edge(1919, 0, 1920));
    }
}
