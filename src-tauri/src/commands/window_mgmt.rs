use std::collections::HashMap;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};
use windows::Win32::Foundation::HWND;

use super::{
    launch_path, open_app, open_bluetooth_settings, open_ms_settings_uri,
    open_notification_center, open_sound_settings, open_system_action, open_system_tray,
    sync_language_from_cache, SystemAction,
};
use crate::services::{
    disable_dock_appbar, register_dock_appbar, sync_overlays, unregister_appbar_native,
};
use crate::state::*;
use crate::types::IntRect;
use crate::utils::*;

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
pub async fn update_dock_rect(rect: IntRect) {
    if let Ok(mut r) = DOCK_RECT.lock() {
        *r = Some(rect);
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
            let dock_for_appbar = dock_win.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                register_dock_appbar(dock_for_appbar);
            })
            .await;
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
                    let monitor_info = dock_clone.primary_monitor().ok().flatten().map(|m| {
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
                                // outer_size() not ready yet — retry next tick
                                if attempt < 19 {
                                    tokio::time::sleep(tokio::time::Duration::from_millis(200))
                                        .await;
                                }
                                continue;
                            }
                            let final_y = m_pos.y + m_size.height as i32 - ph;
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

fn disable_dock(app: &AppHandle) {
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
        let app_clone = app.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || disable_dock(&app_clone)).await;
    }
}

#[tauri::command]
pub async fn sync_appbar(app: AppHandle) {
    let app_clone = app.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        // Reconcile the notch AppBar against the configured mode so a stale
        // registration cannot survive DPI/power events (issue #109).
        crate::services::reconcile_main_appbar(&app_clone);
        if let Some(dock_win) = app_clone.get_webview_window("dock") {
            // Skip dock re-registration if dock is disabled in settings.
            if dock_enabled() && DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                register_dock_appbar(dock_win);
            } else if let Ok(hwnd) = dock_win.hwnd() {
                re_assert_topmost(hwnd);
            }
        }
        sync_overlays(&app_clone);
    })
    .await;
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
            let dock_for_appbar = dock_win.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                register_dock_appbar(dock_for_appbar);
            })
            .await;
        } else {
            let _ = dock_win.show();
            if let Ok(hwnd) = dock_win.hwnd() {
                let hwnd_val = hwnd.0 as isize;
                tauri::async_runtime::spawn_blocking(move || {
                    unregister_appbar_native(HWND(hwnd_val as *mut _));
                });
                DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);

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
                        let monitor_info = dock_clone.primary_monitor().ok().flatten().map(|m| {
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
        let dock_clone = dock_win.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
            if DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                let _ = tauri::async_runtime::spawn_blocking(move || {
                    register_dock_appbar(dock_clone);
                })
                .await;
            }
        });
    }
}

#[tauri::command]
pub async fn change_notch_mode(app: AppHandle, mode: String) {
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.show();
        if mode == "fixed" {
            let app_clone = app.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                crate::services::apply_main_appbar_mode(&app_clone, true);
            })
            .await;
        } else {
            // Locked helper so a concurrent display/power event cannot
            // interleave between the mode decision and the AppBar call.
            let app_clone = app.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                crate::services::apply_main_appbar_mode(&app_clone, false);
            })
            .await;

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
            let zenith_scale =
                crate::utils::notch_scale_for(crate::utils::get_zenith_scale(&app), &monitor);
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

fn get_monitor_model_name(adapter_device_name: &str) -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW};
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
        let primary_name = app
            .primary_monitor()
            .ok()
            .flatten()
            .and_then(|m| m.name().map(|s| s.to_string()));
        for (idx, m) in monitors.into_iter().enumerate() {
            let id = m
                .name()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("display-{}", idx + 1));
            let is_primary = primary_name
                .as_ref()
                .map(|pn| pn == &id)
                .unwrap_or(idx == 0);
            let display_num = idx + 1;
            let model_opt = get_monitor_model_name(&id);
            let friendly_name = match model_opt {
                Some(ref model) if model != "Generic PnP Monitor" => {
                    if is_primary {
                        format!(
                            "{} (Display {}) [Primary] - {}x{}",
                            model,
                            display_num,
                            m.size().width,
                            m.size().height
                        )
                    } else {
                        format!(
                            "{} (Display {}) - {}x{}",
                            model,
                            display_num,
                            m.size().width,
                            m.size().height
                        )
                    }
                }
                _ => {
                    if is_primary {
                        format!(
                            "Display {} (Primary) - {}x{}",
                            display_num,
                            m.size().width,
                            m.size().height
                        )
                    } else {
                        format!(
                            "Display {} - {}x{}",
                            display_num,
                            m.size().width,
                            m.size().height
                        )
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

fn position_notch_window(win: &tauri::WebviewWindow, monitor: &tauri::Monitor, zenith_scale: f64) {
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

fn clear_window_region(hwnd: windows::Win32::Foundation::HWND) {
    unsafe {
        use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn};
        let rgn = CreateRectRgn(0, 0, 0, 0);
        if SetWindowRgn(hwnd, Some(rgn), false) == 0 {
            let _ = DeleteObject(rgn.into());
        }
    }
}

pub fn reposition_displays(app: AppHandle) {
    let monitors = match app.available_monitors() {
        Ok(m) => m,
        Err(_) => return,
    };
    if monitors.is_empty() {
        return;
    }

    let notch_mode = crate::utils::get_setting_str(&app, "zenith-notch-display")
        .unwrap_or_else(|| "all".to_string());
    let dock_mode = crate::utils::get_setting_str(&app, "zenith-dock-display")
        .unwrap_or_else(|| "all".to_string());
    let zenith_scale = crate::utils::get_zenith_scale(&app);

    // --- Reposition Notch Windows ---
    if notch_mode == "all" && monitors.len() > 1 {
        for (idx, m) in monitors.iter().enumerate() {
            let win_label = if idx == 0 {
                "main".to_string()
            } else {
                format!("main-{}", idx + 1)
            };
            if let Some(win) = app.get_webview_window(&win_label) {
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
    if dock_mode == "all" && monitors.len() > 1 {
        for (idx, m) in monitors.iter().enumerate() {
            let win_label = if idx == 0 {
                "dock".to_string()
            } else {
                format!("dock-{}", idx + 1)
            };
            if let Some(win) = app.get_webview_window(&win_label) {
                let m_pos = m.position();
                let m_size = m.size();
                let scale = m.scale_factor();
                let ph = (600.0 * scale) as u32;
                let final_y = m_pos.y + m_size.height as i32 - ph as i32;
                let _ = win.set_position(tauri::PhysicalPosition::new(m_pos.x, final_y));
                let _ = win.set_size(tauri::PhysicalSize::new(m_size.width, ph));
                let _ = win.show();
                if let Ok(hwnd) = win.hwnd() {
                    crate::utils::re_assert_topmost(hwnd);
                }
            }
        }
        for idx in monitors.len()..5 {
            let win_label = format!("dock-{}", idx + 1);
            if let Some(win) = app.get_webview_window(&win_label) {
                let _ = win.hide();
            }
        }
    } else {
        if let Some(monitor) = crate::utils::get_target_monitor(&app, "zenith-dock-display") {
            if let Some(dock_win) = app.get_webview_window("dock") {
                let m_pos = monitor.position();
                let m_size = monitor.size();
                let scale = monitor.scale_factor();
                let ph = (600.0 * scale) as u32;
                let final_y = m_pos.y + m_size.height as i32 - ph as i32;
                let _ = dock_win.set_position(tauri::PhysicalPosition::new(m_pos.x, final_y));
                let _ = dock_win.set_size(tauri::PhysicalSize::new(m_size.width, ph));
                let _ = dock_win.show();
                if let Ok(hwnd) = dock_win.hwnd() {
                    crate::utils::re_assert_topmost(hwnd);
                }
            }
        }
        for (label, win) in app.webview_windows() {
            if label.starts_with("dock-") {
                let _ = win.hide();
            }
        }
    }
}

/// Where to put a window whose restore rectangle is on no screen, in screen
/// coordinates: centered in `work`, at its own size if that is at least a
/// third of the work area each way (shrunk to fit), otherwise at two thirds
/// of the work area. An off-screen restore rectangle usually carries a broken
/// size too, such as an app's minimum size.
fn on_screen_restore_rect(
    normal: windows::Win32::Foundation::RECT,
    work: windows::Win32::Foundation::RECT,
) -> windows::Win32::Foundation::RECT {
    let work_w = work.right - work.left;
    let work_h = work.bottom - work.top;
    let fit = |size: i32, available: i32| {
        if size >= available / 3 {
            size.min(available)
        } else {
            available * 2 / 3
        }
    };
    let w = fit(normal.right - normal.left, work_w);
    let h = fit(normal.bottom - normal.top, work_h);
    let left = work.left + (work_w - w) / 2;
    let top = work.top + (work_h - h) / 2;
    windows::Win32::Foundation::RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

/// Before the dock restores a minimized window: if the position Windows will
/// restore it to lies on no monitor, move that position onto the monitor
/// under the cursor (the dock's), so the window doesn't come back off-screen.
/// Apps can leave the off-screen spot Windows parks minimized windows at
/// (-32000, -32000) as their restore position, and the taskbar would restore
/// them there too.
unsafe fn bring_restore_position_on_screen(hwnd: HWND) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowLongW, GetWindowPlacement, SetWindowPlacement, GWL_EXSTYLE,
        WINDOWPLACEMENT, WS_EX_TOOLWINDOW,
    };

    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if GetWindowPlacement(hwnd, &mut placement).is_err() {
        return;
    }

    let monitor_info = |monitor| {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some(info)
    };
    // The restore rectangle is in workspace coordinates, which are offset by
    // the work area of the monitor it belongs to, unless the window is a tool
    // window. An off-screen rectangle has no monitor; the nearest one is it.
    let tool_window = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
    let normal = placement.rcNormalPosition;
    let Some(source) = monitor_info(MonitorFromRect(&normal, MONITOR_DEFAULTTONEAREST)) else {
        return;
    };
    let source_offset = workspace_offset(&source, tool_window);
    let on_screen = shift_rect(normal, source_offset);
    if !MonitorFromRect(&on_screen, MONITOR_DEFAULTTONULL).is_invalid() {
        return;
    }

    let mut cursor = POINT::default();
    let _ = GetCursorPos(&mut cursor);
    let Some(target) = monitor_info(MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY)) else {
        return;
    };
    placement.rcNormalPosition = restore_rect_on_monitor(on_screen, &target, tool_window);
    let _ = SetWindowPlacement(hwnd, &placement);
}

/// How far `monitor`'s work area is inset from its top-left corner: what
/// separates screen from workspace coordinates on it. Tool windows use
/// screen coordinates, so none.
fn workspace_offset(
    monitor: &windows::Win32::Graphics::Gdi::MONITORINFO,
    tool_window: bool,
) -> (i32, i32) {
    if tool_window {
        (0, 0)
    } else {
        (
            monitor.rcWork.left - monitor.rcMonitor.left,
            monitor.rcWork.top - monitor.rcMonitor.top,
        )
    }
}

fn shift_rect(
    rect: windows::Win32::Foundation::RECT,
    (dx, dy): (i32, i32),
) -> windows::Win32::Foundation::RECT {
    windows::Win32::Foundation::RECT {
        left: rect.left + dx,
        top: rect.top + dy,
        right: rect.right + dx,
        bottom: rect.bottom + dy,
    }
}

/// The restore rectangle, in the target monitor's workspace coordinates, that
/// centers a window (sized from its screen rectangle `on_screen`) in that
/// monitor's work area.
fn restore_rect_on_monitor(
    on_screen: windows::Win32::Foundation::RECT,
    target: &windows::Win32::Graphics::Gdi::MONITORINFO,
    tool_window: bool,
) -> windows::Win32::Foundation::RECT {
    let (dx, dy) = workspace_offset(target, tool_window);
    shift_rect(on_screen_restore_rect(on_screen, target.rcWork), (-dx, -dy))
}

/// The window outside Zenith that most recently became the foreground window.
fn last_focused_window() -> Option<HWND> {
    let map = crate::state::FOCUS_TIMESTAMPS.get()?.lock().ok()?;
    let (&last, _) = map.iter().max_by_key(|(_, &at)| at)?;
    let last = HWND(last as *mut _);
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(last)) }
        .as_bool()
        .then_some(last)
}

#[tauri::command]
pub async fn focus_window(app: AppHandle, hwnd: isize) -> bool {
    let dock = app
        .get_webview_window("dock")
        .and_then(|window| window.hwnd().ok())
        .map(|dock| dock.0 as isize);
    tauri::async_runtime::spawn_blocking(move || unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, FlashWindow, GetAncestor, GetForegroundWindow, IsIconic, IsWindow,
            IsWindowVisible, SetForegroundWindow, ShowWindow, GA_ROOTOWNER, SW_MINIMIZE,
            SW_RESTORE, SW_SHOW,
        };
        let hwnd = HWND(hwnd as *mut _);
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }

        // A second click toggles only this exact foreground window. Another
        // window from the same process (or a recently focused target) is not
        // grounds to minimize it. A popup or dialog the window owns (a WinUI
        // flyout, a Save dialog) counts as the window itself, as on the taskbar.
        let mut foreground = GetForegroundWindow();
        // Clicking the dock can make it the foreground window for a moment.
        // The window in front is then the one focused last before the click.
        if dock == Some(foreground.0 as isize) {
            if let Some(last) = last_focused_window() {
                foreground = last;
            }
        }
        if (foreground == hwnd || GetAncestor(foreground, GA_ROOTOWNER) == hwnd)
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
        {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            return IsIconic(hwnd).as_bool();
        }

        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        if IsIconic(hwnd).as_bool() {
            bring_restore_position_on_screen(hwnd);
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
            return true;
        }
        // Foreground activation is restricted by Windows. Uncover the window,
        // retry once, then request attention instead of silently claiming focus.
        let _ = BringWindowToTop(hwnd);
        if GetForegroundWindow() == hwnd
            || (SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd)
        {
            return true;
        }
        let _ = FlashWindow(hwnd, true);
        false
    })
    .await
    .unwrap_or(false)
}

/// Brings one window of a multi-window dock item forward, like the taskbar's
/// Win+number / Ctrl+click. `hwnds` comes most-recently-focused first: with
/// none of them in front, that one is activated; with one in front, the next
/// window in a stable order is, so repeated clicks visit every window instead
/// of flipping between the two most recent.
#[tauri::command]
pub async fn focus_app_windows(hwnds: Vec<isize>) {
    tauri::async_runtime::spawn_blocking(move || unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow,
            SW_RESTORE, SW_SHOW,
        };
        let Some(&most_recent) = hwnds.first() else {
            return;
        };
        let foreground = GetForegroundWindow().0 as isize;
        let mut ring = hwnds.clone();
        ring.sort_unstable();
        let target = match ring.iter().position(|&h| h == foreground) {
            Some(i) => ring[(i + 1) % ring.len()],
            None => most_recent,
        };

        let hwnd = HWND(target as *mut _);
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        if IsIconic(hwnd).as_bool() {
            bring_restore_position_on_screen(hwnd);
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    })
    .await
    .unwrap_or_default();
}

#[tauri::command]
pub fn open_settings_window(app: AppHandle) {
    sync_language_from_cache(&app);
    if let Some(win) = app.get_webview_window("settings") {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
            let mut pt = windows::Win32::Foundation::POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                if let Ok(monitors) = app.available_monitors() {
                    let clicked_mon = monitors.into_iter().find(|m| {
                        let pos = m.position();
                        let size = m.size();
                        pt.x >= pos.x
                            && pt.x <= pos.x + size.width as i32
                            && pt.y >= pos.y
                            && pt.y <= pos.y + size.height as i32
                    });
                    if let Some(m) = clicked_mon {
                        let m_pos = m.position();
                        let m_size = m.size();
                        if let Ok(w_size) = win.outer_size() {
                            let cx = m_pos.x + (m_size.width as i32 - w_size.width as i32) / 2;
                            let cy = m_pos.y + (m_size.height as i32 - w_size.height as i32) / 2;
                            let _ = win.set_position(tauri::PhysicalPosition::new(cx, cy));
                        }
                    }
                }
            }
        }
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        if let Ok(hwnd) = win.hwnd() {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{
                    SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
                };
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

pub fn toggle_settings_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("settings") {
        let is_open = win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false);
        if is_open {
            let _ = win.hide();
            return;
        }
    }
    open_settings_window(app);
}

#[tauri::command]
pub fn start_mouse_recording() {
    crate::services::set_mouse_recording(true);
}

#[tauri::command]
pub fn stop_mouse_recording() {
    crate::services::set_mouse_recording(false);
}

pub fn restore_overlay_click_through(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("overlay") {
        let _ = win.set_ignore_cursor_events(true);
        if let Ok(hwnd) = win.hwnd() {
            crate::utils::set_click_through(hwnd, true);
            crate::services::MH_LAST_OV_IGNORE.store(1, Ordering::Relaxed);
            clear_window_region(hwnd);
        }
    }
}

#[tauri::command]
pub fn close_radial_menu(app: AppHandle) {
    crate::services::set_radial_menu_open(false);
    let _ = app.emit("radial-close", ());
    if !crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed) {
        restore_overlay_click_through(&app);
    }
}

#[tauri::command]
pub async fn launch_radial_item(
    app: AppHandle,
    item_type: String,
    target: String,
    echo_ms: Option<u64>,
) -> Result<(), String> {
    crate::services::set_radial_menu_open(false);
    if let Some(win) = app.get_webview_window("overlay") {
        let _ = win.set_ignore_cursor_events(true);
        if let Ok(hwnd) = win.hwnd() {
            crate::utils::set_click_through(hwnd, true);
            crate::services::MH_LAST_OV_IGNORE.store(1, Ordering::Relaxed);
        }
        if echo_ms.unwrap_or(0) == 0 {
            let _ = app.emit("radial-close", ());
            if let Ok(hwnd) = win.hwnd() {
                clear_window_region(hwnd);
            }
        }
    }

    match item_type.as_str() {
        "system" => match target.as_str() {
            "task_manager" => {
                open_system_action(SystemAction::TaskManager).await?;
            }
            "open_settings" => {
                open_settings_window(app);
            }
            "wifi_settings" => {
                let _ = open_ms_settings_uri("ms-availablenetworks:");
            }
            "bluetooth_settings" => {
                open_bluetooth_settings();
            }
            "sound_settings" => {
                open_sound_settings();
            }
            "action_center" => {
                open_notification_center();
            }
            "task_view" => {
                open_system_tray();
            }
            _ => {
                open_app(app, target).await;
            }
        },
        "url" => {
            if tauri_plugin_opener::open_url(&target, None::<&str>).is_err() {
                launch_path(Some(&app), &target);
            }
        }
        _ => {
            launch_path(Some(&app), &target);
        }
    }
    Ok(())
}

pub struct OverlayActivationMetrics {
    pub rel_x: i32,
    pub rel_y: i32,
    pub css_w: i32,
    pub css_h: i32,
}

fn move_overlay_to_monitor(ov_win: &tauri::WebviewWindow, m: &tauri::Monitor) {
    let pos = m.position();
    let size = m.size();
    if let Ok(curr_pos) = ov_win.outer_position() {
        if curr_pos.x != pos.x || curr_pos.y != pos.y {
            let _ = ov_win.set_position(tauri::PhysicalPosition::new(pos.x, pos.y));
        }
    }
    if let Ok(curr_size) = ov_win.outer_size() {
        if curr_size.width != size.width || curr_size.height != size.height {
            let _ = ov_win.set_size(tauri::PhysicalSize::new(size.width, size.height));
        }
    }
}

pub fn position_and_activate_overlay(
    app: &AppHandle,
    cursor_x: i32,
    cursor_y: i32,
    monitor_choice: &str,
) -> Option<OverlayActivationMetrics> {
    let ov_win = app.get_webview_window("overlay")?;
    let mut target_monitor = None;
    if monitor_choice == "cursor" {
        if let Ok(monitors) = app.available_monitors() {
            for m in monitors {
                let pos = m.position();
                let size = m.size();
                if cursor_x >= pos.x
                    && cursor_x < pos.x + size.width as i32
                    && cursor_y >= pos.y
                    && cursor_y < pos.y + size.height as i32
                {
                    move_overlay_to_monitor(&ov_win, &m);
                    target_monitor = Some(m);
                    break;
                }
            }
        }
    }
    if target_monitor.is_none() {
        if let Ok(Some(m)) = ov_win.primary_monitor() {
            move_overlay_to_monitor(&ov_win, &m);
            target_monitor = Some(m);
        }
    }

    let (rel_x, rel_y, css_w, css_h) = if let Some(m) = target_monitor {
        let pos = m.position();
        let size = m.size();
        let scale = m.scale_factor();
        crate::services::set_radial_monitor_metrics(pos.x, pos.y, scale);
        (
            ((cursor_x - pos.x) as f64 / scale).round() as i32,
            ((cursor_y - pos.y) as f64 / scale).round() as i32,
            (size.width as f64 / scale).round() as i32,
            (size.height as f64 / scale).round() as i32,
        )
    } else {
        crate::services::set_radial_monitor_metrics(0, 0, 1.0);
        (cursor_x, cursor_y, 1920, 1080)
    };

    // Immediately make interactive and frame-less without losing transparency or flashing a titlebar
    if let Ok(hwnd) = ov_win.hwnd() {
        unsafe {
            use windows::Win32::Graphics::Dwm::{
                DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY,
            };
            use windows::Win32::Graphics::Gdi::SetWindowRgn;
            use windows::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, GetWindowLongW, SetWindowLongPtrW, SetWindowLongW,
                SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNA, WS_BORDER, WS_CAPTION,
                WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
                WS_THICKFRAME,
            };

            // Permanently disable non-client rendering (titlebars / borders) via DWM
            let policy = DWMNCRP_DISABLED;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_NCRENDERING_POLICY,
                &policy as *const _ as *const _,
                std::mem::size_of_val(&policy) as u32,
            );

            // Strip any caption or frame styles from GWL_STYLE so Windows never draws a titlebar
            let current_style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let clean_style = (current_style | WS_POPUP.0)
                & !(WS_CAPTION.0
                    | WS_THICKFRAME.0
                    | WS_MINIMIZEBOX.0
                    | WS_MAXIMIZEBOX.0
                    | WS_SYSMENU.0
                    | WS_BORDER.0
                    | WS_DLGFRAME.0);
            if clean_style != current_style {
                SetWindowLongW(hwnd, GWL_STYLE, clean_style as i32);
            }

            // Keep WS_EX_TOOLWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE.
            // Clear WS_EX_TRANSPARENT so the window receives mouse/OLE events, but KEEP WS_EX_LAYERED!
            let current_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let new_ex = ((current_ex & !WS_EX_TRANSPARENT.0) & !WS_EX_APPWINDOW.0)
                | WS_EX_TOOLWINDOW.0
                | WS_EX_NOACTIVATE.0
                | WS_EX_LAYERED.0;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);

            // Remove clipping region with bRedraw = false to prevent non-client redraw flash
            let _ = SetWindowRgn(hwnd, None, false);

            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            // Show without activating so Windows doesn't flash the top notch/taskbar
            let _ = ShowWindow(hwnd, SW_SHOWNA);
        }
        crate::services::MH_LAST_OV_IGNORE.store(0, Ordering::Relaxed);
    }

    Some(OverlayActivationMetrics {
        rel_x,
        rel_y,
        css_w,
        css_h,
    })
}

/// Keeps every visible Notch window above the fullscreen overlay in TOPMOST Z-order
/// so Notch Shelf drops are never intercepted by `"overlay"`.
pub fn keep_notch_above_overlay() {
    let Ok(notch_hwnds) = crate::state::NOTCH_HWNDS.lock().map(|g| g.clone()) else {
        return;
    };
    for (_label, hwnd_val) in notch_hwnds {
        let hwnd = HWND(hwnd_val as *mut _);
        let visible =
            unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool() };
        if visible {
            crate::utils::re_assert_topmost(hwnd);
        }
    }
}

pub fn show_overlay_for_radial(app: &AppHandle, cursor_x: i32, cursor_y: i32) {
    crate::converter::reset_converter_state_for_radial(app);
    crate::services::set_radial_menu_open(true);
    let monitor_choice = crate::utils::get_setting_str(app, "zenith-mouse-monitor")
        .unwrap_or_else(|| "cursor".into());
    if let Some(metrics) = position_and_activate_overlay(app, cursor_x, cursor_y, &monitor_choice) {
        let _ = app.emit(
            "radial-open",
            serde_json::json!({
                "x": metrics.rel_x,
                "y": metrics.rel_y,
                "width": metrics.css_w,
                "height": metrics.css_h
            }),
        );
    }
}

pub fn show_overlay_for_converter(app: &AppHandle, cursor_x: i32, cursor_y: i32, session_id: u64) {
    if crate::converter::check_converter_show_session(
        session_id,
        crate::services::MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed),
        crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed),
    ) != crate::converter::ConverterShowAction::Proceed
    {
        return;
    }

    crate::converter::ensure_converter_drop_synced(app);

    if crate::converter::check_converter_show_session(
        session_id,
        crate::services::MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed),
        crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed),
    ) != crate::converter::ConverterShowAction::Proceed
    {
        return;
    }

    if position_and_activate_overlay(app, cursor_x, cursor_y, "cursor").is_none() {
        crate::converter::close_converter_overlay_for_session(app, session_id);
        return;
    }

    // Final post-activation check: if Esc/release cancelled this session concurrently
    // while position_and_activate_overlay was running, ensure overlay does not remain clickable.
    if crate::converter::check_converter_show_session(
        session_id,
        crate::services::MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed),
        crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed),
    ) != crate::converter::ConverterShowAction::Proceed
    {
        if crate::converter::is_converter_session_current(session_id)
            && !crate::services::MOUSE_RADIAL_MENU_OPEN.load(Ordering::Relaxed)
            && !crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed)
        {
            restore_overlay_click_through(app);
        }
        return;
    }

    keep_notch_above_overlay();
}

#[tauri::command]
pub fn set_splash_fullscreen(app: AppHandle, fullscreen: bool) {
    let was_in_splash = crate::state::OVERLAY_IN_SPLASH.swap(fullscreen, Ordering::Relaxed);
    if fullscreen && was_in_splash {
        return;
    }
    if let Some(win) = app.get_webview_window("overlay") {
        if fullscreen {
            if let Ok(Some(monitor)) = win.primary_monitor() {
                let size = monitor.size();
                let pos = monitor.position();
                let _ = win.set_position(tauri::PhysicalPosition::new(pos.x, pos.y));
                let _ = win.set_size(tauri::PhysicalSize::new(size.width, size.height));
            }
            let _ = win.show();
        } else {
            if let Ok(hwnd) = win.hwnd() {
                clear_window_region(hwnd);
            }
            crate::services::sync_overlays(&app);
        }
    }
}

#[tauri::command]
pub fn sync_overlay_position(app: AppHandle) {
    crate::services::sync_overlays(&app);
}

/// Unregisters the notch and dock AppBars so Windows gives their work area back.
pub fn release_appbars(handle: &AppHandle) {
    if let Some(w) = handle.get_webview_window("main") {
        if let Ok(hwnd) = w.hwnd() {
            unregister_appbar_native(hwnd);
        }
    }
    if let Some(w) = handle.get_webview_window("dock") {
        if let Ok(hwnd) = w.hwnd() {
            unregister_appbar_native(hwnd);
        }
    }
    MAIN_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
}

/// Restore the native taskbar, unregister Zenith's appbars, and exit gracefully.
/// Shared by the tray menu, the in-app Quit button, and the window CloseRequested
/// handlers so that any shutdown path (including Task Manager's WM_CLOSE) behaves
/// identically.
pub fn restore_taskbar_and_exit(handle: &AppHandle) {
    crate::diagnostics::record("shutdown", "restoring taskbar and releasing AppBars");
    SHUTTING_DOWN.store(true, Ordering::SeqCst);
    crate::state::signal_shutdown_events();
    crate::converter::shutdown_converter();
    crate::translator::shutdown();
    release_appbars(handle);
    set_taskbar_visibility(true, true);
    NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
    crate::services::set_native_osd_suppressed(false);
    crate::notifications::set_native_toast_suppressed(false);
    crate::services::unhook_win_event_hooks();
    // Destroy all webview windows before exiting so Chromium's UnregisterClass for
    // Chrome_WidgetWin_0 finds no open windows (avoids the harmless Error=1412 log).
    for (_, w) in handle.webview_windows() {
        let _ = w.destroy();
    }
    handle.exit(0);
}

#[tauri::command]
pub async fn quit_zenith(handle: AppHandle) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if handle
        .run_on_main_thread(move || {
            crate::cleanup_win32_tray_icon();
            crate::services::unhook_win_event_hooks();
            crate::notifications::unhook_toast_win_event_hooks();
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(500), rx).await;
    }
    restore_taskbar_and_exit(&handle);
}

#[tauri::command]
pub async fn restart_zenith(handle: AppHandle) {
    crate::diagnostics::record("restart", "restoring taskbar and releasing AppBars");
    SHUTTING_DOWN.store(true, Ordering::SeqCst);
    crate::state::signal_shutdown_events();
    crate::converter::shutdown_converter();
    crate::translator::shutdown();
    release_appbars(&handle);
    if let Some(w) = handle.get_webview_window("settings") {
        let _ = w.destroy();
    }
    set_taskbar_visibility(true, true);
    NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
    crate::services::set_native_osd_suppressed(false);
    crate::notifications::set_native_toast_suppressed(false);
    let (tx, rx) = tokio::sync::oneshot::channel();
    if handle
        .run_on_main_thread(move || {
            crate::cleanup_win32_tray_icon();
            crate::services::unhook_win_event_hooks();
            crate::notifications::unhook_toast_win_event_hooks();
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(500), rx).await;
    } else {
        crate::cleanup_win32_tray_icon();
        crate::services::unhook_win_event_hooks();
    }
    close_single_instance_handles();
    handle.restart();
}

#[tauri::command]
pub async fn close_window(hwnd: isize) {
    tauri::async_runtime::spawn_blocking(move || unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        let hwnd = HWND(hwnd as *mut _);
        let _ = PostMessageW(
            Some(hwnd),
            WM_CLOSE,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(0),
        );
    })
    .await
    .unwrap_or_default();
}

pub(super) fn re_register_appbars(app: &AppHandle, settings: &HashMap<String, serde_json::Value>) {
    // Offload AppBar lock + Win32 calls off the UI thread so synchronous callers
    // like save_setting / import_settings never ABBA-deadlock against worker threads.
    let app_clone = app.clone();
    let dock_is_fixed = settings
        .get("zenith-dock-mode")
        .map(|v| v.as_str() == Some("fixed"))
        .unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        // Reconcile the notch from the live mode: a scale change alters the
        // reserved strip height, and peek/smart/work must never hold a reservation.
        crate::services::reconcile_main_appbar(&app_clone);
        if dock_is_fixed {
            if let Some(dock_win) = app_clone.get_webview_window("dock") {
                crate::services::register_dock_appbar(dock_win);
            }
        }
    });
}

/// Temporarily toggles `WS_EX_NOACTIVATE` and foreground focus on a notch window
/// so text inputs inside the notch can receive keyboard and IME input (e.g. Arabic)
/// without breaking non-activating hover behavior when not editing.
#[tauri::command]
pub fn set_notch_keyboard_focus(window: tauri::WebviewWindow, focused: bool) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
            GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        };
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
        if focused {
            let new_ex = (ex & !(WS_EX_NOACTIVATE.0 as usize)) | WS_EX_TOOLWINDOW.0 as usize;
            if new_ex != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            let _ = SetForegroundWindow(hwnd);
            let _ = window.set_focus();
        } else {
            let new_ex = ex | WS_EX_NOACTIVATE.0 as usize | WS_EX_TOOLWINDOW.0 as usize;
            if new_ex != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
}

#[cfg(test)]
mod restore_rect_tests {
    use super::*;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::MONITORINFO;

    fn rect(left: i32, top: i32, w: i32, h: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    fn monitor(screen: RECT, work: RECT) -> MONITORINFO {
        MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: screen,
            rcWork: work,
            dwFlags: 0,
        }
    }

    #[test]
    fn converts_with_each_monitors_own_reservation() {
        // Primary with no reservation; a secondary to its right with a 60px
        // bar along its top, so its workspace origin is 60px below its screen
        // origin.
        let primary = monitor(rect(0, 0, 2880, 1800), rect(0, 0, 2880, 1800));
        let secondary = monitor(rect(2880, 0, 1920, 1080), rect(2880, 60, 1920, 1020));
        assert_eq!(workspace_offset(&primary, false), (0, 0));
        assert_eq!(workspace_offset(&secondary, false), (0, 60));

        // A 945x200 stub restored on the secondary keeps its width (over a
        // third of 1920) and gets two thirds of the height, 680. Centered in
        // the work area that is (3367, 230) on screen, (3367, 170) in that
        // monitor's workspace coordinates.
        let stub = rect(-32000, -32000, 945, 200);
        assert_eq!(
            restore_rect_on_monitor(stub, &secondary, false),
            rect(3367, 170, 945, 680)
        );
        // On the primary, screen and workspace coordinates coincide.
        assert_eq!(
            restore_rect_on_monitor(stub, &primary, false),
            rect(480, 300, 1920, 1200)
        );
    }

    #[test]
    fn keeps_tool_windows_in_screen_coordinates() {
        let secondary = monitor(rect(2880, 0, 1920, 1080), rect(2960, 0, 1840, 1080));
        assert_eq!(workspace_offset(&secondary, true), (0, 0));
        let stub = rect(-32000, -32000, 945, 200);
        // Centered in the work area right of an 80px bar along the left edge,
        // and returned in screen coordinates.
        assert_eq!(
            restore_rect_on_monitor(stub, &secondary, true),
            rect(3407, 180, 945, 720)
        );
    }

    #[test]
    fn keeps_a_usable_size_and_centers_it() {
        let work = rect(0, 0, 2880, 1800);
        assert_eq!(
            on_screen_restore_rect(rect(-32000, -32000, 1200, 800), work),
            rect(840, 500, 1200, 800)
        );
    }

    #[test]
    fn replaces_a_stub_size_with_two_thirds_of_the_work_area() {
        // A Windows Terminal left at its minimum size at the parking spot.
        let work = rect(0, 0, 2880, 1800);
        assert_eq!(
            on_screen_restore_rect(rect(-32000, -32000, 945, 200), work),
            rect(480, 300, 1920, 1200)
        );
    }

    #[test]
    fn shrinks_an_oversized_window_to_the_work_area_of_its_monitor() {
        let work = rect(2880, 100, 1920, 980);
        assert_eq!(
            on_screen_restore_rect(rect(-32000, -32000, 3000, 2000), work),
            work
        );
    }
}
