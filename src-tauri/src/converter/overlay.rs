use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::Instant;
use tauri::{AppHandle, Emitter};

#[allow(unused_imports)]
use super::{cli::*, drop_target::*, engines::*, state::*, types::*, watch::*};

pub(super) const BROWSER_PROCESSES: &[&str] = &[
    "chrome",
    "msedge",
    "firefox",
    "brave",
    "opera",
    "vivaldi",
    "arc",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConverterTriggerKey {
    Ctrl,
    Alt,
    Shift,
    RightDrag,
}

impl ConverterTriggerKey {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "alt" => Self::Alt,
            "shift" => Self::Shift,
            "right-drag" | "right_drag" | "rightdrag" => Self::RightDrag,
            _ => Self::Ctrl,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Self::Ctrl => 0,
            Self::Alt => 1,
            Self::Shift => 2,
            Self::RightDrag => 3,
        }
    }

    fn from_u8(val: u8) -> Self {
        match val {
            1 => Self::Alt,
            2 => Self::Shift,
            3 => Self::RightDrag,
            _ => Self::Ctrl,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConverterFlipKey {
    Trigger,
    Tab,
    Space,
    Ctrl,
    Alt,
    Shift,
    RightClick,
    Off,
}

impl ConverterFlipKey {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tab" => Self::Tab,
            "space" => Self::Space,
            "ctrl" | "control" => Self::Ctrl,
            "alt" => Self::Alt,
            "shift" => Self::Shift,
            "right-click" | "right_click" | "rightclick" => Self::RightClick,
            "off" | "none" | "disabled" => Self::Off,
            _ => Self::Trigger,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Self::Trigger => 0,
            Self::Tab => 1,
            Self::Space => 2,
            Self::Ctrl => 3,
            Self::Alt => 4,
            Self::Shift => 5,
            Self::RightClick => 6,
            Self::Off => 7,
        }
    }

    fn from_u8(val: u8) -> Self {
        match val {
            1 => Self::Tab,
            2 => Self::Space,
            3 => Self::Ctrl,
            4 => Self::Alt,
            5 => Self::Shift,
            6 => Self::RightClick,
            7 => Self::Off,
            _ => Self::Trigger,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConverterDragConfig {
    pub enabled: bool,
    pub trigger_key: ConverterTriggerKey,
    pub flip_key: ConverterFlipKey,
    pub browser_drag: bool,
}

impl Default for ConverterDragConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            trigger_key: ConverterTriggerKey::Ctrl,
            flip_key: ConverterFlipKey::Trigger,
            browser_drag: true,
        }
    }
}

pub(super) static CONVERTER_CFG_ENABLED: AtomicBool = AtomicBool::new(true);
pub(super) static CONVERTER_CFG_TRIGGER_KEY: AtomicU8 = AtomicU8::new(0);
pub(super) static CONVERTER_CFG_FLIP_KEY: AtomicU8 = AtomicU8::new(0);
pub(super) static CONVERTER_CFG_BROWSER_DRAG: AtomicBool = AtomicBool::new(true);

pub static CONVERTER_OVERLAY_OPEN: AtomicBool = AtomicBool::new(false);
pub static CONVERTER_OLE_DRAG_ENTERED: AtomicBool = AtomicBool::new(false);
pub static CONVERTER_OLE_DROP_DONE: AtomicBool = AtomicBool::new(false);
pub static CONVERTER_DRAG_IS_BROWSER: AtomicBool = AtomicBool::new(false);
pub static CONVERTER_DRAG_SESSION_ID: AtomicU64 = AtomicU64::new(0);
pub static CONVERTER_FLIP_RIGHT_SWALLOWED: AtomicBool = AtomicBool::new(false);
pub(super) static CONVERTER_FLIP_WAIT_RELEASE: AtomicBool = AtomicBool::new(false);
pub(super) static CONVERTER_FLIP_HELD: AtomicBool = AtomicBool::new(false);
pub(super) static CONVERTER_LAST_FLIP_MS: AtomicI64 = AtomicI64::new(0);
pub(super) static CONVERTER_FLIP_EPOCH: OnceLock<Instant> = OnceLock::new();
pub(super) static CONVERTER_CLOSE_DISPATCHED_SESSION: AtomicU64 = AtomicU64::new(0);
pub(super) static CONVERTER_SESSION_LOCK: Mutex<()> = Mutex::new(());
pub(super) static MAIN_THREAD_ID: OnceLock<ThreadId> = OnceLock::new();

pub fn set_main_thread_id(id: ThreadId) {
    let _ = MAIN_THREAD_ID.set(id);
}

pub fn get_converter_drag_config() -> ConverterDragConfig {
    ConverterDragConfig {
        enabled: CONVERTER_CFG_ENABLED.load(Ordering::Relaxed),
        trigger_key: ConverterTriggerKey::from_u8(
            CONVERTER_CFG_TRIGGER_KEY.load(Ordering::Relaxed),
        ),
        flip_key: ConverterFlipKey::from_u8(CONVERTER_CFG_FLIP_KEY.load(Ordering::Relaxed)),
        browser_drag: CONVERTER_CFG_BROWSER_DRAG.load(Ordering::Relaxed),
    }
}

pub fn set_converter_drag_config(cfg: ConverterDragConfig) {
    CONVERTER_CFG_ENABLED.store(cfg.enabled, Ordering::Relaxed);
    CONVERTER_CFG_TRIGGER_KEY.store(cfg.trigger_key.to_u8(), Ordering::Relaxed);
    CONVERTER_CFG_FLIP_KEY.store(cfg.flip_key.to_u8(), Ordering::Relaxed);
    CONVERTER_CFG_BROWSER_DRAG.store(cfg.browser_drag, Ordering::Relaxed);
}

pub fn sync_trigger_config_from_settings(app: &AppHandle) {
    let enabled = crate::utils::get_setting_str(app, "zenith-converter-enabled")
        .as_deref()
        != Some("false");
    let trigger_raw = crate::utils::get_setting_str(app, "zenith-converter-trigger-key")
        .unwrap_or_else(|| "ctrl".to_string());
    let flip_raw = crate::utils::get_setting_str(app, "zenith-converter-flip-key")
        .unwrap_or_else(|| "trigger".to_string());
    let browser_drag = crate::utils::get_setting_str(app, "zenith-converter-browser-drag")
        .as_deref()
        != Some("false");

    set_converter_drag_config(ConverterDragConfig {
        enabled,
        trigger_key: ConverterTriggerKey::parse(&trigger_raw),
        flip_key: ConverterFlipKey::parse(&flip_raw),
        browser_drag,
    });
}

pub fn resolve_effective_flip_vk(
    flip_key: ConverterFlipKey,
    trigger_key: ConverterTriggerKey,
) -> Option<u16> {
    match flip_key {
        ConverterFlipKey::Trigger => match trigger_key {
            ConverterTriggerKey::Ctrl => Some(0x11),
            ConverterTriggerKey::Alt => Some(0x12),
            ConverterTriggerKey::Shift => Some(0x10),
            ConverterTriggerKey::RightDrag => Some(0x09),
        },
        ConverterFlipKey::Tab => Some(0x09),
        ConverterFlipKey::Space => Some(0x20),
        ConverterFlipKey::Ctrl => Some(0x11),
        ConverterFlipKey::Alt => Some(0x12),
        ConverterFlipKey::Shift => Some(0x10),
        ConverterFlipKey::RightClick | ConverterFlipKey::Off => None,
    }
}

pub fn vk_matches_flip_target(vk: u16, target_vk: u16) -> bool {
    match target_vk {
        0x11 => matches!(vk, 0x11 | 0xA2 | 0xA3),
        0x12 => matches!(vk, 0x12 | 0xA4 | 0xA5),
        0x10 => matches!(vk, 0x10 | 0xA0 | 0xA1),
        _ => vk == target_vk,
    }
}

pub fn step_converter_flip_key(
    wait_release: &mut bool,
    held: &mut bool,
    is_down: bool,
    is_up: bool,
) -> bool {
    if is_up {
        *wait_release = false;
        *held = false;
        return false;
    }
    if is_down {
        if *wait_release || *held {
            return false;
        }
        *held = true;
        return true;
    }
    false
}

pub fn reset_converter_flip_key_state() {
    let cfg = get_converter_drag_config();
    let is_down = resolve_effective_flip_vk(cfg.flip_key, cfg.trigger_key).is_some_and(|vk| unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let down = |k: u16| (GetAsyncKeyState(k as i32) as u16 & 0x8000) != 0;
        match vk {
            0x11 => down(0x11) || down(0xA2) || down(0xA3),
            0x12 => down(0x12) || down(0xA4) || down(0xA5),
            0x10 => down(0x10) || down(0xA0) || down(0xA1),
            other => down(other),
        }
    });
    CONVERTER_FLIP_WAIT_RELEASE.store(is_down, Ordering::Release);
    CONVERTER_FLIP_HELD.store(is_down, Ordering::Release);
    CONVERTER_FLIP_RIGHT_SWALLOWED.store(false, Ordering::Release);
}

pub fn emit_converter_flip_throttled(app: &AppHandle) -> bool {
    let epoch = CONVERTER_FLIP_EPOCH.get_or_init(Instant::now);
    let now_ms = epoch.elapsed().as_millis() as i64;
    let prev_ms = CONVERTER_LAST_FLIP_MS.load(Ordering::Relaxed);
    if now_ms - prev_ms < 140 {
        return false;
    }
    if CONVERTER_LAST_FLIP_MS
        .compare_exchange(prev_ms, now_ms, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return false;
    }
    let app_clone = app.clone();
    std::thread::spawn(move || {
        let _ = app_clone.emit("converter-flip", ());
    });
    true
}

pub fn handle_converter_flip_key(vk: u16, is_down: bool, is_up: bool, app: &AppHandle) -> bool {
    if !CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed) {
        return false;
    }
    let cfg = get_converter_drag_config();
    let Some(target_vk) = resolve_effective_flip_vk(cfg.flip_key, cfg.trigger_key) else {
        return false;
    };
    if !vk_matches_flip_target(vk, target_vk) {
        return false;
    }

    let mut wait_release = CONVERTER_FLIP_WAIT_RELEASE.load(Ordering::Acquire);
    let mut held = CONVERTER_FLIP_HELD.load(Ordering::Acquire);
    let should_flip = step_converter_flip_key(&mut wait_release, &mut held, is_down, is_up);
    CONVERTER_FLIP_WAIT_RELEASE.store(wait_release, Ordering::Release);
    CONVERTER_FLIP_HELD.store(held, Ordering::Release);

    if should_flip {
        emit_converter_flip_throttled(app);
    }

    // Consume Tab / Space so they don't reach background apps; never swallow modifiers.
    matches!(target_vk, 0x09 | 0x20)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConverterShowAction {
    Proceed,
    BailAlreadyInactive,
    CancelAndBail,
}

/// Pure session-guard decision for `show_overlay_for_converter`.
/// Never resurrects a cancelled or superseded `expected_session_id`, and signals
/// `CancelAndBail` when Compass or Splash owns the overlay.
pub fn evaluate_converter_show_session(
    expected_session_id: u64,
    current_session_id: u64,
    overlay_open: bool,
    radial_open: bool,
    in_splash: bool,
) -> ConverterShowAction {
    if expected_session_id == 0 || current_session_id != expected_session_id || !overlay_open {
        return ConverterShowAction::BailAlreadyInactive;
    }
    if radial_open || in_splash {
        return ConverterShowAction::CancelAndBail;
    }
    ConverterShowAction::Proceed
}

#[cfg(test)]
pub fn set_converter_overlay_open(open: bool) {
    let _guard = CONVERTER_SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    CONVERTER_OVERLAY_OPEN.store(open, Ordering::SeqCst);
}

pub fn prepare_converter_overlay_open() -> u64 {
    let _guard = CONVERTER_SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let session_id = CONVERTER_DRAG_SESSION_ID.fetch_add(1, Ordering::SeqCst) + 1;
    CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
    CONVERTER_OLE_DROP_DONE.store(false, Ordering::SeqCst);
    CONVERTER_CLOSE_DISPATCHED_SESSION.store(0, Ordering::SeqCst);
    CONVERTER_OVERLAY_OPEN.store(true, Ordering::SeqCst);
    reset_converter_flip_key_state();
    session_id
}

pub fn check_converter_show_session(
    expected_session_id: u64,
    radial_open: bool,
    in_splash: bool,
) -> ConverterShowAction {
    let _guard = CONVERTER_SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let action = evaluate_converter_show_session(
        expected_session_id,
        CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst),
        CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst),
        radial_open,
        in_splash,
    );
    if action == ConverterShowAction::CancelAndBail {
        CONVERTER_OVERLAY_OPEN.store(false, Ordering::SeqCst);
        CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
    }
    action
}

pub fn is_converter_session_current(expected_session_id: u64) -> bool {
    expected_session_id != 0 && CONVERTER_DRAG_SESSION_ID.load(Ordering::Acquire) == expected_session_id
}

pub fn reset_converter_state_for_radial(app: &AppHandle) {
    {
        let _guard = CONVERTER_SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        CONVERTER_DRAG_SESSION_ID.fetch_add(1, Ordering::SeqCst);
        CONVERTER_OVERLAY_OPEN.store(false, Ordering::SeqCst);
        CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
        CONVERTER_OLE_DROP_DONE.store(false, Ordering::SeqCst);
    }
    let _ = app.emit_to("overlay", "converter-donut-close", serde_json::json!({}));
}

pub fn close_converter_overlay(app: &AppHandle) {
    let was_open = {
        let _guard = CONVERTER_SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
        CONVERTER_OVERLAY_OPEN.swap(false, Ordering::SeqCst)
    };
    if was_open {
        let _ = app.emit_to("overlay", "converter-donut-close", serde_json::json!({}));
    }
    if !crate::services::MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
        && !crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed)
    {
        crate::commands::restore_overlay_click_through(app);
    }
}

pub fn close_converter_overlay_for_session(app: &AppHandle, session_id: u64) {
    let should_close = {
        let _guard = CONVERTER_SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst) == session_id
            && CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst)
            && !CONVERTER_OLE_DROP_DONE.load(Ordering::SeqCst)
        {
            CONVERTER_OVERLAY_OPEN.store(false, Ordering::SeqCst);
            CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
            true
        } else {
            false
        }
    };
    if should_close {
        let _ = app.emit_to("overlay", "converter-donut-close", serde_json::json!({}));
        if !crate::services::MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
            && !crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed)
        {
            crate::commands::restore_overlay_click_through(app);
        }
    }
}

pub fn request_close_converter_overlay_once(app: &AppHandle) {
    if !CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst) {
        return;
    }
    let session = CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst);
    if CONVERTER_CLOSE_DISPATCHED_SESSION.swap(session, Ordering::SeqCst) != session {
        let app_clone = app.clone();
        std::thread::spawn(move || {
            close_converter_overlay(&app_clone);
        });
    }
}

pub(super) static CONVERTER_PROGRESS_RECT: Mutex<Option<(f64, f64, f64, f64)>> = Mutex::new(None);

pub fn has_converter_progress_rect() -> bool {
    CONVERTER_PROGRESS_RECT
        .lock()
        .ok()
        .and_then(|guard| *guard)
        .is_some_and(|(x, y, width, height)| {
            x.is_finite()
                && y.is_finite()
                && width.is_finite()
                && height.is_finite()
                && width > 0.0
                && height > 0.0
        })
}

pub fn rect_contains_point(rect: Option<(f64, f64, f64, f64)>, rel_x: f64, rel_y: f64) -> bool {
    if !rel_x.is_finite() || !rel_y.is_finite() {
        return false;
    }
    let Some((x, y, width, height)) = rect else {
        return false;
    };
    if !x.is_finite()
        || !y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return false;
    }
    rel_x >= x && rel_x <= x + width && rel_y >= y && rel_y <= y + height
}

pub fn is_point_in_converter_progress_rect(rel_x: f64, rel_y: f64) -> bool {
    let Ok(guard) = CONVERTER_PROGRESS_RECT.lock() else {
        return false;
    };
    rect_contains_point(*guard, rel_x, rel_y)
}

#[tauri::command]
pub fn converter_set_progress_rect(x: f64, y: f64, width: f64, height: f64) {
    if let Ok(mut guard) = CONVERTER_PROGRESS_RECT.lock() {
        if x.is_finite()
            && y.is_finite()
            && width.is_finite()
            && height.is_finite()
            && width > 0.0
            && height > 0.0
        {
            *guard = Some((x, y, width, height));
        } else {
            *guard = None;
        }
    }
}

#[tauri::command]
pub fn converter_clear_progress_rect() {
    if let Ok(mut guard) = CONVERTER_PROGRESS_RECT.lock() {
        *guard = None;
    }
}

#[tauri::command]
pub fn converter_set_overlay_open(app: AppHandle, open: bool) {
    {
        let _guard = CONVERTER_SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        CONVERTER_OVERLAY_OPEN.store(open, Ordering::SeqCst);
        if open {
            reset_converter_flip_key_state();
        } else {
            CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
        }
    }
    if !open
        && !crate::services::MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
        && !crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed)
    {
        crate::commands::restore_overlay_click_through(&app);
    }
}

/// Pure arbitration guard determining whether a drag should activate the converter overlay.
pub fn should_open_converter_drag(
    converter_enabled: bool,
    radial_open: bool,
    over_notch_window: bool,
    trigger_held: bool,
    drag_distance_sq: i32,
    threshold_px: i32,
) -> bool {
    if !converter_enabled || radial_open || over_notch_window || !trigger_held {
        return false;
    }
    if drag_distance_sq < 0 {
        return false;
    }
    let min_dist = threshold_px.max(0) as i64;
    (drag_distance_sq as i64) >= min_dist * min_dist
}

/// Disarms an armed modifier-key drag once cursor travel reaches `threshold_px`
/// without the modifier held, preventing mid-drag Ctrl/Alt/Shift presses in normal
/// Explorer Move/Copy operations from activating Converter mid-flight.
/// `RightDrag` uses the mouse button itself rather than a keyboard modifier.
pub fn should_disarm_normal_drag(
    trigger_key: ConverterTriggerKey,
    trigger_held: bool,
    drag_distance_sq: i32,
    threshold_px: i32,
) -> bool {
    if matches!(trigger_key, ConverterTriggerKey::RightDrag) || trigger_held {
        return false;
    }
    if drag_distance_sq < 0 {
        return false;
    }
    let min_dist = threshold_px.max(0) as i64;
    (drag_distance_sq as i64) >= min_dist * min_dist
}

pub(super) fn normalize_process_stem(process_name: Option<&str>) -> Option<String> {
    let raw = process_name?.trim();
    if raw.is_empty() {
        return None;
    }
    let base = raw.rsplit(['\\', '/']).next().unwrap_or(raw).trim();
    if base.is_empty() {
        return None;
    }
    let lower = base.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower).trim();
    if stem.is_empty() {
        None
    } else {
        Some(stem.to_string())
    }
}

pub fn is_converter_browser_process(process_name: Option<&str>) -> bool {
    let Some(stem) = normalize_process_stem(process_name) else {
        return false;
    };
    BROWSER_PROCESSES.contains(&stem.as_str())
}

pub fn is_converter_explorer_or_desktop_class(window_class: Option<&str>) -> bool {
    let Some(cls) = window_class.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    EXPLORER_AND_DESKTOP_CLASSES
        .iter()
        .any(|known| known.eq_ignore_ascii_case(cls))
}

pub(super) fn is_rejected_shell_class(window_class: Option<&str>) -> bool {
    let Some(cls) = window_class.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    REJECTED_SHELL_CLASSES
        .iter()
        .any(|rejected| rejected.eq_ignore_ascii_case(cls))
}

pub(super) fn is_desktop_owned_layer_class(window_class: Option<&str>) -> bool {
    let Some(cls) = window_class.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    DESKTOP_OWNED_LAYER_CLASSES
        .iter()
        .any(|known| known.eq_ignore_ascii_case(cls))
}

/// Returns true if the drag originated from Explorer, Desktop, a supported file manager,
/// or a supported browser (only when `browser_drag_enabled` is true).
/// Rejects taskbar/shell chrome classes and restricts `explorer.exe` to Explorer/Desktop classes.
pub fn is_converter_drag_source(
    window_class: Option<&str>,
    process_name: Option<&str>,
    browser_drag_enabled: bool,
) -> bool {
    if is_rejected_shell_class(window_class) {
        return false;
    }

    let proc_stem = normalize_process_stem(process_name);
    let is_explorer_proc = proc_stem.as_deref() == Some("explorer");

    if is_converter_explorer_or_desktop_class(window_class)
        && (process_name.is_none() || is_explorer_proc)
    {
        return true;
    }
    if is_explorer_proc && is_desktop_owned_layer_class(window_class) {
        return true;
    }

    if let Some(stem) = proc_stem {
        if FILE_MANAGER_PROCESSES.contains(&stem.as_str()) {
            return true;
        }
        if browser_drag_enabled && BROWSER_PROCESSES.contains(&stem.as_str()) {
            return true;
        }
    }
    false
}

pub(super) fn is_supported_drag_url(candidate: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("http://") && trimmed.len() > "http://".len())
        || (lower.starts_with("https://") && trimmed.len() > "https://".len())
        || (lower.starts_with("file://") && trimmed.len() > "file://".len())
        || (lower.starts_with("ftp://") && trimmed.len() > "ftp://".len())
}

pub(super) fn parse_url_lines(raw: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if is_supported_drag_url(trimmed) && !urls.iter().any(|u| u == trimmed) {
            urls.push(trimmed.to_string());
        }
    }
    urls
}

pub(super) const MAX_URL_UNITS: usize = 1 << 15;
pub(super) const MAX_CF_HTML_BYTES: usize = 44 * 1024 * 1024;
