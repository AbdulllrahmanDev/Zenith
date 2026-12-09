use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};
use windows::Win32::Foundation::HWND;

use crate::utils::*;
#[allow(unused_imports)]
use super::{window::*, apps::*, audio::*, system::*, integrations::*};

#[tauri::command]
pub fn hide_native_osd() {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowA, IsWindowVisible, ShowWindow, SW_HIDE,
        };
        let class1 = windows::core::PCSTR(c"NativeHWNDHost".as_ptr() as *const u8);
        if let Ok(hwnd) = FindWindowA(class1, windows::core::PCSTR::null()) {
            if IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

fn ensure_settings_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(win) = app.get_webview_window("settings") {
        return Some(win);
    }
    let win = tauri::WebviewWindowBuilder::new(
        app,
        "settings",
        tauri::WebviewUrl::App("settings.html".into()),
    )
    .title("Settings")
    .inner_size(740.0, 620.0)
    .min_inner_size(640.0, 520.0)
    .decorations(false)
    .transparent(true)
    .resizable(true)
    .maximizable(true)
    .minimizable(true)
    .closable(false)
    .always_on_top(false)
    .skip_taskbar(false)
    .shadow(false)
    .visible(false)
    .center()
    .build()
    .ok()?;

    let win_clone = win.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = win_clone.hide();
        }
    });
    Some(win)
}

#[tauri::command]
pub fn open_settings_window(app: AppHandle) {
    sync_language_from_cache(&app);
    if let Some(win) = ensure_settings_window(&app) {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
            let mut pt = windows::Win32::Foundation::POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                if let Ok(monitors) = app.available_monitors() {
                    let clicked_mon = monitors.into_iter().find(|m| {
                        let pos = m.position();
                        let size = m.size();
                        pt.x >= pos.x && pt.x <= pos.x + size.width as i32
                            && pt.y >= pos.y && pt.y <= pos.y + size.height as i32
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
        "system" => {
            match target.as_str() {
                "task_manager" => {
                    open_system_action(SystemAction::TaskManager).await?;
                }
                "open_settings" => {
                    open_settings_window(app);
                }
                "wifi_settings" => {
                    open_wifi_settings();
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
                    open_system_action(SystemAction::TaskView).await?;
                }
                _ => {
                    open_app(app, target).await;
                }
            }
        }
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

pub(super) fn move_overlay_to_monitor(ov_win: &tauri::WebviewWindow, m: &tauri::Monitor) {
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
        crate::utils::make_frameless_transparent(hwnd);
        unsafe {
            use windows::Win32::Graphics::Gdi::SetWindowRgn;
            use windows::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE,
                HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                SW_SHOWNA, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TRANSPARENT,
            };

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
        let visible = unsafe {
            windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
        };
        if visible {
            crate::utils::re_assert_topmost(hwnd);
        }
    }
}

pub fn show_overlay_for_radial(app: &AppHandle, cursor_x: i32, cursor_y: i32) {
    crate::converter::reset_converter_state_for_radial(app);
    crate::services::set_radial_menu_open(true);
    let monitor_choice =
        crate::utils::get_setting_str(app, "zenith-mouse-monitor").unwrap_or_else(|| "cursor".into());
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
pub fn set_overlay_active_side(side: String) {
    let val = match side.as_str() {
        "left" => 1,
        "right" => 2,
        _ => 0,
    };
    crate::state::OVERLAY_ACTIVE_SIDE.store(val, std::sync::atomic::Ordering::Relaxed);
}

#[tauri::command]
pub fn sync_overlay_position(app: AppHandle) {
    crate::services::sync_overlays(&app);
}

pub fn open_wifi_settings() {
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::ShellExecuteA;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let _ = ShellExecuteA(
            Some(HWND(std::ptr::null_mut())),
            windows::core::PCSTR(c"open".as_ptr() as *const u8),
            windows::core::PCSTR(c"ms-availablenetworks:".as_ptr() as *const u8),
            windows::core::PCSTR::null(),
            windows::core::PCSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[tauri::command]
pub fn open_sound_settings() {
    tauri::async_runtime::spawn_blocking(|| unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::ShellExecuteA;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let _ = ShellExecuteA(
            Some(HWND(std::ptr::null_mut())),
            windows::core::PCSTR(c"open".as_ptr() as *const u8),
            windows::core::PCSTR(c"ms-settings:sound".as_ptr() as *const u8),
            windows::core::PCSTR::null(),
            windows::core::PCSTR::null(),
            SW_SHOWNORMAL,
        );
    });
}

#[tauri::command]
pub fn open_notification_center() {
    tauri::async_runtime::spawn_blocking(|| unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::ShellExecuteA;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let _ = ShellExecuteA(
            Some(HWND(std::ptr::null_mut())),
            windows::core::PCSTR(c"open".as_ptr() as *const u8),
            windows::core::PCSTR(c"ms-actioncenter:".as_ptr() as *const u8),
            windows::core::PCSTR::null(),
            windows::core::PCSTR::null(),
            SW_SHOWNORMAL,
        );
    });
}

#[tauri::command]
pub fn open_system_tray() {
    // The native taskbar is already available when the dock is disabled.
    if !dock_enabled() {
        return;
    }
    tauri::async_runtime::spawn_blocking(move || unsafe {
        use std::sync::atomic::Ordering;
        use windows::core::PCSTR;
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowA, GetWindowLongA, IsWindowVisible, SetLayeredWindowAttributes,
            SetWindowLongA, ShowWindow, GWL_EXSTYLE, LWA_ALPHA, SW_SHOW, WS_EX_LAYERED,
            WS_EX_TRANSPARENT,
        };

        if !dock_enabled() {
            return;
        }

        let tray_class = PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8);
        let hwnd = FindWindowA(tray_class, windows::core::PCSTR::null()).unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }

        let currently_hidden = crate::state::NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed);
        if currently_hidden {
            // 1. Make the taskbar completely invisible and click-through
            let exstyle = GetWindowLongA(hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongA(
                hwnd,
                GWL_EXSTYLE,
                exstyle | WS_EX_LAYERED.0 as i32 | WS_EX_TRANSPARENT.0 as i32,
            );
            let _ = SetLayeredWindowAttributes(
                hwnd,
                windows::Win32::Foundation::COLORREF(0),
                0,
                LWA_ALPHA,
            );

            // 2. Show the taskbar window WITHOUT calling ABM_SETSTATE (prevents work-area
            //    recalculation which would displace the notch/dock appbars).
            use crate::utils::ORIGINAL_TRAY_RECT;
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
            };
            if let Ok(guard) = ORIGINAL_TRAY_RECT.lock() {
                if let Some(rect) = *guard {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        rect.left,
                        rect.top,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            let _ = ShowWindow(hwnd, SW_SHOW);
            crate::state::NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);

            // Give Windows a moment to realize the taskbar is "there"
            std::thread::sleep(std::time::Duration::from_millis(50));

            // 3. Send the Win+B and Space macro to open the tray chevron
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                SendInput, INPUT, INPUT_0, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN,
                VK_SPACE,
            };
            let b_key = VIRTUAL_KEY(0x42); // 'B' key

            let inputs = [
                // Win+B
                INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_LWIN,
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
                            wVk: b_key,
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
                            wVk: b_key,
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
                INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_LWIN,
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
            ];
            SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);

            std::thread::sleep(std::time::Duration::from_millis(150));

            // Space to open the popup
            let space_inputs = [
                INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_SPACE,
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
                            wVk: VK_SPACE,
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
            ];
            SendInput(&space_inputs, std::mem::size_of::<INPUT>() as i32);

            // 4. Start monitoring for the tray popup to close
            std::thread::spawn(move || {
                let overflow_class =
                    PCSTR(c"TopLevelWindowForOverflowXamlIsland".as_ptr() as *const u8);
                let win10_overflow_class = PCSTR(c"NotifyIconOverflowWindow".as_ptr() as *const u8);

                // Wait for it to appear
                let mut found = false;
                for _ in 0..50 {
                    let h1 = FindWindowA(overflow_class, PCSTR::null()).unwrap_or_default();
                    let h2 = FindWindowA(win10_overflow_class, PCSTR::null()).unwrap_or_default();
                    if (!h1.0.is_null() && IsWindowVisible(h1).as_bool())
                        || (!h2.0.is_null() && IsWindowVisible(h2).as_bool())
                    {
                        found = true;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }

                if found {
                    // Wait for it to disappear
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        let h1 = FindWindowA(overflow_class, PCSTR::null()).unwrap_or_default();
                        let h2 =
                            FindWindowA(win10_overflow_class, PCSTR::null()).unwrap_or_default();
                        let visible = (!h1.0.is_null() && IsWindowVisible(h1).as_bool())
                            || (!h2.0.is_null() && IsWindowVisible(h2).as_bool());
                        if !visible {
                            break;
                        }
                    }
                }

                // Once closed, hide the taskbar only if the dock is still enabled.
                if dock_enabled() {
                    let hidden = crate::utils::set_taskbar_visibility(false, false);
                    crate::state::NATIVE_TASKBAR_HIDDEN.store(hidden, Ordering::Relaxed);
                }

                // Revert transparency
                let tray_class = PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8);
                let hwnd = FindWindowA(tray_class, PCSTR::null()).unwrap_or_default();
                if !hwnd.0.is_null() {
                    let exstyle = GetWindowLongA(hwnd, GWL_EXSTYLE);
                    let _ = SetLayeredWindowAttributes(
                        hwnd,
                        windows::Win32::Foundation::COLORREF(0),
                        255,
                        LWA_ALPHA,
                    );
                    let _ = SetWindowLongA(
                        hwnd,
                        GWL_EXSTYLE,
                        exstyle & !(WS_EX_LAYERED.0 as i32) & !(WS_EX_TRANSPARENT.0 as i32),
                    );
                }
            });
        } else {
            // If already toggled on manually, toggle off
            let hidden = crate::utils::set_taskbar_visibility(false, false);
            crate::state::NATIVE_TASKBAR_HIDDEN.store(hidden, Ordering::Relaxed);

            let exstyle = GetWindowLongA(hwnd, GWL_EXSTYLE);
            let _ = SetLayeredWindowAttributes(
                hwnd,
                windows::Win32::Foundation::COLORREF(0),
                255,
                LWA_ALPHA,
            );
            let _ = SetWindowLongA(
                hwnd,
                GWL_EXSTYLE,
                exstyle & !(WS_EX_LAYERED.0 as i32) & !(WS_EX_TRANSPARENT.0 as i32),
            );
        }
    });
}

