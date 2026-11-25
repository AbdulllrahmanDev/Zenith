use super::browser_drop::{
    extract_extension_from_name, infer_extension_from_magic_bytes, is_blocked_executable_ext,
    is_executable_magic_bytes, is_supported_drag_url, parse_browser_drop_payload, parse_url_lines,
    sanitize_download_filename, unique_download_path, BrowserDragSource, MAX_BROWSER_DOWNLOAD_BYTES,
    MAX_CF_HTML_BYTES, MAX_DATA_URI_UNITS, MAX_URL_UNITS,
};
use super::resolve_converter_paths;
use super::state::normalize_directory_hints_for_ui;
use std::cell::UnsafeCell;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

// ─── Drag Trigger Config, Arbitration & Overlay IDropTarget Bridge ───────────

const REJECTED_SHELL_CLASSES: &[&str] = &[
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "MSTaskSwWClass",
    "TaskListThumbnailWnd",
    "TrayNotifyWnd",
    "TopLevelWindowForOverflowXamlIsland",
    "Windows.UI.Core.CoreWindow",
];

const EXPLORER_AND_DESKTOP_CLASSES: &[&str] = &[
    "CabinetWClass",
    "ExploreWClass",
    "Progman",
    "WorkerW",
];

const DESKTOP_OWNED_LAYER_CLASSES: &[&str] = &[
    "SHELLDLL_DefView",
    "SysListView32",
    "DirectUIHWND",
];

const FILE_MANAGER_PROCESSES: &[&str] = &[
    "files",
    "dopus",
    "totalcmd64",
    "totalcmd",
    "xyplorer",
    "onecommander",
    "q-dir",
    "freecommander",
    "fpilot",
    "xplorer2_64",
    "rustyfiles",
];

const BROWSER_PROCESSES: &[&str] = &[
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
pub struct ConverterDragConfig {
    pub enabled: bool,
    pub trigger_key: ConverterTriggerKey,
    pub browser_drag: bool,
}

impl Default for ConverterDragConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            trigger_key: ConverterTriggerKey::Ctrl,
            browser_drag: true,
        }
    }
}

static CONVERTER_CFG_ENABLED: AtomicBool = AtomicBool::new(true);
static CONVERTER_CFG_TRIGGER_KEY: AtomicU8 = AtomicU8::new(0);
static CONVERTER_CFG_BROWSER_DRAG: AtomicBool = AtomicBool::new(true);

pub static CONVERTER_OVERLAY_OPEN: AtomicBool = AtomicBool::new(false);
pub static CONVERTER_OLE_DRAG_ENTERED: AtomicBool = AtomicBool::new(false);
pub static CONVERTER_OLE_DROP_DONE: AtomicBool = AtomicBool::new(false);
pub static CONVERTER_DRAG_IS_BROWSER: AtomicBool = AtomicBool::new(false);
pub static CONVERTER_DRAG_SESSION_ID: AtomicU64 = AtomicU64::new(0);
static CONVERTER_CLOSE_DISPATCHED_SESSION: AtomicU64 = AtomicU64::new(0);
static CONVERTER_SESSION_LOCK: Mutex<()> = Mutex::new(());
static MAIN_THREAD_ID: OnceLock<ThreadId> = OnceLock::new();

pub fn set_main_thread_id(id: ThreadId) {
    let _ = MAIN_THREAD_ID.set(id);
}

pub fn get_converter_drag_config() -> ConverterDragConfig {
    ConverterDragConfig {
        enabled: CONVERTER_CFG_ENABLED.load(Ordering::Relaxed),
        trigger_key: ConverterTriggerKey::from_u8(
            CONVERTER_CFG_TRIGGER_KEY.load(Ordering::Relaxed),
        ),
        browser_drag: CONVERTER_CFG_BROWSER_DRAG.load(Ordering::Relaxed),
    }
}

pub fn set_converter_drag_config(cfg: ConverterDragConfig) {
    CONVERTER_CFG_ENABLED.store(cfg.enabled, Ordering::Relaxed);
    CONVERTER_CFG_TRIGGER_KEY.store(cfg.trigger_key.to_u8(), Ordering::Relaxed);
    CONVERTER_CFG_BROWSER_DRAG.store(cfg.browser_drag, Ordering::Relaxed);
}

pub fn sync_trigger_config_from_settings(app: &AppHandle) {
    let enabled = crate::utils::get_setting_str(app, "zenith-converter-enabled")
        .as_deref()
        != Some("false");
    let trigger_raw = crate::utils::get_setting_str(app, "zenith-converter-trigger-key")
        .unwrap_or_else(|| "ctrl".to_string());
    let browser_drag = crate::utils::get_setting_str(app, "zenith-converter-browser-drag")
        .as_deref()
        != Some("false");

    set_converter_drag_config(ConverterDragConfig {
        enabled,
        trigger_key: ConverterTriggerKey::parse(&trigger_raw),
        browser_drag,
    });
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

static CONVERTER_PROGRESS_RECT: Mutex<Option<(f64, f64, f64, f64)>> = Mutex::new(None);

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
        if !open {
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

fn normalize_process_stem(process_name: Option<&str>) -> Option<String> {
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

fn is_rejected_shell_class(window_class: Option<&str>) -> bool {
    let Some(cls) = window_class.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    REJECTED_SHELL_CLASSES
        .iter()
        .any(|rejected| rejected.eq_ignore_ascii_case(cls))
}

fn is_desktop_owned_layer_class(window_class: Option<&str>) -> bool {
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

/// Keeps registered converter drop-target HWNDs and COM `IDropTarget` instances
/// alive for the lifetime of OLE drag-and-drop registration.
struct ConverterTargetStore(
    #[allow(dead_code)] Vec<isize>,
    #[allow(dead_code)] Vec<windows::Win32::System::Ole::IDropTarget>,
);
unsafe impl Send for ConverterTargetStore {}

static CONVERTER_DROP_TARGETS: Mutex<Option<ConverterTargetStore>> = Mutex::new(None);
static CF_INETURL_W: OnceLock<u16> = OnceLock::new();
static CF_INETURL_A: OnceLock<u16> = OnceLock::new();
static CF_HTML_FORMAT: OnceLock<u16> = OnceLock::new();
static CF_FILEDESCRIPTOR_W: OnceLock<u16> = OnceLock::new();
static CF_FILECONTENTS_FORMAT: OnceLock<u16> = OnceLock::new();
static CF_TEXT_URI_LIST: OnceLock<u16> = OnceLock::new();

fn cf_ineturl_w() -> u16 {
    *CF_INETURL_W.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "UniformResourceLocatorW"
        )) as u16
    })
}

fn cf_ineturl_a() -> u16 {
    *CF_INETURL_A.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "UniformResourceLocator"
        )) as u16
    })
}

fn cf_html_format() -> u16 {
    *CF_HTML_FORMAT.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "HTML Format"
        )) as u16
    })
}

fn cf_filedescriptor_w() -> u16 {
    *CF_FILEDESCRIPTOR_W.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "FileGroupDescriptorW"
        )) as u16
    })
}

fn cf_filecontents_format() -> u16 {
    *CF_FILECONTENTS_FORMAT.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "FileContents"
        )) as u16
    })
}

fn cf_text_uri_list() -> u16 {
    *CF_TEXT_URI_LIST.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "text/uri-list"
        )) as u16
    })
}

struct VirtualFileDescriptor {
    index: usize,
    raw_name: String,
    expected_size: Option<u64>,
}

struct ConverterDragPayload {
    paths: Vec<String>,
    virtual_names: Vec<String>,
    urls: Vec<String>,
    is_browser_drag: bool,
}

#[windows::core::implement(windows::Win32::System::Ole::IDropTarget)]
struct ConverterDropTarget {
    app: AppHandle,
    enter_valid: UnsafeCell<bool>,
    cursor_effect: UnsafeCell<windows::Win32::System::Ole::DROPEFFECT>,
    last_css_pos: UnsafeCell<Option<(i32, i32)>>,
    cached_payload: UnsafeCell<Option<ConverterDragPayload>>,
}

impl ConverterDropTarget {
    unsafe fn extract_files(data: &windows::Win32::System::Com::IDataObject) -> Vec<String> {
        use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
        use windows::Win32::System::Ole::{ReleaseStgMedium, CF_HDROP};
        use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let Ok(mut medium) = data.GetData(&format) else {
            return Vec::new();
        };
        if medium.tymed != TYMED_HGLOBAL.0 as u32 {
            ReleaseStgMedium(&mut medium);
            return Vec::new();
        }
        let hdrop = HDROP(medium.u.hGlobal.0 as _);
        if hdrop.0.is_null() {
            ReleaseStgMedium(&mut medium);
            return Vec::new();
        }
        let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
        if count == 0 || count == u32::MAX {
            ReleaseStgMedium(&mut medium);
            return Vec::new();
        }
        const MAX_DROP_FILES: usize = 4096;
        const MAX_PATH_UNITS: usize = 32768;
        let capped_count = (count as usize).min(MAX_DROP_FILES);
        let mut paths = Vec::with_capacity(capped_count);
        for i in 0..capped_count as u32 {
            let expected = DragQueryFileW(hdrop, i, None);
            if expected == 0 || expected == u32::MAX {
                continue;
            }
            let buf_chars = (expected as usize).min(MAX_PATH_UNITS);
            let mut buf = vec![0u16; buf_chars + 1];
            let copied = (DragQueryFileW(hdrop, i, Some(&mut buf)) as usize).min(buf.len());
            if copied > 0 {
                let path = String::from_utf16_lossy(&buf[..copied]);
                if !path.trim().is_empty() {
                    paths.push(path);
                }
            }
        }
        ReleaseStgMedium(&mut medium);
        normalize_directory_hints_for_ui(paths)
    }

    unsafe fn read_hglobal_bytes(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
        max_bytes: usize,
    ) -> Option<Vec<u8>> {
        use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
        use windows::Win32::System::Ole::ReleaseStgMedium;

        let format = FORMATETC {
            cfFormat: cf,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let mut medium = data.GetData(&format).ok()?;
        if medium.tymed != TYMED_HGLOBAL.0 as u32 || medium.u.hGlobal.0.is_null() {
            ReleaseStgMedium(&mut medium);
            return None;
        }
        let ptr = GlobalLock(medium.u.hGlobal) as *const u8;
        if ptr.is_null() {
            ReleaseStgMedium(&mut medium);
            return None;
        }
        let alloc_bytes = GlobalSize(medium.u.hGlobal);
        let capped = alloc_bytes.min(max_bytes);
        let bytes = if capped == 0 {
            None
        } else {
            Some(std::slice::from_raw_parts(ptr, capped).to_vec())
        };
        let _ = GlobalUnlock(medium.u.hGlobal);
        ReleaseStgMedium(&mut medium);
        bytes
    }

    unsafe fn extract_hglobal_utf16_capped(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
        max_units: usize,
    ) -> Option<String> {
        let bytes = Self::read_hglobal_bytes(data, cf, max_units.saturating_mul(2))?;
        let mut units = Vec::with_capacity(bytes.len() / 2);
        for &pair in bytes.as_chunks::<2>().0 {
            let unit = u16::from_le_bytes(pair);
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        (!units.is_empty()).then(|| String::from_utf16_lossy(&units))
    }

    unsafe fn extract_hglobal_utf16(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
    ) -> Option<String> {
        Self::extract_hglobal_utf16_capped(data, cf, MAX_URL_UNITS)
    }

    unsafe fn extract_hglobal_utf8(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
        max_bytes: usize,
    ) -> Option<String> {
        let bytes = Self::read_hglobal_bytes(data, cf, max_bytes)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        (end > 0).then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    unsafe fn extract_hglobal_ansi(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
    ) -> Option<String> {
        Self::extract_hglobal_utf8(data, cf, MAX_URL_UNITS)
    }

    unsafe fn extract_cf_html(data: &windows::Win32::System::Com::IDataObject) -> Option<String> {
        let cf = cf_html_format();
        if cf == 0 {
            return None;
        }
        Self::extract_hglobal_utf8(data, cf, MAX_CF_HTML_BYTES)
    }

    unsafe fn extract_raw_url_candidate(
        data: &windows::Win32::System::Com::IDataObject,
    ) -> Option<String> {
        use windows::Win32::System::Ole::CF_UNICODETEXT;

        let cf_w = cf_ineturl_w();
        if cf_w != 0 {
            if let Some(raw) = Self::extract_hglobal_utf16_capped(data, cf_w, MAX_DATA_URI_UNITS) {
                if !raw.trim().is_empty() {
                    return Some(raw);
                }
            }
        }
        let cf_a = cf_ineturl_a();
        if cf_a != 0 {
            if let Some(raw) = Self::extract_hglobal_utf8(data, cf_a, MAX_CF_HTML_BYTES) {
                if !raw.trim().is_empty() {
                    return Some(raw);
                }
            }
        }
        let cf_uri = cf_text_uri_list();
        if cf_uri != 0 {
            if let Some(raw) = Self::extract_hglobal_utf8(data, cf_uri, MAX_URL_UNITS) {
                if !raw.trim().is_empty() {
                    return Some(raw);
                }
            }
        }
        if let Some(raw) =
            Self::extract_hglobal_utf16_capped(data, CF_UNICODETEXT.0, MAX_DATA_URI_UNITS)
        {
            if !raw.trim().is_empty() {
                return Some(raw);
            }
        }
        None
    }

    unsafe fn extract_virtual_descriptors(
        data: &windows::Win32::System::Com::IDataObject,
    ) -> Vec<VirtualFileDescriptor> {
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
        use windows::Win32::UI::Shell::{FILEDESCRIPTORW, FILEGROUPDESCRIPTORW, FD_ATTRIBUTES, FD_FILESIZE};

        let cf = cf_filedescriptor_w();
        if cf == 0 {
            return Vec::new();
        }
        const MAX_VIRTUAL_ITEMS: usize = 64;
        let max_bytes =
            std::mem::size_of::<u32>() + MAX_VIRTUAL_ITEMS * std::mem::size_of::<FILEDESCRIPTORW>();
        let Some(bytes) = Self::read_hglobal_bytes(data, cf, max_bytes) else {
            return Vec::new();
        };
        if bytes.len() < std::mem::size_of::<u32>() {
            return Vec::new();
        }
        let c_items = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        if c_items == 0 {
            return Vec::new();
        }
        let fgd_offset = std::mem::offset_of!(FILEGROUPDESCRIPTORW, fgd);
        let entry_size = std::mem::size_of::<FILEDESCRIPTORW>();
        let capped = c_items.min(MAX_VIRTUAL_ITEMS);
        let mut out = Vec::new();
        for idx in 0..capped {
            let start = fgd_offset + idx * entry_size;
            let end = start + entry_size;
            if end > bytes.len() {
                break;
            }
            let desc = std::ptr::read_unaligned(bytes[start..end].as_ptr() as *const FILEDESCRIPTORW);
            if (desc.dwFlags & FD_ATTRIBUTES.0 as u32) != 0
                && (desc.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0
            {
                continue;
            }
            let c_file_name = desc.cFileName;
            let name_len = c_file_name
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(c_file_name.len());
            let raw_name = String::from_utf16_lossy(&c_file_name[..name_len])
                .trim()
                .to_string();
            if raw_name.is_empty() {
                continue;
            }
            if extract_extension_from_name(&raw_name)
                .as_deref()
                .is_some_and(is_blocked_executable_ext)
            {
                continue;
            }
            let expected_size = if (desc.dwFlags & FD_FILESIZE.0 as u32) != 0 {
                Some(((desc.nFileSizeHigh as u64) << 32) | (desc.nFileSizeLow as u64))
            } else {
                None
            };
            if expected_size.is_some_and(|sz| sz > MAX_BROWSER_DOWNLOAD_BYTES) {
                continue;
            }
            out.push(VirtualFileDescriptor {
                index: idx,
                raw_name,
                expected_size,
            });
        }
        out
    }

    unsafe fn materialize_single_virtual_file(
        data: &windows::Win32::System::Com::IDataObject,
        desc: &VirtualFileDescriptor,
        total_items: usize,
        downloads_dir: &Path,
        fallback_ext: &str,
    ) -> Option<String> {
        use windows::Win32::System::Com::{
            DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL, TYMED_ISTREAM,
        };
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
        use windows::Win32::System::Ole::ReleaseStgMedium;

        let cf = cf_filecontents_format();
        if cf == 0 {
            return None;
        }
        let mut format = FORMATETC {
            cfFormat: cf,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: desc.index as i32,
            tymed: (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0) as u32,
        };
        let mut medium = match data.GetData(&format) {
            Ok(m) => m,
            Err(_) if total_items == 1 && desc.index == 0 => {
                format.lindex = -1;
                data.GetData(&format).ok()?
            }
            Err(_) => return None,
        };

        std::fs::create_dir_all(downloads_dir).ok()?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let part_path = downloads_dir.join(format!("virtual_{}_{}_{}.part", std::process::id(), desc.index, nanos));

        let mut magic_head: Vec<u8> = Vec::with_capacity(64);
        let mut total_written: u64 = 0;
        let max_allowed = desc
            .expected_size
            .map(|sz| sz.min(MAX_BROWSER_DOWNLOAD_BYTES))
            .unwrap_or(MAX_BROWSER_DOWNLOAD_BYTES);

        let write_ok = if medium.tymed == TYMED_HGLOBAL.0 as u32 && !medium.u.hGlobal.0.is_null() {
            let ptr = GlobalLock(medium.u.hGlobal) as *const u8;
            let ok = if !ptr.is_null() {
                let sz = GlobalSize(medium.u.hGlobal) as u64;
                if sz > 0 && sz <= max_allowed {
                    let slice = std::slice::from_raw_parts(ptr, sz as usize);
                    let take = slice.len().min(64);
                    magic_head.extend_from_slice(&slice[..take]);
                    if is_executable_magic_bytes(&magic_head) {
                        false
                    } else if let Ok(mut f) = std::fs::File::create(&part_path) {
                        total_written = sz;
                        f.write_all(slice).is_ok() && f.flush().is_ok()
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            };
            let _ = GlobalUnlock(medium.u.hGlobal);
            ok
        } else if medium.tymed == TYMED_ISTREAM.0 as u32 {
            if let Some(stream) = medium.u.pstm.as_ref() {
                if let Ok(mut f) = std::fs::File::create(&part_path) {
                    let mut buf = [0u8; 65536];
                    let mut ok = true;
                    loop {
                        let mut read_bytes = 0u32;
                        let hr = stream.Read(
                            buf.as_mut_ptr() as *mut _,
                            buf.len() as u32,
                            Some(&mut read_bytes),
                        );
                        if hr.is_err() {
                            ok = false;
                            break;
                        }
                        if read_bytes == 0 {
                            break;
                        }
                        let chunk = &buf[..read_bytes as usize];
                        total_written = total_written.saturating_add(chunk.len() as u64);
                        if total_written > max_allowed {
                            ok = false;
                            break;
                        }
                        if magic_head.len() < 64 {
                            let take = (64 - magic_head.len()).min(chunk.len());
                            magic_head.extend_from_slice(&chunk[..take]);
                        }
                        if is_executable_magic_bytes(&magic_head) {
                            ok = false;
                            break;
                        }
                        if f.write_all(chunk).is_err() {
                            ok = false;
                            break;
                        }
                    }
                    ok && total_written > 0 && f.flush().is_ok()
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };

        ReleaseStgMedium(&mut medium);

        if !write_ok || total_written == 0 {
            let _ = std::fs::remove_file(&part_path);
            return None;
        }

        let name_ext = extract_extension_from_name(&desc.raw_name);
        let magic_ext = infer_extension_from_magic_bytes(&magic_head).map(str::to_string);
        let chosen_ext = name_ext
            .or(magic_ext)
            .unwrap_or_else(|| fallback_ext.to_string());
        if is_blocked_executable_ext(&chosen_ext) {
            let _ = std::fs::remove_file(&part_path);
            return None;
        }

        let clean_name = sanitize_download_filename(&desc.raw_name, &chosen_ext);
        if extract_extension_from_name(&clean_name)
            .as_deref()
            .is_some_and(is_blocked_executable_ext)
        {
            let _ = std::fs::remove_file(&part_path);
            return None;
        }
        let dest = unique_download_path(downloads_dir, &clean_name);
        if std::fs::rename(&part_path, &dest).is_err() {
            let _ = std::fs::remove_file(&part_path);
            return None;
        }
        Some(dest.to_string_lossy().to_string())
    }

    unsafe fn extract_urls(data: &windows::Win32::System::Com::IDataObject) -> Vec<String> {
        use windows::Win32::System::Ole::CF_UNICODETEXT;

        let mut urls = Vec::new();
        let cf_w = cf_ineturl_w();
        if cf_w != 0 {
            if let Some(raw) = Self::extract_hglobal_utf16(data, cf_w) {
                for url in parse_url_lines(&raw) {
                    if !urls.contains(&url) {
                        urls.push(url);
                    }
                }
            }
        }
        if urls.is_empty() {
            let cf_a = cf_ineturl_a();
            if cf_a != 0 {
                if let Some(raw) = Self::extract_hglobal_ansi(data, cf_a) {
                    for url in parse_url_lines(&raw) {
                        if !urls.contains(&url) {
                            urls.push(url);
                        }
                    }
                }
            }
        }
        if urls.is_empty() {
            if let Some(raw) = Self::extract_hglobal_utf16(data, CF_UNICODETEXT.0) {
                let all_lines_urls = raw
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .all(is_supported_drag_url);
                if all_lines_urls {
                    urls = parse_url_lines(&raw);
                }
            }
        }
        urls
    }

    unsafe fn extract_payload(
        &self,
        data: &windows::Win32::System::Com::IDataObject,
        materialize_virtual: bool,
    ) -> ConverterDragPayload {
        let mut paths = Self::extract_files(data);
        let cf_html = Self::extract_cf_html(data);
        let raw_url_text = Self::extract_raw_url_candidate(data);
        let descriptors = if paths.is_empty() {
            Self::extract_virtual_descriptors(data)
        } else {
            Vec::new()
        };

        let is_browser_source = CONVERTER_DRAG_IS_BROWSER.load(Ordering::Relaxed)
            || cf_html.is_some()
            || !descriptors.is_empty();

        let parsed_browser = if paths.is_empty() {
            parse_browser_drop_payload(cf_html.as_deref(), raw_url_text.as_deref())
        } else {
            None
        };

        let mut urls = Vec::new();
        let fallback_ext = match &parsed_browser {
            Some(BrowserDragSource::ImageDataUri { raw_uri, suggested_name, .. }) => {
                urls.push(raw_uri.clone());
                extract_extension_from_name(suggested_name).unwrap_or_else(|| "png".to_string())
            }
            Some(BrowserDragSource::RemoteImageUrl { url, suggested_name }) => {
                urls.push(url.clone());
                extract_extension_from_name(suggested_name).unwrap_or_else(|| "png".to_string())
            }
            Some(BrowserDragSource::RemoteFileUrl { url, suggested_name }) => {
                urls.push(url.clone());
                extract_extension_from_name(suggested_name).unwrap_or_else(|| "bin".to_string())
            }
            None => {
                if paths.is_empty() && !is_browser_source {
                    urls = Self::extract_urls(data);
                }
                "png".to_string()
            }
        };

        let mut virtual_names = Vec::new();
        if paths.is_empty() && !descriptors.is_empty() {
            if materialize_virtual {
                if let Ok(conv_paths) = resolve_converter_paths(&self.app) {
                    for desc in &descriptors {
                        if let Some(saved) = Self::materialize_single_virtual_file(
                            data,
                            desc,
                            descriptors.len(),
                            &conv_paths.downloads_dir,
                            &fallback_ext,
                        ) {
                            paths.push(saved);
                        }
                    }
                    if !paths.is_empty() {
                        urls.clear();
                    }
                }
            } else {
                for desc in &descriptors {
                    let item_ext = extract_extension_from_name(&desc.raw_name)
                        .unwrap_or_else(|| fallback_ext.clone());
                    virtual_names.push(sanitize_download_filename(&desc.raw_name, &item_ext));
                }
            }
        }

        let is_browser_drag = is_browser_source || (paths.is_empty() && !urls.is_empty());
        ConverterDragPayload {
            paths,
            virtual_names,
            urls,
            is_browser_drag,
        }
    }
}

#[allow(non_snake_case)]
impl windows::Win32::System::Ole::IDropTarget_Impl for ConverterDropTarget_Impl {
    fn DragEnter(
        &self,
        pdata: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _keys: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        effect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_NONE};

        if crate::services::is_point_over_notch_window(POINT { x: pt.x, y: pt.y }) {
            unsafe {
                *self.enter_valid.get() = false;
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
            }
            close_converter_overlay(&self.app);
            return Ok(());
        }

        let payload = pdata
            .as_ref()
            .map(|data| unsafe { self.extract_payload(data, false) })
            .unwrap_or(ConverterDragPayload {
                paths: Vec::new(),
                virtual_names: Vec::new(),
                urls: Vec::new(),
                is_browser_drag: false,
            });

        let browser_allowed = get_converter_drag_config().browser_drag;
        let has_any = !payload.paths.is_empty()
            || !payload.virtual_names.is_empty()
            || !payload.urls.is_empty();
        if !has_any || (payload.is_browser_drag && payload.paths.is_empty() && !browser_allowed) {
            unsafe {
                *self.enter_valid.get() = false;
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
            }
            close_converter_overlay(&self.app);
            return Ok(());
        }

        let (x, y) = crate::services::screen_to_radial_css(pt.x, pt.y);
        let real_paths = payload.paths.clone();
        let virtual_names = payload.virtual_names.clone();
        let open_urls = payload.urls.clone();
        let is_browser_drag = payload.is_browser_drag;

        unsafe {
            *self.enter_valid.get() = true;
            *self.cursor_effect.get() = DROPEFFECT_COPY;
            *self.last_css_pos.get() = Some((x, y));
            *self.cached_payload.get() = Some(payload);
            if !effect.is_null() {
                *effect = DROPEFFECT_COPY;
            }
        }
        CONVERTER_OLE_DRAG_ENTERED.store(true, Ordering::SeqCst);

        let _ = self.app.emit_to(
            "overlay",
            "converter-donut-open",
            serde_json::json!({
                "x": x,
                "y": y,
                "paths": real_paths,
                "virtualNames": virtual_names,
                "urls": open_urls,
                "isBrowserDrag": is_browser_drag,
            }),
        );
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        effect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::Ole::DROPEFFECT_NONE;

        unsafe {
            if crate::services::is_point_over_notch_window(POINT { x: pt.x, y: pt.y }) {
                *self.enter_valid.get() = false;
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
                CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
                close_converter_overlay(&self.app);
                return Ok(());
            }

            if !effect.is_null() {
                *effect = *self.cursor_effect.get();
            }
            if *self.enter_valid.get() {
                let (x, y) = crate::services::screen_to_radial_css(pt.x, pt.y);
                let last = &mut *self.last_css_pos.get();
                if *last != Some((x, y)) {
                    *last = Some((x, y));
                    let _ = self.app.emit_to(
                        "overlay",
                        "converter-donut-drag-move",
                        serde_json::json!({ "x": x, "y": y }),
                    );
                }
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        if unsafe { *self.enter_valid.get() } {
            unsafe {
                *self.enter_valid.get() = false;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
            }
            CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
            close_converter_overlay(&self.app);
        }
        Ok(())
    }

    fn Drop(
        &self,
        pdata: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _keys: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        effect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::Ole::DROPEFFECT_NONE;

        let over_notch = crate::services::is_point_over_notch_window(POINT { x: pt.x, y: pt.y });
        let enter_valid = unsafe { *self.enter_valid.get() };
        if over_notch || !enter_valid {
            unsafe {
                *self.enter_valid.get() = false;
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
            }
            CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
            if over_notch {
                close_converter_overlay(&self.app);
            }
            return Ok(());
        }

        unsafe {
            *self.enter_valid.get() = false;
            *self.last_css_pos.get() = None;
        }
        let cached = unsafe { (*self.cached_payload.get()).take() };
        let extracted = pdata
            .as_ref()
            .map(|data| unsafe { self.extract_payload(data, true) });

        let (paths, urls, is_browser_drag) = match extracted {
            Some(p) if !p.paths.is_empty() || !p.urls.is_empty() => {
                (p.paths, p.urls, p.is_browser_drag)
            }
            _ => {
                if let Some(cached_payload) = cached {
                    // Never forward unmaterialized `virtual_names` as real file paths.
                    (
                        cached_payload.paths,
                        cached_payload.urls,
                        cached_payload.is_browser_drag,
                    )
                } else {
                    (
                        Vec::new(),
                        Vec::new(),
                        CONVERTER_DRAG_IS_BROWSER.load(Ordering::Relaxed),
                    )
                }
            }
        };

        let browser_allowed = get_converter_drag_config().browser_drag;
        if (paths.is_empty() && urls.is_empty())
            || (is_browser_drag && paths.is_empty() && !browser_allowed)
        {
            unsafe {
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
            }
            CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
            close_converter_overlay(&self.app);
            return Ok(());
        }

        unsafe {
            if !effect.is_null() {
                *effect = *self.cursor_effect.get();
            }
        }

        let (x, y) = crate::services::screen_to_radial_css(pt.x, pt.y);
        CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
        CONVERTER_OLE_DROP_DONE.store(true, Ordering::SeqCst);

        let _ = self.app.emit_to(
            "overlay",
            "converter-donut-drop",
            serde_json::json!({
                "x": x,
                "y": y,
                "paths": paths,
                "urls": urls,
                "isBrowserDrag": is_browser_drag,
            }),
        );
        Ok(())
    }
}

fn collect_overlay_hwnds(top: windows::Win32::Foundation::HWND) -> Vec<isize> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::EnumChildWindows;

    unsafe extern "system" fn child_proc(child: HWND, lparam: LPARAM) -> BOOL {
        let out = &mut *(lparam.0 as *mut Vec<isize>);
        out.push(child.0 as isize);
        BOOL(1)
    }

    let mut hwnds = vec![top.0 as isize];
    unsafe {
        let _ = EnumChildWindows(
            Some(top),
            Some(child_proc),
            LPARAM(&mut hwnds as *mut Vec<isize> as isize),
        );
    }
    hwnds.sort_unstable();
    hwnds.dedup();
    hwnds
}

unsafe fn inject_converter_target(
    hwnd: windows::Win32::Foundation::HWND,
    app: &AppHandle,
    out: &mut Vec<windows::Win32::System::Ole::IDropTarget>,
) {
    use windows::Win32::System::Ole::{
        IDropTarget, RegisterDragDrop, RevokeDragDrop, DROPEFFECT_NONE,
    };

    let target: IDropTarget = ConverterDropTarget {
        app: app.clone(),
        enter_valid: UnsafeCell::new(false),
        cursor_effect: UnsafeCell::new(DROPEFFECT_NONE),
        last_css_pos: UnsafeCell::new(None),
        cached_payload: UnsafeCell::new(None),
    }
    .into();
    let _ = RevokeDragDrop(hwnd);
    if RegisterDragDrop(hwnd, &target).is_ok() {
        out.push(target);
    }
}

/// (Re)registers the converter OLE IDropTarget on `"overlay"` and all its current
/// descendant child windows. Must run on the main thread that owns `"overlay"`.
pub fn setup_converter_drop(app: &AppHandle) {
    if CONVERTER_OLE_DRAG_ENTERED.load(Ordering::Acquire) {
        return;
    }
    let Some(win) = app.get_webview_window("overlay") else {
        return;
    };
    let Ok(hwnd) = win.hwnd() else {
        return;
    };

    let hwnds = collect_overlay_hwnds(hwnd);
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut targets = Vec::with_capacity(hwnds.len());
        let mut registered_hwnds = Vec::with_capacity(hwnds.len());
        for raw in hwnds {
            let child_hwnd = HWND(raw as *mut _);
            let before = targets.len();
            inject_converter_target(child_hwnd, app, &mut targets);
            if targets.len() > before {
                registered_hwnds.push(raw);
            }
        }
        if let Ok(mut guard) = CONVERTER_DROP_TARGETS.lock() {
            *guard = Some(ConverterTargetStore(registered_hwnds, targets));
        }
    }
}

/// Ensures `"overlay"` and all its current child windows have `ConverterDropTarget` registered,
/// only re-registering if child HWNDs changed (e.g. WebView2 recreated its render child).
pub fn ensure_converter_drop(app: &AppHandle) {
    let Some(win) = app.get_webview_window("overlay") else {
        return;
    };
    let Ok(hwnd) = win.hwnd() else {
        return;
    };
    let current = collect_overlay_hwnds(hwnd);
    let already_matches = CONVERTER_DROP_TARGETS
        .lock()
        .ok()
        .is_some_and(|guard| {
            guard
                .as_ref()
                .is_some_and(|store| !store.0.is_empty() && store.0 == current)
        });
    if !already_matches {
        setup_converter_drop(app);
    }
}

pub fn ensure_converter_drop_synced(app: &AppHandle) {
    if MAIN_THREAD_ID
        .get()
        .is_some_and(|&id| id == std::thread::current().id())
    {
        ensure_converter_drop(app);
        return;
    }
    let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
    let app_clone = app.clone();
    if app
        .run_on_main_thread(move || {
            ensure_converter_drop(&app_clone);
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = rx.recv_timeout(Duration::from_millis(80));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_open_converter_drag_arbitrates_all_guards() {
        assert!(!should_open_converter_drag(false, false, false, true, 100, 4));
        assert!(!should_open_converter_drag(true, true, false, true, 100, 4));
        assert!(!should_open_converter_drag(true, false, true, true, 100, 4));
        assert!(!should_open_converter_drag(true, false, false, false, 100, 4));
        assert!(!should_open_converter_drag(true, false, false, true, 15, 4));
        assert!(!should_open_converter_drag(true, false, false, true, -1, 4));

        assert!(should_open_converter_drag(true, false, false, true, 16, 4));
        assert!(should_open_converter_drag(true, false, false, true, 100, 4));
    }

    #[test]
    fn is_converter_drag_source_matches_file_managers_and_optional_browsers() {
        for class in ["CabinetWClass", "ExploreWClass", "Progman", "WorkerW"] {
            assert!(
                is_converter_drag_source(Some(class), Some("explorer"), false),
                "expected class {class} with explorer to match"
            );
            assert!(
                is_converter_drag_source(Some(class), Some("explorer.exe"), false),
                "expected class {class} with explorer.exe to match"
            );
            assert!(is_converter_drag_source(Some(class), None, false));
        }
        assert!(is_converter_drag_source(
            Some("SHELLDLL_DefView"),
            Some("explorer"),
            false
        ));
        assert!(is_converter_drag_source(
            Some("QWidget"),
            Some("dopus"),
            false
        ));

        for proc_name in [
            "Files",
            "Files.exe",
            "dopus",
            "dopus.exe",
            "TOTALCMD64",
            "TOTALCMD64.EXE",
            "TOTALCMD",
            "XYplorer",
            "OneCommander",
            "Q-Dir",
            "FreeCommander",
            "FPilot",
            "xplorer2_64",
            "rustyfiles",
        ] {
            assert!(
                is_converter_drag_source(None, Some(proc_name), false),
                "expected file manager {proc_name} to match"
            );
        }

        for browser in [
            "chrome",
            "chrome.exe",
            "msedge",
            "msedge.exe",
            "firefox",
            "firefox.exe",
            "brave",
            "brave.exe",
            "opera",
            "vivaldi",
            "arc",
        ] {
            assert!(
                !is_converter_drag_source(Some("Chrome_WidgetWin_1"), Some(browser), false),
                "expected browser {browser} to be rejected when disabled"
            );
            assert!(
                is_converter_drag_source(Some("Chrome_WidgetWin_1"), Some(browser), true),
                "expected browser {browser} to match when enabled"
            );
        }

        assert!(!is_converter_drag_source(None, None, true));
        assert!(!is_converter_drag_source(None, Some("explorer"), true));
        assert!(!is_converter_drag_source(
            None,
            Some("explorer.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("#32770"),
            Some("explorer.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Notepad"),
            Some("notepad.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Chrome_WidgetWin_1"),
            Some("Code.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Shell_TrayWnd"),
            Some("explorer"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Shell_TrayWnd"),
            Some("explorer.exe"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("Shell_SecondaryTrayWnd"),
            Some("explorer"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("NotifyIconOverflowWindow"),
            Some("explorer"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("WorkerW"),
            Some("customapp"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("WorkerW"),
            Some("customapp.exe"),
            true
        ));
        assert!(!is_converter_drag_source(Some("WorkerW"), Some(""), true));
        assert!(!is_converter_drag_source(
            Some("CabinetWClass"),
            Some("customapp"),
            true
        ));
        assert!(!is_converter_drag_source(
            Some("SHELLDLL_DefView"),
            Some("customapp"),
            true
        ));
    }

    #[test]
    fn should_disarm_normal_drag_prevents_mid_drag_modifier_hijack() {
        for trigger in [
            ConverterTriggerKey::Ctrl,
            ConverterTriggerKey::Alt,
            ConverterTriggerKey::Shift,
        ] {
            // Below threshold: do not disarm yet
            assert!(!should_disarm_normal_drag(trigger, false, 15, 4));
            assert!(!should_disarm_normal_drag(trigger, false, -1, 4));
            // At/past threshold without modifier held: disarm normal OS drag
            assert!(should_disarm_normal_drag(trigger, false, 16, 4));
            assert!(should_disarm_normal_drag(trigger, false, 64, 4));
            // With modifier held: stay armed
            assert!(!should_disarm_normal_drag(trigger, true, 16, 4));
        }
        // RightDrag relies on mouse button rather than keyboard modifier
        assert!(!should_disarm_normal_drag(
            ConverterTriggerKey::RightDrag,
            false,
            100,
            4
        ));
        assert!(!should_disarm_normal_drag(
            ConverterTriggerKey::RightDrag,
            true,
            100,
            4
        ));
    }

    #[test]
    fn cancelled_converter_session_is_never_resurrected() {
        assert_eq!(
            evaluate_converter_show_session(0, 1, true, false, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert_eq!(
            evaluate_converter_show_session(1, 2, true, false, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert_eq!(
            evaluate_converter_show_session(1, 1, false, false, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert_eq!(
            evaluate_converter_show_session(1, 1, true, true, false),
            ConverterShowAction::CancelAndBail
        );
        assert_eq!(
            evaluate_converter_show_session(1, 1, true, false, true),
            ConverterShowAction::CancelAndBail
        );
        assert_eq!(
            evaluate_converter_show_session(1, 1, true, false, false),
            ConverterShowAction::Proceed
        );

        let s1 = prepare_converter_overlay_open();
        assert!(CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst), s1);

        // Simulate Esc / button release cancelling s1 before show_overlay_for_converter runs
        set_converter_overlay_open(false);
        assert_eq!(
            check_converter_show_session(s1, false, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert!(!CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst), s1);

        // Blocking on radial menu or splash clears CONVERTER_OVERLAY_OPEN for the current session
        let s2 = prepare_converter_overlay_open();
        assert!(CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(
            check_converter_show_session(s2, true, false),
            ConverterShowAction::CancelAndBail
        );
        assert!(!CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst), s2);

        let s3 = prepare_converter_overlay_open();
        assert_eq!(
            check_converter_show_session(s3, false, true),
            ConverterShowAction::CancelAndBail
        );
        assert!(!CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));

        // Older session check must never deactivate a newer active session
        let s4 = prepare_converter_overlay_open();
        assert_eq!(
            check_converter_show_session(s3, true, false),
            ConverterShowAction::BailAlreadyInactive
        );
        assert!(CONVERTER_OVERLAY_OPEN.load(Ordering::SeqCst));
        assert_eq!(CONVERTER_DRAG_SESSION_ID.load(Ordering::SeqCst), s4);
        set_converter_overlay_open(false);
    }

    #[test]
    fn converter_trigger_key_and_url_helpers_parse_cleanly() {
        assert_eq!(ConverterTriggerKey::parse("ctrl"), ConverterTriggerKey::Ctrl);
        assert_eq!(ConverterTriggerKey::parse("ALT"), ConverterTriggerKey::Alt);
        assert_eq!(ConverterTriggerKey::parse("Shift"), ConverterTriggerKey::Shift);
        assert_eq!(
            ConverterTriggerKey::parse("right-drag"),
            ConverterTriggerKey::RightDrag
        );
        assert_eq!(ConverterTriggerKey::parse("unknown"), ConverterTriggerKey::Ctrl);

        assert_eq!(
            parse_url_lines("https://example.com/a.png\r\nhttp://localhost:8080/f.pdf\nnot a url\nhttps://example.com/a.png"),
            vec![
                "https://example.com/a.png".to_string(),
                "http://localhost:8080/f.pdf".to_string(),
            ]
        );
        assert!(parse_url_lines("plain selected text").is_empty());
        assert!(is_supported_drag_url("file:///C:/Temp/photo.png"));
        assert!(!is_supported_drag_url("https://"));
    }

    #[test]
    fn converter_progress_rect_hit_tests_bounds() {
        assert!(!rect_contains_point(None, 50.0, 50.0));
        assert!(!rect_contains_point(Some((10.0, 20.0, 0.0, 40.0)), 10.0, 25.0));
        assert!(!rect_contains_point(Some((10.0, 20.0, 100.0, -5.0)), 20.0, 18.0));

        let rect = Some((100.0, 200.0, 276.0, 64.0));
        assert!(rect_contains_point(rect, 100.0, 200.0));
        assert!(rect_contains_point(rect, 376.0, 264.0));
        assert!(rect_contains_point(rect, 240.0, 232.0));
        assert!(!rect_contains_point(rect, 99.9, 232.0));
        assert!(!rect_contains_point(rect, 376.1, 232.0));
        assert!(!rect_contains_point(rect, 240.0, 199.9));
        assert!(!rect_contains_point(rect, 240.0, 264.1));
        assert!(!rect_contains_point(rect, f64::NAN, 232.0));

        converter_set_progress_rect(120.0, 340.0, 260.0, 60.0);
        assert!(has_converter_progress_rect());
        assert!(is_point_in_converter_progress_rect(150.0, 360.0));
        assert!(!is_point_in_converter_progress_rect(10.0, 10.0));

        converter_clear_progress_rect();
        assert!(!has_converter_progress_rect());
        assert!(!is_point_in_converter_progress_rect(150.0, 360.0));
    }
}
