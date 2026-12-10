use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};

use crate::services::{disable_dock_appbar, register_dock_appbar, sync_overlays};
use crate::state::*;
use crate::types::IntRect;
use crate::utils::*;
#[allow(unused_imports)]
use super::{apps::*, overlay::*, audio::*, system::*, integrations::*};

#[tauri::command]
pub async fn set_menu_open(open: bool, rect: Option<IntRect>) {
    MENU_IS_OPEN.store(open, Ordering::Relaxed);
    if let Ok(mut r) = MENU_RECT.lock() {
        *r = rect;
    }
}

#[tauri::command]
pub async fn set_dock_hovered(hovered: bool) {
    DOCK_IS_HOVERED.store(hovered, Ordering::Relaxed);
}

#[tauri::command]
pub async fn set_notch_hovered(window: tauri::WebviewWindow, app: AppHandle, hovered: bool) {
    let label = window.label().to_string();
    if let Ok(mut map) = crate::state::NOTCH_HOVERED_MAP.lock() {
        map.insert(label, hovered);
    }
    NOTCH_IS_HOVERED.store(hovered, Ordering::Relaxed);
    // Re-evaluate right away. During a native drag the webview never sees the
    // pointer leave, so waiting for the next mouse move can leave the notch
    // (and its edge-hover state) stuck expanded in peek/smart mode.
    crate::services::refresh_main_interaction(&app);
}

#[tauri::command]
pub async fn set_notch_visible(window: tauri::WebviewWindow, visible: bool) {
    let label = window.label().to_string();
    if let Ok(mut map) = crate::state::NOTCH_VISIBLE_MAP.lock() {
        map.insert(label, visible);
    }
    NOTCH_IS_VISIBLE.store(visible, Ordering::Relaxed);
}

#[tauri::command]
pub fn setup_shelf_drop(app: AppHandle) {
    let first = app.clone();
    let _ = app.run_on_main_thread(move || crate::shelf::setup(&first));
    // WebView2 can create or recreate its render child after first paint;
    // re-register once it has settled so the drop target tracks the live window.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(tokio::time::Duration::from_millis(1500)).await;
        let late = app.clone();
        let _ = app.run_on_main_thread(move || crate::shelf::setup(&late));
    });
}

/// Preview for a shelf item: a picture, the opening text, or neither (the
/// frontend then shows an icon for the file type). See shelf_preview.rs.
#[tauri::command]
pub async fn shelf_thumbnail(path: String) -> crate::shelf_preview::ShelfPreview {
    tauri::async_runtime::spawn_blocking(move || crate::shelf_preview::preview(&path))
        .await
        .unwrap_or(crate::shelf_preview::ShelfPreview {
            thumb: None,
            text: None,
            folder: false,
        })
}

/// Opens a shelf file in its default app. Uses the opener plugin's Rust API
/// directly: its JS `open_path` command additionally requires a path scope,
/// which an empty capability would deny for every file.
#[tauri::command]
pub async fn shelf_open(path: String) -> Result<(), String> {
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| e.to_string())
}

/// Drops shelf entries whose files no longer exist (moved, deleted, drive
/// unplugged). Called once at startup so the shelf does not accumulate dead
/// references across sessions.
#[tauri::command]
pub async fn shelf_prune(paths: Vec<String>) -> Vec<String> {
    paths
        .into_iter()
        .filter(|p| std::path::Path::new(p).exists())
        .collect()
}

/// Generic document icon used as the native drag preview for shelf items that
/// have no thumbnail. Returned as a PNG data URI.
#[tauri::command]
pub fn shelf_drag_icon() -> Option<String> {
    use base64::Engine;

    let page = image::Rgba([246, 246, 246, 255]);
    let fold = image::Rgba([198, 198, 198, 255]);
    let line = image::Rgba([152, 152, 152, 255]);
    let mut img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));

    for y in 6..58u32 {
        for x in 14..50u32 {
            let in_fold = x >= 38 && y <= 18 && (x - 38) + (y - 6) >= 12;
            img.put_pixel(x, y, if in_fold { fold } else { page });
        }
    }
    for (i, y) in [22u32, 30, 38, 46].into_iter().enumerate() {
        let end = if i == 3 { 36 } else { 42 };
        for x in 20..end {
            img.put_pixel(x, y, line);
        }
    }

    let mut png_bytes: Vec<u8> = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut png_bytes),
        image::ImageFormat::Png,
    )
    .ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{}", b64))
}

#[tauri::command]
pub async fn update_dock_rect(window: tauri::WebviewWindow, rect: IntRect) {
    let label = window.label().to_string();
    if let Ok(mut map) = crate::state::DOCK_RECTS.lock() {
        map.insert(label.clone(), rect);
    }
    if label == "dock" {
        if let Ok(mut r) = DOCK_RECT.lock() {
            *r = Some(rect);
        }
    }
}

#[tauri::command]
pub async fn update_notch_rect(window: tauri::WebviewWindow, rect: IntRect) {
    let label = window.label().to_string();
    if let Ok(mut map) = crate::state::NOTCH_RECTS.lock() {
        map.insert(label.clone(), rect);
    }
    if label == "main" {
        if let Ok(mut r) = NOTCH_RECT.lock() {
            *r = Some(rect);
        }
    }
}

#[tauri::command]
pub fn resize_settings_window(app: AppHandle, width: f64, height: f64) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.set_size(tauri::LogicalSize::new(width, height));
    }
}

#[tauri::command]
pub fn minimize_settings_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.minimize();
    }
}

#[tauri::command]
pub fn toggle_maximize_settings_window(app: AppHandle) -> bool {
    if let Some(win) = app.get_webview_window("settings") {
        if let Ok(is_max) = win.is_maximized() {
            if is_max {
                let _ = win.unmaximize();
                return false;
            } else {
                let _ = win.maximize();
                return true;
            }
        }
    }
    false
}

#[tauri::command]
pub async fn init_dock(app: AppHandle, mode: String) {
    // Backend guard: bail if dock is disabled in settings.
    // The frontend already checks this, but settings.json may have a stale
    // value if the write didn't complete before restart. Reading here too
    // makes the dock reliably stay hidden regardless of frontend timing.
    if !dock_enabled() {
        disable_dock(&app);
        return;
    }

    if let Some(dock_win) = app.get_webview_window("dock") {
        // 1. Always show first — idempotent, required before any positioning
        if dock_win.show().is_err() {
            return;
        }
        if let Ok(hwnd) = dock_win.hwnd() {
            re_assert_topmost(hwnd);
        }

        // 2. Register as appbar (fixed) or manually position (auto-hide)
        if mode == "fixed" {
            // register_dock_appbar calls show() internally too, and handles retries
            register_dock_appbar(dock_win.clone());
        } else {
            // Auto-hide mode: position at bottom of screen.
            // Retry until primary_monitor() is available (can fail on autostart before shell).
            let dock_clone = dock_win.clone();
            tauri::async_runtime::spawn(async move {
                for attempt in 0..20 {
                    if !dock_enabled() {
                        return;
                    }
                    // Wait for monitor and window dimensions to be available.
                    // Never use a hardcoded fallback — wrong values produce off-screen placement.
                    // Extract HWND as isize before any await (raw pointer is not Send).
                    let hwnd_val = dock_clone.hwnd().map(|h| h.0 as isize).unwrap_or(0);
                    let ph = dock_clone
                        .outer_size()
                        .map(|s| s.height as i32)
                        .unwrap_or(0);
                    let monitor_info = crate::utils::get_target_monitor(dock_clone.app_handle(), "zenith-dock-display").map(|m| {
                        let s = m.size();
                        let p = m.position();
                        (
                            tauri::PhysicalSize::new(s.width, s.height),
                            tauri::PhysicalPosition::new(p.x, p.y),
                            m.scale_factor(),
                        )
                    });

                    if hwnd_val != 0 {
                        if let Some((m_size, m_pos, m_scale)) = monitor_info {
                            if ph <= 10 {
                                // outer_size() not ready yet — retry next tick
                                if attempt < 19 {
                                    tokio::time::sleep(tokio::time::Duration::from_millis(200))
                                        .await;
                                }
                                continue;
                            }
                            let (final_x, final_y, final_w, final_h) =
                                crate::utils::dock_window_geometry(
                                    dock_clone.app_handle(),
                                    m_pos,
                                    m_size,
                                    m_scale,
                                );
                            let positioned = unsafe {
                                use windows::Win32::Foundation::HWND;
                                use windows::Win32::UI::WindowsAndMessaging::{
                                    GetWindowRect, SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE,
                                    SWP_NOZORDER,
                                };
                                let hwnd = HWND(hwnd_val as *mut _);
                                let moved = SetWindowPos(
                                    hwnd,
                                    None,
                                    final_x,
                                    final_y,
                                    final_w as i32,
                                    final_h as i32,
                                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                                )
                                .is_ok();
                                let mut rect = windows::Win32::Foundation::RECT::default();
                                moved
                                    && GetWindowRect(hwnd, &mut rect).is_ok()
                                    && rect.left == final_x
                                    && rect.top == final_y
                                    && rect.right - rect.left == final_w as i32
                                    && rect.bottom - rect.top == final_h as i32
                            };
                            if !positioned {
                                tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;
                                continue;
                            }
                            // Re-assert topmost after repositioning
                            if let Ok(hwnd) = dock_clone.hwnd() {
                                re_assert_topmost(hwnd);
                            }
                            // Ensure visible after positioning
                            if dock_enabled()
                                && dock_clone.show().is_ok()
                                && dock_clone.is_visible().unwrap_or(false)
                                && set_taskbar_visibility(false, false)
                            {
                                NATIVE_TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
                            }
                            break;
                        }
                    }
                    if attempt < 19 {
                        tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;
                    }
                }
            });
        }

        // Fixed mode completes the taskbar handoff in register_dock_appbar_inner;
        // auto-hide mode completes it after SetWindowPos and show both succeed.
        // Reset overlap state so the overlap thread re-syncs cleanly.
        CURRENT_DOCK_OVERLAP.store(0, Ordering::Relaxed);
        let _ = app.emit("dock-overlap", false);
        // Sync the adaptive-dock signal so the dock expands immediately if a
        // maximized window is already in the foreground when it's enabled.
        let _ = app.emit(
            "dock-maximized",
            CURRENT_FOREGROUND_MAXIMIZED.load(Ordering::Relaxed),
        );
    }
}

pub(super) fn disable_dock(app: &AppHandle) {
    // Clear this before showing the native taskbar: the WinEvent hook can run
    // during ShowWindow and would otherwise immediately hide it again.
    NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
    // Keep Zenith's dock available if Explorer has not made its taskbar visible.
    if !set_taskbar_visibility(true, true) {
        return;
    }
    if let Some(dock_win) = app.get_webview_window("dock") {
        disable_dock_appbar(dock_win);
    }
    for (label, win) in app.webview_windows() {
        if label.starts_with("dock-") {
            let _ = win.hide();
        }
    }
    DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    crate::services::reconcile_main_appbar(app);
}

#[tauri::command]
pub async fn toggle_dock(app: AppHandle, enable: bool) {
    if enable {
        // Load the saved dock mode; "smart" is the fresh-install default.
        let saved_mode = crate::utils::get_setting_str(&app, "zenith-dock-mode")
            .unwrap_or_else(|| "smart".to_string());
        init_dock(app, saved_mode).await;
    } else {
        disable_dock(&app);
    }
}

#[tauri::command]
pub async fn sync_appbar(app: AppHandle) {
    // Reconcile the notch AppBar against the configured mode so a stale
    // registration cannot survive DPI/power events (issue #109).
    crate::services::reconcile_main_appbar(&app);
    if dock_enabled() {
        if let Some(dock_win) = app.get_webview_window("dock") {
            if DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                register_dock_appbar(dock_win);
            } else if let Ok(hwnd) = dock_win.hwnd() {
                re_assert_topmost(hwnd);
            }
        }
    }
    sync_overlays(&app);
}

/// The notch webview reports that it has rendered and is visible. Only now may
/// fixed mode reserve the top strip (see `NOTCH_FRONTEND_READY`).
#[tauri::command]
pub async fn notch_frontend_ready(app: AppHandle) {
    if !NOTCH_FRONTEND_READY.swap(true, Ordering::SeqCst) {
        crate::diagnostics::record("notch_ready", "frontend reported ready");
    }
    crate::services::reconcile_main_appbar(&app);
}

#[tauri::command]
pub async fn change_dock_mode(app: AppHandle, mode: String) {
    // A disabled dock keeps the new mode in settings (init_dock applies it on
    // re-enable) but must not be shown or replace the native taskbar now.
    if !dock_enabled() {
        return;
    }
    if let Some(dock_win) = app.get_webview_window("dock") {
        if mode == "fixed" {
            let app_clone = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                crate::services::register_all_dock_appbars(&app_clone);
            });
        } else {
            let _ = dock_win.show();
            let app_clone = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                crate::services::unregister_all_dock_appbars(&app_clone);
            });

            // Retry primary_monitor() — can fail on autostart before shell initializes
            let dock_clone = dock_win.clone();
            tauri::async_runtime::spawn(async move {
                for attempt in 0..10 {
                    // Never fall back to a hardcoded pixel height.
                    // Extract HWND as isize before any await (raw pointer is not Send).
                    let hwnd_val = dock_clone.hwnd().map(|h| h.0 as isize).unwrap_or(0);
                    let ph = dock_clone
                        .outer_size()
                        .map(|s| s.height as i32)
                        .unwrap_or(0);
                    let monitor_info = crate::utils::get_target_monitor(dock_clone.app_handle(), "zenith-dock-display").map(|m| {
                        let s = m.size();
                        let p = m.position();
                        (
                            tauri::PhysicalSize::new(s.width, s.height),
                            tauri::PhysicalPosition::new(p.x, p.y),
                        )
                    });

                    if hwnd_val != 0 {
                        if let Some((m_size, m_pos)) = monitor_info {
                            if ph <= 10 {
                                if attempt < 9 {
                                    tokio::time::sleep(tokio::time::Duration::from_millis(300))
                                        .await;
                                }
                                continue;
                            }
                            let final_y = m_pos.y + m_size.height as i32 - ph;
                            let positioned = unsafe {
                                use windows::Win32::Foundation::HWND;
                                use windows::Win32::UI::WindowsAndMessaging::{
                                    GetWindowRect, SetWindowPos, SWP_FRAMECHANGED,
                                    SWP_NOACTIVATE, SWP_NOZORDER,
                                };
                                let hwnd = HWND(hwnd_val as *mut _);
                                let moved = SetWindowPos(
                                    hwnd,
                                    None,
                                    m_pos.x,
                                    final_y,
                                    m_size.width as i32,
                                    ph,
                                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                                )
                                .is_ok();
                                let mut rect = windows::Win32::Foundation::RECT::default();
                                moved
                                    && GetWindowRect(hwnd, &mut rect).is_ok()
                                    && rect.left == m_pos.x
                                    && rect.top == final_y
                                    && rect.right - rect.left == m_size.width as i32
                                    && rect.bottom - rect.top == ph
                            };
                            if !positioned {
                                tokio::time::sleep(tokio::time::Duration::from_millis(300))
                                    .await;
                                continue;
                            }
                            if let Ok(hwnd) = dock_clone.hwnd() {
                                re_assert_topmost(hwnd);
                            }
                            if dock_enabled()
                                && dock_clone.show().is_ok()
                                && dock_clone.is_visible().unwrap_or(false)
                                && set_taskbar_visibility(false, false)
                            {
                                NATIVE_TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
                            }
                            break;
                        }
                    }
                    if attempt < 9 {
                        tokio::time::sleep(tokio::time::Duration::from_millis(300)).await;
                    }
                }
            });
        }

        // Ensure always on top and native taskbar stays hidden
        if let Ok(hwnd) = dock_win.hwnd() {
            re_assert_topmost(hwnd);
        }
        // Sync the current overlap state immediately to the frontend
        let current = CURRENT_DOCK_OVERLAP.load(Ordering::Relaxed);
        if current != -1 {
            let _ = app.emit("dock-overlap", current == 1);
        }
        let _ = app.emit(
            "dock-maximized",
            CURRENT_FOREGROUND_MAXIMIZED.load(Ordering::Relaxed),
        );

        // Double sync after a short delay to catch any layout changes
        if mode == "fixed" {
            let dock_clone = dock_win.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
                if crate::utils::get_setting_str(dock_clone.app_handle(), "zenith-dock-mode")
                    .as_deref()
                    == Some("fixed")
                    && DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed)
                {
                    register_dock_appbar(dock_clone);
                }
            });
        }
    }
}

#[tauri::command]
pub async fn change_notch_mode(app: AppHandle, mode: String) {
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.show();
        if mode == "fixed" {
            crate::services::apply_main_appbar_mode(&app, true);
        } else {
            // Locked helper so a concurrent display/power event cannot
            // interleave between the mode decision and the AppBar call.
            crate::services::apply_main_appbar_mode(&app, false);

            let main_clone = main_win.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
                if !MAIN_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                    if let Ok(hwnd) = main_clone.hwnd() {
                        re_assert_topmost(hwnd);
                    }
                }
            });
        }
        // Reposition window to span the target monitor so CSS justify-content:center works
        if let Some(monitor) = crate::utils::get_target_monitor(&app, "zenith-notch-display") {
            let m_pos = monitor.position();
            let m_size = monitor.size();
            let scale = monitor.scale_factor();
            let zenith_scale = crate::utils::notch_scale_for(crate::utils::get_zenith_scale(&app), &monitor);
            let target_height = (420.0 * zenith_scale * scale) as u32;
            let _ = main_win.set_position(tauri::PhysicalPosition::new(m_pos.x, m_pos.y));
            let _ = main_win.set_size(tauri::PhysicalSize::new(m_size.width, target_height));
        }

        let current = CURRENT_NOTCH_OVERLAP.load(Ordering::Relaxed);
        if current != -1 {
            let _ = app.emit("notch-overlap", current == 1);
        }
    }
}

pub(super) fn get_monitor_model_name(adapter_device_name: &str) -> Option<String> {
    use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW};
    use windows::core::HSTRING;
    unsafe {
        let adapter = HSTRING::from(adapter_device_name);
        let mut monitor_dev = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if EnumDisplayDevicesW(
            windows::core::PCWSTR(adapter.as_ptr()),
            0,
            &mut monitor_dev,
            0,
        )
        .as_bool()
        {
            let name = String::from_utf16_lossy(&monitor_dev.DeviceString);
            let clean = name.trim_matches('\0').trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

#[tauri::command]
pub fn get_available_displays(app: AppHandle) -> Vec<crate::types::DisplayInfo> {
    let mut displays = Vec::new();
    if let Ok(monitors) = app.available_monitors() {
        let primary_name = app.primary_monitor().ok().flatten().and_then(|m| m.name().map(|s| s.to_string()));
        for (idx, m) in monitors.into_iter().enumerate() {
            let id = m.name().map(|s| s.to_string()).unwrap_or_else(|| format!("display-{}", idx + 1));
            let is_primary = primary_name.as_ref().map(|pn| pn == &id).unwrap_or(idx == 0);
            let display_num = idx + 1;
            let model_opt = get_monitor_model_name(&id);
            let friendly_name = match model_opt {
                Some(ref model) if model != "Generic PnP Monitor" => {
                    if is_primary {
                        format!("{} (Display {}) [Primary] - {}x{}", model, display_num, m.size().width, m.size().height)
                    } else {
                        format!("{} (Display {}) - {}x{}", model, display_num, m.size().width, m.size().height)
                    }
                }
                _ => {
                    if is_primary {
                        format!("Display {} (Primary) - {}x{}", display_num, m.size().width, m.size().height)
                    } else {
                        format!("Display {} - {}x{}", display_num, m.size().width, m.size().height)
                    }
                }
            };

            displays.push(crate::types::DisplayInfo {
                id,
                name: friendly_name,
                is_primary,
                width: m.size().width,
                height: m.size().height,
                x: m.position().x,
                y: m.position().y,
                scale_factor: m.scale_factor(),
            });
        }
    }
    displays
}

pub(super) fn position_notch_window(win: &tauri::WebviewWindow, monitor: &tauri::Monitor, zenith_scale: f64) {
    let m_pos = monitor.position();
    let m_size = monitor.size();
    let scale = monitor.scale_factor();
    let notch_scale = crate::utils::notch_scale_for(zenith_scale, monitor);
    let target_height = (420.0 * notch_scale * scale) as u32;
    let _ = win.set_position(tauri::PhysicalPosition::new(m_pos.x, m_pos.y));
    let _ = win.set_size(tauri::PhysicalSize::new(m_size.width, target_height));
    let _ = win.show();
    if let Ok(hwnd) = win.hwnd() {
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
                target_height as i32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        crate::utils::re_assert_topmost(hwnd);
    }
}

pub(super) fn clear_window_region(hwnd: windows::Win32::Foundation::HWND) {
    unsafe {
        use windows::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
        let rgn = CreateRectRgn(0, 0, 0, 0);
        let _ = SetWindowRgn(hwnd, Some(rgn), false);
    }
}

fn ensure_secondary_display_window(app: &AppHandle, label: &str) -> Option<tauri::WebviewWindow> {
    if let Some(win) = app.get_webview_window(label) {
        return Some(win);
    }
    let is_notch = label.starts_with("main-");
    let url = if is_notch { "index.html" } else { "dock.html" };
    let (w, h) = if is_notch { (1920.0, 420.0) } else { (1920.0, 600.0) };
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        label,
        tauri::WebviewUrl::App(url.into()),
    )
    .title(label)
    .inner_size(w, h)
    .decorations(false)
    .transparent(true)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .closable(false)
    .always_on_top(true)
    .visible_on_all_workspaces(true)
    .focused(false)
    .skip_taskbar(true)
    .shadow(false)
    .visible(false);

    let win = builder.build().ok()?;

    if let Ok(hwnd) = win.hwnd() {
        crate::utils::make_frameless_transparent(hwnd);
        crate::utils::re_assert_topmost(hwnd);
        crate::utils::set_click_through(hwnd, true);
        if is_notch {
            if let Ok(mut lock) = crate::state::NOTCH_HWNDS.lock() {
                lock.push((label.to_string(), hwnd.0 as isize));
            }
        } else if let Ok(mut lock) = crate::state::DOCK_HWNDS.lock() {
            lock.push((label.to_string(), hwnd.0 as isize));
        }
    }
    Some(win)
}

pub fn reposition_displays(app: AppHandle) {
    let monitors = match app.available_monitors() {
        Ok(m) => m,
        Err(_) => return,
    };
    if monitors.is_empty() {
        return;
    }

    let notch_mode = crate::utils::get_setting_str(&app, "zenith-notch-display").unwrap_or_else(|| "all".to_string());
    let dock_mode = crate::utils::get_setting_str(&app, "zenith-dock-display").unwrap_or_else(|| "all".to_string());
    let zenith_scale = crate::utils::get_zenith_scale(&app);

    // --- Reposition Notch Windows ---
    if notch_mode == "all" && monitors.len() > 1 {
        for (idx, m) in monitors.iter().enumerate() {
            let win_label = if idx == 0 { "main".to_string() } else { format!("main-{}", idx + 1) };
            let win_opt = if idx == 0 {
                app.get_webview_window(&win_label)
            } else {
                ensure_secondary_display_window(&app, &win_label)
            };
            if let Some(win) = win_opt {
                position_notch_window(&win, m, zenith_scale);
            }
        }
        for idx in monitors.len()..5 {
            let win_label = format!("main-{}", idx + 1);
            if let Some(win) = app.get_webview_window(&win_label) {
                let _ = win.hide();
            }
        }
    } else {
        if let Some(monitor) = crate::utils::get_target_monitor(&app, "zenith-notch-display") {
            if let Some(main_win) = app.get_webview_window("main") {
                position_notch_window(&main_win, &monitor, zenith_scale);
            }
        }
        for (label, win) in app.webview_windows() {
            if label.starts_with("main-") {
                let _ = win.hide();
            }
        }
    }

    // --- Reposition Dock Windows ---
    if !crate::utils::dock_enabled() {
        for (label, win) in app.webview_windows() {
            if label == "dock" || label.starts_with("dock-") {
                let _ = win.hide();
            }
        }
        return;
    }

    let dock_is_fixed =
        crate::utils::get_setting_str(&app, "zenith-dock-mode").as_deref() == Some("fixed");

    if dock_mode == "all" && monitors.len() > 1 {
        for (idx, m) in monitors.iter().enumerate() {
            let win_label = if idx == 0 { "dock".to_string() } else { format!("dock-{}", idx + 1) };
            let win_opt = if idx == 0 {
                app.get_webview_window(&win_label)
            } else {
                ensure_secondary_display_window(&app, &win_label)
            };
            if let Some(win) = win_opt {
                let (final_x, final_y, final_w, final_h) = crate::utils::dock_window_geometry(
                    &app,
                    *m.position(),
                    *m.size(),
                    m.scale_factor(),
                );
                let _ = win.set_position(tauri::PhysicalPosition::new(final_x, final_y));
                let _ = win.set_size(tauri::PhysicalSize::new(final_w, final_h));
                let _ = win.show();
                if let Ok(hwnd) = win.hwnd() {
                    crate::utils::re_assert_topmost(hwnd);
                }
                if dock_is_fixed {
                    crate::services::register_dock_appbar_on_monitor(win, m.clone());
                }
            }
        }
        for idx in monitors.len()..5 {
            let win_label = format!("dock-{}", idx + 1);
            if let Some(win) = app.get_webview_window(&win_label) {
                if let Ok(hwnd) = win.hwnd() {
                    crate::services::unregister_dock_appbar_window(hwnd);
                }
                let _ = win.hide();
            }
        }
    } else {
        if let Some(monitor) = crate::utils::get_target_monitor(&app, "zenith-dock-display") {
            if let Some(dock_win) = app.get_webview_window("dock") {
                let (final_x, final_y, final_w, final_h) = crate::utils::dock_window_geometry(
                    &app,
                    *monitor.position(),
                    *monitor.size(),
                    monitor.scale_factor(),
                );
                let _ = dock_win.set_position(tauri::PhysicalPosition::new(final_x, final_y));
                let _ = dock_win.set_size(tauri::PhysicalSize::new(final_w, final_h));
                let _ = dock_win.show();
                if let Ok(hwnd) = dock_win.hwnd() {
                    crate::utils::re_assert_topmost(hwnd);
                }
                if dock_is_fixed {
                    crate::services::register_dock_appbar_on_monitor(dock_win, monitor);
                }
            }
        }
        for (label, win) in app.webview_windows() {
            if label.starts_with("dock-") {
                if let Ok(hwnd) = win.hwnd() {
                    crate::services::unregister_dock_appbar_window(hwnd);
                }
                let _ = win.hide();
            }
        }
    }
}

pub(super) fn get_uwp_launch_cmd(exe_path: &str) -> Option<String> {
    // A packaged app can only be started through its AppUserModelID, and the
    // application part after `!` is whatever the package declares ("Claude",
    // not always "App"). Look the real one up; guess `!App` only if that fails.
    if let Some(family) = package_family_from_windows_apps_path(exe_path) {
        let _com = crate::utils::ComGuard::new_mta();
        if let Some(aumid) = find_aumid_by_family(&family) {
            return Some(format!("shell:AppsFolder\\{aumid}"));
        }
    }

    let path = std::path::Path::new(exe_path);
    let mut is_windows_apps = false;
    let mut package_folder = String::new();

    for component in path.components() {
        if let std::path::Component::Normal(s) = component {
            let s_str = s.to_string_lossy();
            if is_windows_apps {
                package_folder = s_str.to_string();
                break;
            }
            if s_str.eq_ignore_ascii_case("WindowsApps") {
                is_windows_apps = true;
            }
        }
    }

    if !package_folder.is_empty() {
        // package_folder format: PackageName_Version_Architecture__PublisherId
        // We want: PackageName_PublisherId!App
        if let Some(publisher_idx) = package_folder.rfind("__") {
            let publisher_id = &package_folder[publisher_idx + 2..];
            if let Some(first_underscore) = package_folder.find('_') {
                let package_name = &package_folder[..first_underscore];
                return Some(format!(
                    "shell:AppsFolder\\{}_{}!App",
                    package_name, publisher_id
                ));
            }
        }
    }
    None
}

/// Duplicate-event guard. Kept well below the double-click interval so a
/// double-click still toggles twice.
pub(super) const START_TOGGLE_DEBOUNCE_MS: i64 = 80;
/// Hold time for the Windows key so the shell registers a deliberate tap.
/// A zero-length tap is dropped by the shell and never opens Start.
pub(super) const START_WIN_KEY_HOLD_MS: u64 = 40;

pub(super) fn send_key_tap(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY, hold_ms: u64) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, KEYBDINPUT, KEYEVENTF_KEYUP,
    };
    let down = [INPUT {
        r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: Default::default(),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }];
    let up = [INPUT {
        r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }];
    unsafe {
        SendInput(&down, std::mem::size_of::<INPUT>() as i32);
        if hold_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(hold_ms));
        }
        SendInput(&up, std::mem::size_of::<INPUT>() as i32);
    }
}

/// True while the native Start menu owns the foreground window.
/// Depending on the Windows build it is hosted by StartMenuExperienceHost
/// (older) or SearchHost (Windows 11 24H2+), so match both. The dock is
/// WS_EX_NOACTIVATE, so clicking it never steals focus from an open menu.
pub fn is_start_menu_open() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 260];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(process);
            if ok.is_ok() {
                let path = String::from_utf16_lossy(&buf[..len as usize]);
                let file = path.rsplit('\\').next().unwrap_or("").to_lowercase();
                return file == "startmenuexperiencehost.exe" || file == "searchhost.exe";
            }
        }
        false
    }
}

/// Toggle the native Start menu. Checks whether the menu currently owns the
/// foreground window instead of blindly tapping Win: rapid Win taps are ignored
/// by the shell while the menu animates, which made a second click replay the
/// open animation. When the menu is open it is dismissed with Escape, which is
/// deterministic. The tiny debounce only coalesces duplicate events; it must
/// stay well below the double-click interval so a double-click still closes.
///
/// Start also closes itself on the press of a click outside it, the Start
/// button included, so by the time the click arrives the menu is often gone.
/// The mouse hook records whether Start was open at this click's press: if it
/// was, the press closed it and the click leaves it closed, however long the
/// button was held.
pub(super) fn toggle_start_menu(app: &AppHandle) {
    let now = get_now_ms();
    if now - LAST_START_TOGGLE_MS.load(Ordering::Relaxed) < START_TOGGLE_DEBOUNCE_MS {
        return;
    }
    LAST_START_TOGGLE_MS.store(now, Ordering::Relaxed);
    // Taken here, so a press is only ever used by the click it started.
    let open_at_press = START_OPEN_AT_PRESS.swap(false, Ordering::Relaxed);

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LWIN};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
            SetForegroundWindow, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
        };

        let was_open = is_start_menu_open();

        // Focus the dock window on the monitor where the cursor currently is,
        // so Windows 11 opens the Start menu directly on that display.
        // Dock windows carry WS_EX_NOACTIVATE, so temporarily clear it and attach
        // thread input so SetForegroundWindow succeeds from a worker thread.
        let mut target_hwnd: Option<(windows::Win32::Foundation::HWND, usize)> = None;
        let mut pt = windows::Win32::Foundation::POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_ok() {
            let cursor_mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
            for (_, win) in app_handle.webview_windows() {
                if win.label() == "dock" || win.label().starts_with("dock-") {
                    if let Ok(hwnd) = win.hwnd() {
                        let win_mon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                        if win_mon == cursor_mon {
                            unsafe {
                                let orig_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
                                let fg = GetForegroundWindow();
                                let cur_tid = GetCurrentThreadId();
                                let fg_tid = if !fg.0.is_null() {
                                    GetWindowThreadProcessId(fg, None)
                                } else {
                                    0
                                };
                                let attached = fg_tid != 0 && fg_tid != cur_tid
                                    && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
                                let _ = SetWindowLongPtrW(
                                    hwnd,
                                    GWL_EXSTYLE,
                                    (orig_ex & !(WS_EX_NOACTIVATE.0 as usize)) as isize,
                                );
                                let _ = SetForegroundWindow(hwnd);
                                if attached {
                                    let _ = AttachThreadInput(cur_tid, fg_tid, false);
                                }
                                target_hwnd = Some((hwnd, orig_ex));
                            }
                            std::thread::sleep(std::time::Duration::from_millis(20));
                            break;
                        }
                    }
                }
            }
        }

        if was_open {
            send_key_tap(VK_ESCAPE, 0);
        } else if !open_at_press {
            send_key_tap(VK_LWIN, START_WIN_KEY_HOLD_MS);
        }

        if let Some((hwnd, orig_ex)) = target_hwnd {
            std::thread::sleep(std::time::Duration::from_millis(20));
            unsafe {
                let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, orig_ex as isize);
            }
            re_assert_topmost(hwnd);
        }
    });
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct ActiveWindowInfo {
    pub hwnd: isize,
    pub app_name: String,
    pub title: String,
    pub is_topmost: bool,
}

fn format_app_display_name(exe_path: &str, title: &str) -> String {
    let file = exe_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim();
    let stem = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))
        .unwrap_or(file)
        .trim();
    if stem.is_empty() {
        return title.trim().to_string();
    }
    if stem.chars().all(|c| !c.is_uppercase()) {
        let mut chars = stem.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_uppercase(), chars.as_str());
        }
    }
    stem.to_string()
}

fn compute_snap_rect(
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    side: &str,
) -> (i32, i32, i32, i32) {
    let total_w = (work_right - work_left).max(1);
    let total_h = (work_bottom - work_top).max(1);
    let half_w = (total_w / 2).max(1);
    if side == "right" {
        (work_left + half_w, work_top, total_w - half_w, total_h)
    } else {
        (work_left, work_top, half_w, total_h)
    }
}

#[tauri::command]
pub fn get_active_window_info() -> Option<ActiveWindowInfo> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId,
        GWL_EXSTYLE, WS_EX_TOPMOST,
    };

    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return None;
        }

        let mut title_buf = [0u16; 256];
        let title_len = GetWindowTextW(fg, &mut title_buf);
        let title = if title_len > 0 {
            String::from_utf16_lossy(&title_buf[..title_len as usize])
        } else {
            String::new()
        };

        let mut exe_path = String::new();
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 260];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
            {
                exe_path = String::from_utf16_lossy(&buf[..len as usize]);
            }
            let _ = CloseHandle(process);
        }

        let app_name = format_app_display_name(&exe_path, &title);
        if app_name.is_empty() {
            return None;
        }
        let ex_style = GetWindowLongW(fg, GWL_EXSTYLE) as u32;
        let is_topmost = (ex_style & WS_EX_TOPMOST.0) != 0;

        Some(ActiveWindowInfo {
            hwnd: fg.0 as isize,
            app_name,
            title,
            is_topmost,
        })
    }
}

#[tauri::command]
pub fn toggle_window_topmost(hwnd: isize) -> Result<bool, String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, IsWindow, SetWindowPos, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_TOPMOST,
    };

    if hwnd == 0 {
        return Err("Invalid window handle".into());
    }
    let handle = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return Err("Window no longer exists".into());
        }
        let ex_style = GetWindowLongW(handle, GWL_EXSTYLE) as u32;
        let is_topmost = (ex_style & WS_EX_TOPMOST.0) != 0;
        let next_topmost = !is_topmost;
        let insert_after = if next_topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        SetWindowPos(
            handle,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
        .map_err(|e| e.to_string())?;
        Ok(next_topmost)
    }
}

#[tauri::command]
pub fn snap_active_window(hwnd: isize, side: String) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindow, IsZoomed, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE,
    };

    if hwnd == 0 {
        return Err("Invalid window handle".into());
    }
    let handle = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return Err("Window no longer exists".into());
        }
        if IsZoomed(handle).as_bool() {
            let _ = ShowWindow(handle, SW_RESTORE);
        }
        let monitor = MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return Err("Failed to query monitor work area".into());
        }
        let (x, y, w, h) = compute_snap_rect(
            info.rcWork.left,
            info.rcWork.top,
            info.rcWork.right,
            info.rcWork.bottom,
            &side,
        );
        SetWindowPos(handle, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)
            .map_err(|e| e.to_string())
    }
}

fn compute_next_monitor_rect(
    win_rect: (i32, i32, i32, i32),
    src_work: (i32, i32, i32, i32),
    dst_work: (i32, i32, i32, i32),
) -> (i32, i32, i32, i32) {
    let win_w = (win_rect.2 - win_rect.0).max(200);
    let win_h = (win_rect.3 - win_rect.1).max(150);
    let dst_w = (dst_work.2 - dst_work.0).max(200);
    let dst_h = (dst_work.3 - dst_work.1).max(150);
    let w = win_w.min(dst_w);
    let h = win_h.min(dst_h);
    let rel_x = win_rect.0 - src_work.0;
    let rel_y = win_rect.1 - src_work.1;
    let x = (dst_work.0 + rel_x).clamp(dst_work.0, (dst_work.2 - w).max(dst_work.0));
    let y = (dst_work.1 + rel_y).clamp(dst_work.1, (dst_work.3 - h).max(dst_work.1));
    (x, y, w, h)
}

#[tauri::command]
pub fn move_window_to_next_display(hwnd: isize) -> Result<(), String> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, IsWindow, IsZoomed, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER,
        SW_MAXIMIZE, SW_RESTORE,
    };

    unsafe extern "system" fn enum_mon_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = &mut *(data.0 as *mut Vec<HMONITOR>);
        list.push(hmon);
        BOOL(1)
    }

    if hwnd == 0 {
        return Err("Invalid window handle".into());
    }
    let handle = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return Err("Window no longer exists".into());
        }
        let mut monitors: Vec<HMONITOR> = Vec::new();
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_mon_cb),
            LPARAM(&mut monitors as *mut Vec<HMONITOR> as isize),
        );
        if monitors.len() <= 1 {
            return Ok(());
        }
        let current = MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST);
        let idx = monitors.iter().position(|&m| m == current).unwrap_or(0);
        let next_mon = monitors[(idx + 1) % monitors.len()];

        let mut src_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut dst_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(current, &mut src_info).as_bool()
            || !GetMonitorInfoW(next_mon, &mut dst_info).as_bool()
        {
            return Err("Failed to query monitor info".into());
        }

        let was_zoomed = IsZoomed(handle).as_bool();
        if was_zoomed {
            let _ = ShowWindow(handle, SW_RESTORE);
        }
        let mut wr = RECT::default();
        if GetWindowRect(handle, &mut wr).is_err() {
            return Err("Failed to read window rect".into());
        }
        let (x, y, w, h) = compute_next_monitor_rect(
            (wr.left, wr.top, wr.right, wr.bottom),
            (
                src_info.rcWork.left,
                src_info.rcWork.top,
                src_info.rcWork.right,
                src_info.rcWork.bottom,
            ),
            (
                dst_info.rcWork.left,
                dst_info.rcWork.top,
                dst_info.rcWork.right,
                dst_info.rcWork.bottom,
            ),
        );
        SetWindowPos(handle, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)
            .map_err(|e| e.to_string())?;
        if was_zoomed {
            let _ = ShowWindow(handle, SW_MAXIMIZE);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_next_monitor_rect, compute_snap_rect, format_app_display_name};

    #[test]
    fn formats_app_display_name_from_exe_or_title() {
        assert_eq!(
            format_app_display_name("C:\\Program Files\\Google\\Chrome\\chrome.exe", "Tab"),
            "Chrome"
        );
        assert_eq!(
            format_app_display_name("C:\\Tools\\Zenith.EXE", "Zenith"),
            "Zenith"
        );
        assert_eq!(format_app_display_name("", "  Notepad  "), "Notepad");
    }

    #[test]
    fn computes_left_and_right_snap_rects() {
        assert_eq!(compute_snap_rect(0, 36, 1920, 1040, "left"), (0, 36, 960, 1004));
        assert_eq!(
            compute_snap_rect(0, 36, 1920, 1040, "right"),
            (960, 36, 960, 1004)
        );
    }

    #[test]
    fn computes_next_monitor_rect_clamped_to_dst() {
        assert_eq!(
            compute_next_monitor_rect((100, 100, 900, 700), (0, 0, 1920, 1040), (1920, 0, 3840, 1040)),
            (2020, 100, 800, 600)
        );
    }
}

