use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{
    atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU16, AtomicU32, Ordering},
    Mutex, OnceLock, RwLock,
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, SetWindowsHookExW,
    GWL_EXSTYLE, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN,
    WS_EX_TRANSPARENT,
};

use crate::state::*;
use crate::utils::*;

use super::win_events::{CAPTURE_UI_ACTIVE, WINDOW_CHANGE_APP_HANDLE};

/// Lock-free mirrors of mouse-hook / radial settings so `mouse_hook_proc` never
/// locks `SETTINGS_CACHE` or allocates on the hook thread.
pub(super) static MOUSE_CFG_RADIAL_ENABLED: AtomicBool = AtomicBool::new(true);
/// Low byte = allowed `MouseBtn` bitmask, high byte = required modifier bitmask.
/// Default is bare middle button (`1 << 2`).
pub(super) static MOUSE_CFG_TRIGGER_PACKED: AtomicU16 = AtomicU16::new(1 << 2);
pub(super) static MOUSE_CFG_TRIGGER_HOLD: AtomicBool = AtomicBool::new(true);
pub(super) static MOUSE_CFG_GAME_MODE_ENABLED: AtomicBool = AtomicBool::new(true);
pub(super) static MOUSE_CFG_GAME_MODE_SCOPE_ALL: AtomicBool = AtomicBool::new(true);
pub(super) static MOUSE_CFG_HAS_BLOCKED_APPS: AtomicBool = AtomicBool::new(false);
pub(super) static MOUSE_CFG_BLOCKED_APPS: RwLock<Vec<String>> = RwLock::new(Vec::new());
pub(super) static FOREGROUND_IN_BLOCKED_APPS: AtomicBool = AtomicBool::new(false);
pub(super) static FOREGROUND_IS_START_MENU: AtomicBool = AtomicBool::new(false);

const TRIGGER_BTN_LEFT: u16 = 1 << 0;
const TRIGGER_BTN_RIGHT: u16 = 1 << 1;
const TRIGGER_BTN_MIDDLE: u16 = 1 << 2;
const TRIGGER_BTN_X1: u16 = 1 << 3;
const TRIGGER_BTN_X2: u16 = 1 << 4;
const TRIGGER_MOD_CTRL: u16 = 1 << 8;
const TRIGGER_MOD_ALT: u16 = 1 << 9;
const TRIGGER_MOD_SHIFT: u16 = 1 << 10;
const TRIGGER_MOD_WIN: u16 = 1 << 11;

pub(crate) fn parse_mouse_trigger_packed(trigger_setting: &str) -> u16 {
    let lower = trigger_setting.to_ascii_lowercase();
    let mut mask = 0u16;
    for part in lower.split('+').map(|s| s.trim()) {
        match part {
            "ctrl" | "control" => mask |= TRIGGER_MOD_CTRL,
            "alt" | "option" => mask |= TRIGGER_MOD_ALT,
            "shift" => mask |= TRIGGER_MOD_SHIFT,
            "win" | "super" => mask |= TRIGGER_MOD_WIN,
            "left" | "mouse1" => mask |= TRIGGER_BTN_LEFT,
            "right" | "mouse2" => mask |= TRIGGER_BTN_RIGHT,
            "middle" | "wheel" | "mouse3" => mask |= TRIGGER_BTN_MIDDLE,
            "x1" | "mouse4" | "back" => mask |= TRIGGER_BTN_X1,
            "x2" | "mouse5" | "forward" => mask |= TRIGGER_BTN_X2,
            _ => {}
        }
    }
    mask
}

pub(super) fn matches_mouse_trigger_with_mods(
    btn: MouseBtn,
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    packed: u16,
) -> bool {
    let req_ctrl = (packed & TRIGGER_MOD_CTRL) != 0;
    let req_alt = (packed & TRIGGER_MOD_ALT) != 0;
    let req_shift = (packed & TRIGGER_MOD_SHIFT) != 0;
    let req_win = (packed & TRIGGER_MOD_WIN) != 0;
    if ctrl != req_ctrl || alt != req_alt || shift != req_shift || win != req_win {
        return false;
    }
    let btn_bit = match btn {
        MouseBtn::Left => TRIGGER_BTN_LEFT,
        MouseBtn::Right => TRIGGER_BTN_RIGHT,
        MouseBtn::Middle => TRIGGER_BTN_MIDDLE,
        MouseBtn::X1 => TRIGGER_BTN_X1,
        MouseBtn::X2 => TRIGGER_BTN_X2,
    };
    (packed & btn_bit) != 0
}

static MOUSE_HOOK_UPDATES: OnceLock<SyncSender<()>> = OnceLock::new();
static MOUSE_HOOK_CURSOR: AtomicI64 = AtomicI64::new(0);
static MOUSE_HOOK_LAST_EVENT_MS: AtomicI64 = AtomicI64::new(0);
pub(super) static MH_LAST_MAIN_IGNORE: AtomicI32 = AtomicI32::new(-1);
pub(super) static MH_LAST_DOCK_IGNORE: AtomicI32 = AtomicI32::new(-1);
pub static MH_LAST_OV_IGNORE: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_LEFT_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_LAST_RIGHT_EDGE_HOVER: AtomicI32 = AtomicI32::new(-1);
static MH_LEFT_EXPIRY_MS: AtomicI64 = AtomicI64::new(0);
static MH_RIGHT_EXPIRY_MS: AtomicI64 = AtomicI64::new(0);
static MH_LAST_MONITOR_UPDATE_MS: AtomicI64 = AtomicI64::new(0);
static MH_CACHED_MON_POS: Mutex<Option<(i32, i32)>> = Mutex::new(None);
static MH_CACHED_MON_SIZE: Mutex<Option<(u32, u32)>> = Mutex::new(None);
static MH_CACHED_MON_SCALE_MILLI: AtomicI32 = AtomicI32::new(1000);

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
pub(super) static MH_TOP_EDGE_ENTER_MS: AtomicI64 = AtomicI64::new(0);
pub(super) static MH_TOP_EDGE_ARMED: AtomicBool = AtomicBool::new(false);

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
const BOTTOM_EDGE_POLL_MS: u64 = 40;
pub(super) static MH_DOCK_EDGE_ENTER_MS: AtomicI64 = AtomicI64::new(0);
pub(super) static MH_DOCK_EDGE_ARMED: AtomicBool = AtomicBool::new(false);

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
    let hmon = unsafe {
        windows::Win32::Graphics::Gdi::MonitorFromWindow(
            hwnd,
            windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
        )
    };
    let mut mon_info = windows::Win32::Graphics::Gdi::MONITORINFO {
        cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
        ..Default::default()
    };
    let mon_ok =
        unsafe { windows::Win32::Graphics::Gdi::GetMonitorInfoW(hmon, &mut mon_info) }.as_bool();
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
            break;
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
            let hmon = unsafe {
                windows::Win32::Graphics::Gdi::MonitorFromPoint(
                    pt,
                    windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY,
                )
            };
            let mut mon_info = windows::Win32::Graphics::Gdi::MONITORINFO {
                cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
                ..Default::default()
            };
            if unsafe { windows::Win32::Graphics::Gdi::GetMonitorInfoW(hmon, &mut mon_info) }
                .as_bool()
            {
                let rc = mon_info.rcMonitor;
                pt.x <= rc.left + 8 && pt.y >= rc.top && pt.y <= rc.bottom
            } else {
                false
            }
        };
        if !at_left_edge && MH_LAST_LEFT_EDGE_HOVER.swap(0, Ordering::Relaxed) != 0 {
            MH_LEFT_EXPIRY_MS.store(0, Ordering::Relaxed);
            let _ = app_handle.emit("volume-edge-hover", false);
        }
    });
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
    update_main_interaction(app_handle, pt, get_now_ms(), fg_fs);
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
            if !root.0.is_null() {
                root
            } else {
                raw_hwnd
            }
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

        let proc_name = crate::utils::query_process_exe_name(pid);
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

    let attempt_id = CONVERTER_DRAG_ATTEMPT_ID.fetch_add(1, Ordering::AcqRel) + 1;
    if !send_mouse_action(MouseAction::TriggerConverterDrag {
        down_pt,
        cursor,
        drag_btn,
        drag_distance_sq,
        threshold_px,
        attempt_id,
    }) {
        CONVERTER_DRAG_TRIGGERED.store(false, Ordering::Release);
    }
}

fn handle_converter_drag_release(_app: &AppHandle) {
    CONVERTER_DRAG_ARMED.store(false, Ordering::Release);
    CONVERTER_DRAG_ATTEMPT_ID.fetch_add(1, Ordering::AcqRel);
    let was_triggered = CONVERTER_DRAG_TRIGGERED.swap(false, Ordering::AcqRel);
    if !was_triggered || !crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Acquire) {
        return;
    }

    let session_id = crate::converter::CONVERTER_DRAG_SESSION_ID.load(Ordering::Acquire);
    let _ = send_mouse_action(MouseAction::CloseConverterDragAfterDelay { session_id });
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

fn inject_synthetic_mouse(button: u32, want_down: bool, want_up: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
        MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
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
}

pub fn set_mouse_recording(enabled: bool) {
    MOUSE_RADIAL_RECORDING.store(enabled, Ordering::Relaxed);
}

pub fn set_radial_menu_open(open: bool) {
    MOUSE_RADIAL_MENU_OPEN.store(open, Ordering::Relaxed);
}

enum MouseAction {
    ShowOverlayForRadial {
        x: i32,
        y: i32,
    },
    CloseRadialMenu,
    ToggleRadial {
        open: bool,
        x: i32,
        y: i32,
    },
    EmitRadialRelease {
        x: i32,
        y: i32,
        elapsed: i64,
    },
    EmitRadialCancel,
    SaveRecordedTrigger(String),
    InjectSyntheticMouse {
        button: u32,
        want_down: bool,
        want_up: bool,
    },
    DismissDockMenu,
    TriggerConverterDrag {
        down_pt: windows::Win32::Foundation::POINT,
        cursor: windows::Win32::Foundation::POINT,
        drag_btn: u32,
        drag_distance_sq: i32,
        threshold_px: i32,
        attempt_id: u64,
    },
    CloseConverterDragAfterDelay {
        session_id: u64,
    },
    CloseConverterOverlayOnce,
}

static MOUSE_ACTION_SENDER: OnceLock<SyncSender<MouseAction>> = OnceLock::new();

fn send_mouse_action(action: MouseAction) -> bool {
    MOUSE_ACTION_SENDER
        .get()
        .is_some_and(|tx| tx.try_send(action).is_ok())
}

fn handle_mouse_action(app_handle: &AppHandle, action: MouseAction) {
    match action {
        MouseAction::ShowOverlayForRadial { x, y } => {
            crate::commands::show_overlay_for_radial(app_handle, x, y);
        }
        MouseAction::CloseRadialMenu => {
            crate::commands::close_radial_menu(app_handle.clone());
        }
        MouseAction::ToggleRadial { open, x, y } => {
            if open {
                crate::commands::show_overlay_for_radial(app_handle, x, y);
            } else {
                crate::commands::close_radial_menu(app_handle.clone());
            }
        }
        MouseAction::EmitRadialRelease { x, y, elapsed } => {
            let _ = app_handle.emit(
                "radial-release",
                serde_json::json!({
                    "x": x,
                    "y": y,
                    "elapsed": elapsed
                }),
            );
        }
        MouseAction::EmitRadialCancel => {
            let _ = app_handle.emit("radial-cancel", ());
        }
        MouseAction::SaveRecordedTrigger(recorded) => {
            let _ = crate::commands::save_setting_sync(
                app_handle.clone(),
                "zenith-mouse-trigger-button".into(),
                serde_json::Value::String(recorded.clone()),
            );
            let _ = app_handle.emit("mouse-trigger-recorded", recorded);
        }
        MouseAction::InjectSyntheticMouse {
            button,
            want_down,
            want_up,
        } => {
            inject_synthetic_mouse(button, want_down, want_up);
        }
        MouseAction::DismissDockMenu => {
            let _ = app_handle.emit("dock-dismiss-menu", ());
        }
        MouseAction::TriggerConverterDrag {
            down_pt,
            cursor,
            drag_btn,
            drag_distance_sq,
            threshold_px,
            attempt_id,
        } => {
            if !CONVERTER_DRAG_ARMED.load(Ordering::Acquire)
                || CONVERTER_DRAG_ATTEMPT_ID.load(Ordering::Acquire) != attempt_id
            {
                return;
            }
            let cfg = crate::converter::get_converter_drag_config();
            let (source_valid, is_browser) =
                inspect_converter_source_at_point(down_pt, cfg.browser_drag);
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
                crate::converter::close_converter_overlay_for_session(app_handle, session_id);
                return;
            }
            crate::commands::show_overlay_for_converter(app_handle, cursor.x, cursor.y, session_id);
        }
        MouseAction::CloseConverterDragAfterDelay { session_id } => {
            let app_clone = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(120)).await;
                let _ = tauri::async_runtime::spawn_blocking(move || {
                    crate::converter::close_converter_overlay_for_session(&app_clone, session_id);
                })
                .await;
            });
        }
        MouseAction::CloseConverterOverlayOnce => {
            crate::converter::request_close_converter_overlay_once(app_handle);
        }
    }
}

pub fn setup_mouse_hook(app_handle: AppHandle) {
    let _ = MOUSE_HOOK_APP_HANDLE.set(app_handle.clone());
    let (updates, receiver) = sync_channel::<()>(1);
    if MOUSE_HOOK_UPDATES.set(updates).is_err() {
        return;
    }
    let (action_tx, action_rx) = sync_channel::<MouseAction>(64);
    if MOUSE_ACTION_SENDER.set(action_tx).is_ok() {
        let action_app = app_handle.clone();
        std::thread::Builder::new()
            .name("zenith-mouse-action-worker".into())
            .spawn(move || {
                while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                    match action_rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(action) => handle_mouse_action(&action_app, action),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .expect("Failed to start mouse action worker");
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
                        let _ = send_mouse_action(MouseAction::ShowOverlayForRadial {
                            x: down_pt.x,
                            y: down_pt.y,
                        });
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
                            let _ = send_mouse_action(MouseAction::InjectSyntheticMouse {
                                button: btn_ordinal,
                                want_down: true,
                                want_up: false,
                            });
                        }
                    }
                }

                // Converter overlay Esc cancellation and stale drag-release watchdog
                if crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed)
                    && is_vk_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE)
                {
                    let _ = send_mouse_action(MouseAction::CloseConverterOverlayOnce);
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
                let cursor_moved_without_hook = GetCursorPos(&mut current).is_ok()
                    && pack_cursor(current) != MOUSE_HOOK_CURSOR.load(Ordering::Relaxed)
                    && hook_tick_ms() - MOUSE_HOOK_LAST_EVENT_MS.load(Ordering::Relaxed) > 750;
                if hook.is_none() || cursor_moved_without_hook {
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
    let now = get_now_ms();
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
    let mut lock = DOCK_HOVER_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = lock.get_or_insert_with(std::collections::HashMap::new);
    let prev = map.insert(label.to_string(), hovered);
    prev != Some(hovered)
}

fn update_cached_notch_hover(label: &str, hovered: bool) -> bool {
    let mut lock = NOTCH_HOVER_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = lock.get_or_insert_with(std::collections::HashMap::new);
    let prev = map.insert(label.to_string(), hovered);
    prev != Some(hovered)
}

fn clear_cached_hover(
    cache: &Mutex<Option<std::collections::HashMap<String, bool>>>,
) -> Vec<String> {
    let mut lock = cache.lock().unwrap_or_else(|e| e.into_inner());
    let Some(map) = lock.as_mut() else {
        return Vec::new();
    };
    let mut transitioned = Vec::new();
    for (label, hovered) in map.iter_mut() {
        if *hovered {
            *hovered = false;
            transitioned.push(label.clone());
        }
    }
    transitioned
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
                    let _ = app_handle.emit_to(
                        label,
                        "notch-edge-hover",
                        serde_json::json!({
                            "target": label,
                            "hovered": false
                        }),
                    );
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

        let hmon = unsafe {
            windows::Win32::Graphics::Gdi::MonitorFromWindow(
                hwnd,
                windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
            )
        };
        let mut mon_info = windows::Win32::Graphics::Gdi::MONITORINFO {
            cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
            ..Default::default()
        };
        let mon_ok =
            unsafe { windows::Win32::Graphics::Gdi::GetMonitorInfoW(hmon, &mut mon_info) }
                .as_bool();
        let mon_rc = if mon_ok { mon_info.rcMonitor } else { win_rect };

        let in_mon_x = cursor.x >= mon_rc.left && cursor.x <= mon_rc.right;
        let at_top_edge =
            in_mon_x && cursor.y <= (mon_rc.top + (TOP_EDGE_BAND_PX * scale) as i32);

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

            in_notch_rect =
                cursor.x >= rx && cursor.x <= (rx + rw) && cursor.y >= ry_top && cursor.y <= ry_bottom;

            let edge_pad = (160.0 * scale) as i32;
            in_top_span =
                at_top_edge && cursor.x >= rx - edge_pad && cursor.x <= rx + rw + edge_pad;

            if !work_never_hidden && !work_ctrl_blocked && !work_waiting_dwell {
                let hover_active = in_notch_rect || edge_armed || in_top_span;
                if (notch_visible || hover_active) && (in_notch_rect || in_top_span) {
                    is_click_interactive = true;
                }
            }
            if !work_never_hidden
                && !work_ctrl_blocked
                && drag_held
                && (in_notch_rect || in_top_span)
            {
                is_click_interactive = true;
            }
        }

        let should_ignore = !is_click_interactive;
        set_click_through(hwnd, should_ignore);

        // In non-fixed modes, if the notch is not currently visible (i.e. hidden due to smart/peek overlap),
        // only hovering the top edge ceiling (edge_armed) should reveal it.
        let is_hovered = if is_fixed || notch_visible {
            in_notch_rect || in_top_span || edge_armed
        } else {
            edge_armed
        };
        let changed = update_cached_notch_hover(&label, is_hovered);
        if changed {
            let _ = app_handle.emit_to(
                &label,
                "notch-edge-hover",
                serde_json::json!({
                    "target": label,
                    "hovered": is_hovered,
                    "in_top_span": in_top_span
                }),
            );
            if !is_hovered {
                let _ = app_handle.emit_to(
                    &label,
                    "notch-pointer-left",
                    serde_json::json!({
                        "target": label
                    }),
                );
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
            if SHUTTING_DOWN.load(Ordering::Relaxed) {
                break;
            }
            if CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) {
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
            update_main_interaction(&app_handle, pt, get_now_ms(), fg_fs);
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
    let in_band = monitors.into_iter().any(|(mon_x, mon_y, mon_w, mon_h)| {
        cursor.y >= (mon_y + mon_h - (BOTTOM_EDGE_BAND_PX * scale) as i32)
            && cursor.x >= mon_x
            && cursor.x <= (mon_x + mon_w)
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
    if fg_fs {
        MH_DOCK_EDGE_ENTER_MS.store(0, Ordering::Relaxed);
        MH_DOCK_EDGE_ARMED.store(false, Ordering::Relaxed);
        if let Ok(windows) = crate::state::DOCK_HWNDS.lock() {
            for (label, hwnd_val) in windows.iter() {
                let hwnd = HWND(*hwnd_val as *mut _);
                set_click_through(hwnd, true);
                let changed = update_cached_dock_hover(label, false);
                if changed {
                    let _ = app_handle.emit_to(
                        label,
                        "dock-edge-hover",
                        serde_json::json!({
                            "target": label,
                            "hovered": false
                        }),
                    );
                }
            }
        }
        return;
    }

    let dock_rect = DOCK_RECT.lock().ok().and_then(|g| *g);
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

        let hmon = unsafe {
            windows::Win32::Graphics::Gdi::MonitorFromWindow(
                hwnd,
                windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
            )
        };
        let mut mon_info = windows::Win32::Graphics::Gdi::MONITORINFO {
            cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
            ..Default::default()
        };
        let mon_ok =
            unsafe { windows::Win32::Graphics::Gdi::GetMonitorInfoW(hmon, &mut mon_info) }
                .as_bool();
        let mon_rc = if mon_ok { mon_info.rcMonitor } else { win_rect };

        let in_mon_x = cursor.x >= mon_rc.left && cursor.x <= mon_rc.right;
        let at_bottom_edge =
            in_mon_x && cursor.y >= (mon_rc.bottom - (BOTTOM_EDGE_BAND_PX * scale) as i32);

        let edge_armed = at_bottom_edge && dock_edge_armed_for(app_handle, cursor, now, scale);

        let mut is_click_interactive = false;
        let mut in_dock_bar = false;
        let mut dock_span: Option<(i32, i32)> = None;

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
            dock_span = Some((rx, rx + rw));
        }

        if !is_click_interactive {
            if let Some(r) = menu_rect {
                let rx = win_rect.left + (r.x as f64 * scale) as i32 - (5.0 * scale) as i32;
                let ry = win_rect.top + (r.y as f64 * scale) as i32 - (5.0 * scale) as i32;
                let rw = (r.width as f64 * scale) as i32 + (10.0 * scale) as i32;
                let rh = (r.height as f64 * scale) as i32 + (10.0 * scale) as i32;
                if cursor.x >= rx
                    && cursor.x <= (rx + rw)
                    && cursor.y >= ry
                    && cursor.y <= (ry + rh)
                {
                    is_click_interactive = true;
                }
            }
        }

        if at_bottom_edge && edge_armed {
            if let Some((span_left, span_right)) = dock_span {
                let edge_pad = (60.0 * scale) as i32;
                if cursor.x >= span_left - edge_pad && cursor.x <= span_right + edge_pad {
                    is_click_interactive = true;
                }
            }
        }

        let should_ignore = !is_click_interactive;
        set_click_through(hwnd, should_ignore);

        let is_hovered = in_dock_bar || (at_bottom_edge && edge_armed);
        let changed = update_cached_dock_hover(&label, is_hovered);
        if changed {
            let _ = app_handle.emit_to(
                &label,
                "dock-edge-hover",
                serde_json::json!({
                    "target": label,
                    "hovered": is_hovered
                }),
            );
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
            if SHUTTING_DOWN.load(Ordering::Relaxed) {
                break;
            }
            if CAPTURE_UI_ACTIVE.load(Ordering::Relaxed) {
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
            update_dock_interaction(&app_handle, pt, get_now_ms(), fg_fs);
        }
    });
}

fn get_modifier_keys() -> (bool, bool, bool, bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    unsafe {
        let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        let alt = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
        let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
        let win = (GetKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
            || (GetKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0;
        (ctrl, alt, shift, win)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MouseBtn {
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

fn matches_mouse_trigger_cached(btn: MouseBtn) -> bool {
    let (ctrl, alt, shift, win) = get_modifier_keys();
    let packed = MOUSE_CFG_TRIGGER_PACKED.load(Ordering::Relaxed);
    matches_mouse_trigger_with_mods(btn, ctrl, alt, shift, win, packed)
}

fn format_recorded_trigger(btn: MouseBtn) -> String {
    let (ctrl, alt, shift, win) = get_modifier_keys();
    let mut parts = Vec::new();
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    if win {
        parts.push("Win");
    }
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

pub(super) fn get_foreground_process_name() -> Option<String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        crate::utils::query_process_exe_name(pid)
    }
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

    if message == WM_MOUSEMOVE && !SHUTTING_DOWN.load(Ordering::Relaxed) {
        let cursor = data.pt;
        queue_cursor(cursor);
        MOUSE_HOOK_LAST_EVENT_MS.store(hook_tick_ms(), Ordering::Relaxed);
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
                let _ = send_mouse_action(MouseAction::ShowOverlayForRadial {
                    x: down_pt.x,
                    y: down_pt.y,
                });
            }
        }
        maybe_trigger_converter_drag(cursor);
    }

    // 1. Mouse Button Recording (when user clicks Record in Settings)
    if MOUSE_RADIAL_RECORDING.load(Ordering::Relaxed) {
        if let Some((btn, true)) = classify_mouse_msg(message, data.mouseData) {
            let (ctrl, alt, shift, win) = get_modifier_keys();
            let is_bare_left_or_right =
                matches!(btn, MouseBtn::Left | MouseBtn::Right) && !ctrl && !alt && !shift && !win;
            if !is_bare_left_or_right {
                let recorded = format_recorded_trigger(btn);
                MOUSE_RADIAL_RECORDING.store(false, Ordering::Relaxed);
                let _ = send_mouse_action(MouseAction::SaveRecordedTrigger(recorded));
                return windows::Win32::Foundation::LRESULT(1);
            }
        }
    }

    // 2. Mouse Radial Menu Trigger (Rovyl state machine)
    if let Some((btn, is_down)) = classify_mouse_msg(message, data.mouseData) {
        let radial_enabled = MOUSE_CFG_RADIAL_ENABLED.load(Ordering::Relaxed);
        if radial_enabled {
            if matches_mouse_trigger_cached(btn) {
                // Game mode protection (lock-free cached state; never OpenProcess in hook)
                let fg_fs = CURRENT_FOREGROUND_FULLSCREEN.load(Ordering::Relaxed);
                let blocked = MOUSE_CFG_GAME_MODE_ENABLED.load(Ordering::Relaxed)
                    && fg_fs
                    && (MOUSE_CFG_GAME_MODE_SCOPE_ALL.load(Ordering::Relaxed)
                        || (MOUSE_CFG_HAS_BLOCKED_APPS.load(Ordering::Relaxed)
                            && FOREGROUND_IN_BLOCKED_APPS.load(Ordering::Relaxed)));

                if !blocked {
                    let trigger_hold = MOUSE_CFG_TRIGGER_HOLD.load(Ordering::Relaxed);
                    let cursor_pt = data.pt;
                    let btn_ordinal = mouse_btn_ordinal(btn);

                    if trigger_hold {
                        if is_down {
                            MOUSE_RADIAL_DOWN_TIME.store(hook_tick_ms(), Ordering::Relaxed);
                            MOUSE_RADIAL_DOWN_POINT
                                .store(pack_cursor(cursor_pt), Ordering::Relaxed);
                            MOUSE_RADIAL_ARMED_BTN.store(btn_ordinal, Ordering::Relaxed);
                            MOUSE_RADIAL_HOLD_ARMED.store(true, Ordering::Release);
                            MOUSE_RADIAL_MENU_OPEN.store(false, Ordering::Relaxed);
                            return windows::Win32::Foundation::LRESULT(1);
                        } else if MOUSE_RADIAL_HOLD_ARMED.swap(false, Ordering::AcqRel)
                            || MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
                        {
                            if MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed) {
                                let down_time = MOUSE_RADIAL_DOWN_TIME.load(Ordering::Relaxed);
                                let elapsed = hook_tick_ms() - down_time;
                                let down_pt =
                                    unpack_cursor(MOUSE_RADIAL_DOWN_POINT.load(Ordering::Relaxed));
                                let dx = cursor_pt.x - down_pt.x;
                                let dy = cursor_pt.y - down_pt.y;
                                let dist_sq = dx * dx + dy * dy;

                                // Short stationary tap: user wanted a native click (e.g. middle-click link/tab)
                                if elapsed <= PASSTHROUGH_MAX_MS
                                    && dist_sq <= PASSTHROUGH_SLOP_PX * PASSTHROUGH_SLOP_PX
                                {
                                    MOUSE_RADIAL_MENU_OPEN.store(false, Ordering::Relaxed);
                                    let _ = send_mouse_action(MouseAction::CloseRadialMenu);
                                    let _ = send_mouse_action(MouseAction::InjectSyntheticMouse {
                                        button: btn_ordinal,
                                        want_down: true,
                                        want_up: true,
                                    });
                                } else {
                                    // Gesture confirmed: let RadialMenu resolve aim at release point, run Launch Echo / folder nav, or cancel on hub
                                    let (rel_x, rel_y) =
                                        screen_to_radial_css(cursor_pt.x, cursor_pt.y);
                                    let _ = send_mouse_action(MouseAction::EmitRadialRelease {
                                        x: rel_x,
                                        y: rel_y,
                                        elapsed,
                                    });
                                }
                            } else {
                                // Released before hold threshold without drag: pass through native click with ZERO overlay flash!
                                let _ = send_mouse_action(MouseAction::InjectSyntheticMouse {
                                    button: btn_ordinal,
                                    want_down: true,
                                    want_up: true,
                                });
                            }
                            return windows::Win32::Foundation::LRESULT(1);
                        }
                    } else {
                        // Click mode
                        if is_down {
                            MOUSE_RADIAL_DOWN_TIME.store(hook_tick_ms(), Ordering::Relaxed);
                            MOUSE_RADIAL_DOWN_POINT
                                .store(pack_cursor(cursor_pt), Ordering::Relaxed);
                            MOUSE_RADIAL_ARMED_BTN.store(btn_ordinal, Ordering::Relaxed);
                            MOUSE_RADIAL_CLICK_ARMED.store(true, Ordering::Release);
                            MOUSE_RADIAL_CLICK_INJECTED.store(0, Ordering::Release);
                            return windows::Win32::Foundation::LRESULT(1);
                        } else {
                            let was_armed = MOUSE_RADIAL_CLICK_ARMED.swap(false, Ordering::AcqRel);
                            let injected = MOUSE_RADIAL_CLICK_INJECTED.swap(0, Ordering::AcqRel);

                            if injected != 0 {
                                // The DOWN was already injected mid-press: release the UP owed
                                let _ = send_mouse_action(MouseAction::InjectSyntheticMouse {
                                    button: injected,
                                    want_down: false,
                                    want_up: true,
                                });
                                if MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed) {
                                    MOUSE_RADIAL_MENU_OPEN.store(false, Ordering::Relaxed);
                                    let _ = send_mouse_action(MouseAction::CloseRadialMenu);
                                }
                            } else if was_armed {
                                let down_time = MOUSE_RADIAL_DOWN_TIME.load(Ordering::Relaxed);
                                let elapsed = hook_tick_ms() - down_time;
                                let down_pt =
                                    unpack_cursor(MOUSE_RADIAL_DOWN_POINT.load(Ordering::Relaxed));
                                let dx = cursor_pt.x - down_pt.x;
                                let dy = cursor_pt.y - down_pt.y;
                                let dist_sq = dx * dx + dy * dy;

                                if elapsed < CLICK_HOLD_MS && dist_sq < CLICK_DRAG_PX * CLICK_DRAG_PX
                                {
                                    let currently_open =
                                        MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed);
                                    let _ = send_mouse_action(MouseAction::ToggleRadial {
                                        open: !currently_open,
                                        x: cursor_pt.x,
                                        y: cursor_pt.y,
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
                let _ = send_mouse_action(MouseAction::EmitRadialCancel);
                return windows::Win32::Foundation::LRESULT(1);
            }
        }
    }

    // When Radial Menu is open, prevent background clicks from right/middle/x-buttons.
    // WM_LBUTTONDOWN is allowed through so it reaches the fullscreen overlay window and clicks radial items/scrim.
    if code >= 0 && MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed) {
        if wparam.0 == WM_RBUTTONDOWN as usize {
            let _ = send_mouse_action(MouseAction::EmitRadialCancel);
            return windows::Win32::Foundation::LRESULT(1);
        } else if wparam.0 == 0x0207 /* WM_MBUTTONDOWN */
            || wparam.0 == 0x020B
        /* WM_XBUTTONDOWN */
        {
            return windows::Win32::Foundation::LRESULT(1);
        }
    }

    // 3. Converter Ctrl+Drag / Right-Drag detection (never consumes underlying events)
    arm_converter_drag_if_eligible(message, data.pt);
    release_converter_drag_if_armed(message);

    // Start closes itself on the press of a click outside it, the dock's
    // Start button included, before that click reaches Zenith. Read the
    // asynchronously maintained foreground flag without calling OpenProcess in the hook.
    if code >= 0 && wparam.0 == WM_LBUTTONDOWN as usize {
        START_OPEN_AT_PRESS.store(
            FOREGROUND_IS_START_MENU.load(Ordering::Relaxed),
            Ordering::Relaxed,
        );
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
            let _ = send_mouse_action(MouseAction::DismissDockMenu);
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

fn cursor_over_converter_ring(
    ov_win: &tauri::WebviewWindow,
    cursor: windows::Win32::Foundation::POINT,
) -> bool {
    if !crate::converter::has_converter_progress_rect() {
        return false;
    }
    if let Ok(hwnd) = ov_win.hwnd() {
        let mut ov_rect = windows::Win32::Foundation::RECT::default();
        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut ov_rect) }
            .is_ok()
        {
            let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
            let scale = if dpi > 0 {
                (dpi as f64 / 96.0).max(0.25)
            } else {
                1.0
            };
            let rel_x = (cursor.x - ov_rect.left) as f64 / scale;
            let rel_y = (cursor.y - ov_rect.top) as f64 / scale;
            return crate::converter::is_point_in_converter_progress_rect(rel_x, rel_y);
        }
    }
    let (rx, ry) = screen_to_radial_css(cursor.x, cursor.y);
    crate::converter::is_point_in_converter_progress_rect(rx as f64, ry as f64)
}

fn process_mouse_position(app_handle: &AppHandle, cursor: windows::Win32::Foundation::POINT) {
    if SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    let now = get_now_ms();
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
            for label in clear_cached_hover(&DOCK_HOVER_CACHE) {
                let _ = app_handle.emit_to(
                    &label,
                    "dock-edge-hover",
                    serde_json::json!({
                        "target": label,
                        "hovered": false
                    }),
                );
            }
            for label in clear_cached_hover(&NOTCH_HOVER_CACHE) {
                let _ = app_handle.emit_to(
                    &label,
                    "notch-edge-hover",
                    serde_json::json!({
                        "target": label,
                        "hovered": false
                    }),
                );
            }
            if NOTCH_IS_HOVERED.swap(false, Ordering::Relaxed) {
                let _ = app_handle.emit("notch-pointer-left", ());
            }
            return;
        }

        // Refresh cached monitor info every 1s
        if now - MH_LAST_MONITOR_UPDATE_MS.load(Ordering::Relaxed) > 1000 {
            if let Ok(Some(monitor)) = app_handle.primary_monitor() {
                let pos = *monitor.position();
                let size = *monitor.size();
                *MH_CACHED_MON_POS.lock().unwrap_or_else(|e| e.into_inner()) = Some((pos.x, pos.y));
                *MH_CACHED_MON_SIZE.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((size.width, size.height));
                MH_CACHED_MON_SCALE_MILLI.store(
                    (monitor.scale_factor() * 1000.0).round().max(250.0) as i32,
                    Ordering::Relaxed,
                );
                MH_LAST_MONITOR_UPDATE_MS.store(now, Ordering::Relaxed);
            }
        }

        let cached_pos_opt = *MH_CACHED_MON_POS.lock().unwrap_or_else(|e| e.into_inner());
        let cached_size_opt = *MH_CACHED_MON_SIZE.lock().unwrap_or_else(|e| e.into_inner());
        let has_cached_mon = cached_pos_opt.is_some() && cached_size_opt.is_some();
        let cached_pos = cached_pos_opt.unwrap_or((0, 0));
        let cached_size = cached_size_opt.unwrap_or((1920, 1080));
        let mon_x = cached_pos.0;
        let mon_y = cached_pos.1;
        let mon_w = cached_size.0 as i32;
        let mon_h = cached_size.1 as i32;
        let mon_scale =
            (MH_CACHED_MON_SCALE_MILLI.load(Ordering::Relaxed).max(250) as f64) / 1000.0;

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

        // --- Left Edge (Volume) ---
        if !fg_fs && !radial_menu_open && !converter_open {
            let at_left_edge =
                cursor.x <= (mon_x + 8) && cursor.y >= mon_y && cursor.y <= (mon_y + mon_h);

            // The collapsed card extends past the 8px edge band, so once the
            // edge hover is established, keep it alive while the cursor is
            // over the card too (otherwise pausing on the mixer button lets
            // the hover expire and the HUD hides mid-click).
            let over_card = !at_left_edge
                && !in_mixer
                && MH_LAST_LEFT_EDGE_HOVER.load(Ordering::Relaxed) != 0
                && has_cached_mon
                && {
                    let zenith_scale = crate::utils::get_zenith_scale(app_handle);
                    let sc = mon_scale * zenith_scale;
                    let nw = (42.0 * sc) as i32;
                    let nh = (196.0 * sc) as i32;
                    let nx = mon_x;
                    let ny = mon_y + (mon_h / 2) - (nh / 2);
                    cursor.x >= nx
                        && cursor.x <= nx + nw
                        && cursor.y >= ny
                        && cursor.y <= ny + nh
                };

            if at_left_edge || in_mixer || over_card {
                MH_LEFT_EXPIRY_MS.store(now + 500, Ordering::Relaxed);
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
        if !fg_fs && !radial_menu_open && !converter_open {
            let at_right_edge =
                cursor.x >= (mon_x + mon_w - 8) && cursor.y >= mon_y && cursor.y <= (mon_y + mon_h);

            if at_right_edge {
                MH_RIGHT_EXPIRY_MS.store(now + 500, Ordering::Relaxed);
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
                let sc = mon_scale * zenith_scale;
                let nw = (42.0 * sc) as i32;
                let nh = (196.0 * sc) as i32;
                let ny = mon_y + (mon_h / 2) - (nh / 2);
                let over_left = in_mixer
                    || (has_cached_mon
                        && cursor.x >= mon_x
                        && cursor.x <= mon_x + nw
                        && cursor.y >= ny
                        && cursor.y <= ny + nh);

                let over_right = has_cached_mon
                    && cursor.x >= (mon_x + mon_w - nw)
                    && cursor.x <= (mon_x + mon_w)
                    && cursor.y >= ny
                    && cursor.y <= ny + nh;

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

#[cfg(test)]
mod tests {
    use super::{pack_cursor, resolve_top_edge_policy, unpack_cursor, TopEdgePolicy};

    #[test]
    fn cursor_snapshot_preserves_negative_virtual_desktop_coordinates() {
        for (x, y) in [(0, 0), (-1920, 540), (3840, -1080), (i32::MIN, i32::MAX)] {
            let point = windows::Win32::Foundation::POINT { x, y };
            assert_eq!(unpack_cursor(pack_cursor(point)), point);
        }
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
            TopEdgePolicy::WorkCtrlRequired { dwell_ms: 0 }
        );
        assert_eq!(
            resolve_top_edge_policy(Some("work"), Some("200"), Some("3500")),
            TopEdgePolicy::WorkCtrlRequired { dwell_ms: 3500 }
        );
        assert_eq!(
            resolve_top_edge_policy(Some("work"), Some("200"), Some("never")),
            TopEdgePolicy::NeverReveal
        );
        assert_eq!(
            resolve_top_edge_policy(Some("work"), None, Some("99999")),
            TopEdgePolicy::WorkCtrlRequired { dwell_ms: 10_000 }
        );
    }
}
