use std::sync::{atomic::Ordering, Mutex};
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use crate::state::*;
use crate::utils::*;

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
                use windows::core::w;
                use windows::Win32::UI::WindowsAndMessaging::SetWindowTextW;
                let _ = SetWindowTextW(hwnd, w!(""));
            }
            re_assert_topmost(hwnd);
        }
    }
}

/// Registers and positions the main AppBar while `MAIN_APPBAR_LOCK` may be held.
/// Returns `true` when the caller should invoke `window.show()` *after* releasing
/// the lock so synchronous main-thread dispatches never deadlock with it.
fn register_appbar_locked(window: &tauri::WebviewWindow) -> bool {
    if let Some(monitor) =
        crate::utils::get_target_monitor(window.app_handle(), "zenith-notch-display")
    {
        let m_size = monitor.size();
        let m_pos = monitor.position();
        let Ok(hwnd) = window.hwnd() else {
            return false;
        };
        let scale = monitor.scale_factor();
        let zenith_scale = crate::utils::notch_scale_for(
            crate::utils::get_zenith_scale(window.app_handle()),
            &monitor,
        );
        let ph = ((420.0 * zenith_scale) * scale) as i32;
        // Scale the reserved top screen space; a floating notch sits lower.
        let reserved =
            crate::utils::notch_reserved_height(crate::utils::notch_floating(window.app_handle()));
        let pr = ((reserved * zenith_scale) * scale) as i32;

        unsafe {
            use windows::Win32::Foundation::RECT;
            use windows::Win32::UI::Shell::{
                SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
            };
            use windows::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, GetWindowRect, RegisterWindowMessageW, SetWindowLongPtrW,
                SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
                WS_EX_NOACTIVATE as WS_EX_NA, WS_EX_TOOLWINDOW,
            };

            // Set styles first
            let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
            ex_style |= (WS_EX_TOOLWINDOW.0 | WS_EX_NA.0) as usize;
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);

            let callback_message = RegisterWindowMessageW(windows::core::w!("ZenithNotchAppBar"));
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: hwnd,
                uCallbackMessage: if callback_message != 0 {
                    callback_message
                } else {
                    0x8041
                },
                ..Default::default()
            };

            if !MAIN_APPBAR_REGISTERED.load(Ordering::Relaxed) {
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

            !IsWindowVisible(hwnd).as_bool()
        }
    } else {
        let w = window.clone();
        tauri::async_runtime::spawn(async move {
            for _ in 0..10 {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                if crate::utils::get_target_monitor(w.app_handle(), "zenith-notch-display")
                    .is_some()
                {
                    // Reconcile rather than register directly: the notch mode
                    // may have changed while waiting for the monitor.
                    let w_blocking = w.clone();
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        reconcile_main_appbar(w_blocking.app_handle());
                    })
                    .await;
                    break;
                }
            }
        });
        false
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
/// `MAIN_APPBAR_LOCK`. Returns `true` if `main_win.show()` should be called
/// after releasing `MAIN_APPBAR_LOCK`.
fn set_main_appbar_reservation(main_win: &tauri::WebviewWindow, reserve: bool) -> bool {
    if reserve {
        register_appbar_locked(main_win)
    } else {
        if let Ok(hwnd) = main_win.hwnd() {
            // Ask the shell to remove the reservation unconditionally: the flag
            // may look clean while the shell still holds the strip.
            unregister_appbar_native(hwnd);
            MAIN_APPBAR_REGISTERED.store(false, Ordering::Relaxed);

            if let Some(monitor) =
                crate::utils::get_target_monitor(main_win.app_handle(), "zenith-notch-display")
            {
                let m_pos = monitor.position();
                let m_size = monitor.size();
                let scale = monitor.scale_factor();
                let zenith_scale = crate::utils::notch_scale_for(
                    crate::utils::get_zenith_scale(main_win.app_handle()),
                    &monitor,
                );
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
        false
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
    let show_win = {
        let _guard = lock_main_appbar();
        let mode = get_setting_str(app, "zenith-notch-mode");
        app.get_webview_window("main").filter(|main_win| {
            set_main_appbar_reservation(main_win, notch_mode_reserves_work_area(mode.as_deref()))
        })
    };
    if let Some(main_win) = show_win {
        let _ = main_win.show();
    }
}

/// Apply an explicit mode to the main AppBar. `change_notch_mode` knows the
/// target mode even when the settings cache has not caught up yet, so it cannot
/// rely on a reconcile read.
pub fn apply_main_appbar_mode(app: &AppHandle, reserve: bool) {
    let show_win = {
        let _guard = lock_main_appbar();
        app.get_webview_window("main")
            .filter(|main_win| set_main_appbar_reservation(main_win, reserve))
    };
    if let Some(main_win) = show_win {
        let _ = main_win.show();
    }
}

pub fn register_dock_appbar(window: tauri::WebviewWindow) {
    register_dock_appbar_inner(window, 0);
}

static DOCK_APPBAR_LOCK: Mutex<()> = Mutex::new(());

fn lock_dock_appbar() -> std::sync::MutexGuard<'static, ()> {
    DOCK_APPBAR_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn disable_dock_appbar(window: tauri::WebviewWindow) {
    {
        let _guard = lock_dock_appbar();
        if let Ok(hwnd) = window.hwnd() {
            unregister_appbar_native(hwnd);
        }
        DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    }
    let _ = window.hide();
}

fn register_dock_appbar_inner(window: tauri::WebviewWindow, attempt: i32) {
    // Registration retries may outlive a settings change that disabled the dock.
    if !crate::utils::dock_enabled() {
        return;
    }
    if let Ok(Some(monitor)) = window.app_handle().primary_monitor() {
        let m_size = monitor.size();
        let m_pos = monitor.position();
        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        let scale = monitor.scale_factor();
        let zenith_scale = crate::utils::get_zenith_scale(window.app_handle());

        // ph = full physical window height. outer_size() can return 0 before the
        // window has rendered. Never guess a value — bail and let the retry wrapper handle it.
        let ph = window.outer_size().map(|s| s.height as i32).unwrap_or(0);
        if ph <= 0 {
            if attempt < 10 {
                let w = window.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        register_dock_appbar_inner(w, attempt + 1);
                    })
                    .await;
                });
            }
            return;
        }

        let pr = ((56.0 * zenith_scale) * scale) as i32;

        // Serialize with disable_dock_appbar, then check the setting again.
        // A pending registration must not outlive a dock-disable request.
        // Release DOCK_APPBAR_LOCK before calling `window.show()` so we never
        // dispatch synchronously to the UI thread while holding the lock.
        let placed_ok = {
            let _guard = lock_dock_appbar();
            if !crate::utils::dock_enabled() {
                false
            } else {
                unsafe {
                    use windows::Win32::Foundation::RECT;
                    use windows::Win32::UI::Shell::{
                        SHAppBarMessage, ABE_BOTTOM, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
                        APPBARDATA,
                    };
                    use windows::Win32::UI::WindowsAndMessaging::{
                        GetWindowLongPtrW, GetWindowRect, RegisterWindowMessageW,
                        SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
                        SWP_NOACTIVATE, SWP_NOZORDER, WS_EX_NOACTIVATE as WS_EX_NA,
                        WS_EX_TOOLWINDOW,
                    };

                    // Set extended styles (ToolWindow and NoActivate)
                    let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
                    ex_style |= (WS_EX_TOOLWINDOW.0 | WS_EX_NA.0) as usize;
                    let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);

                    let callback_message =
                        RegisterWindowMessageW(windows::core::w!("ZenithDockAppBar"));
                    if callback_message == 0 {
                        return;
                    }
                    let mut abd = APPBARDATA {
                        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                        hWnd: hwnd,
                        uCallbackMessage: callback_message,
                        ..Default::default()
                    };

                    if !DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                        let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
                        let registered = SHAppBarMessage(ABM_NEW, &mut abd);
                        crate::diagnostics::record(
                            "dock_appbar",
                            &format!("registration_result={registered}"),
                        );
                        if registered == 0 {
                            eprintln!("Zenith: dock AppBar registration failed");
                        } else {
                            DOCK_APPBAR_REGISTERED.store(true, Ordering::Relaxed);
                        }
                    }

                    abd.uEdge = ABE_BOTTOM;
                    abd.rc = RECT {
                        left: m_pos.x,
                        top: m_pos.y + m_size.height as i32 - pr,
                        right: m_pos.x + m_size.width as i32,
                        bottom: m_pos.y + m_size.height as i32,
                    };

                    if DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                        SHAppBarMessage(ABM_SETPOS, &mut abd);
                    }

                    // Critical: Force the window to the actual bottom of the screen,
                    // ignoring what ABM_SETPOS might have tried to "correct" (like stacking on invisible taskbar)
                    let final_y = m_pos.y + m_size.height as i32 - ph;
                    let final_width = abd.rc.right - abd.rc.left;
                    if final_width <= 0 {
                        return;
                    }

                    let mut current_rect = RECT::default();
                    let mut already_positioned = false;
                    if GetWindowRect(hwnd, &mut current_rect).is_ok() {
                        let current_width = current_rect.right - current_rect.left;
                        let current_height = current_rect.bottom - current_rect.top;
                        if current_rect.left == abd.rc.left
                            && current_rect.top == final_y
                            && current_width == final_width
                            && current_height == ph
                        {
                            already_positioned = true;
                        }
                    }

                    if !already_positioned
                        && SetWindowPos(
                            hwnd,
                            None,
                            abd.rc.left,
                            final_y,
                            final_width,
                            ph,
                            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                        )
                        .is_err()
                    {
                        return;
                    }
                    let mut placed = RECT::default();
                    if GetWindowRect(hwnd, &mut placed).is_err()
                        || placed.left != abd.rc.left
                        || placed.top != final_y
                        || placed.right - placed.left != final_width
                        || placed.bottom - placed.top != ph
                    {
                        return;
                    }

                    // Re-assert topmost — same reason as register_appbar.
                    re_assert_topmost(hwnd);
                    true
                }
            }
        };

        if !placed_ok || !crate::utils::dock_enabled() {
            return;
        }
        // Always ensure the window is visible — show() is idempotent
        if !window.is_visible().unwrap_or(false) && window.show().is_err() {
            return;
        }
        if window.is_visible().unwrap_or(false) && set_taskbar_visibility(false, false) {
            NATIVE_TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
        }
    } else {
        let w = window.clone();
        tauri::async_runtime::spawn(async move {
            for _ in 0..10 {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                if let Ok(Some(_monitor)) = w.app_handle().primary_monitor() {
                    let w_blocking = w.clone();
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        register_dock_appbar(w_blocking);
                    })
                    .await;
                    break;
                }
            }
        });
    }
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
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            PostMessageW, SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
        };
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

#[cfg(test)]
mod tests {
    use super::notch_mode_reserves_work_area;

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
    #[ignore = "Interactive Win32 experiment testing live shell AppBar registration"]
    fn test_appbar_experiment() {
        use windows::core::w;
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::Shell::*;
        use windows::Win32::UI::WindowsAndMessaging::*;

        unsafe extern "system" fn test_wndproc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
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
                0,
                0,
                1920,
                420,
                None,
                None,
                Some(h_inst),
                None,
            )
            .unwrap();

            let _ = ShowWindow(hwnd, SW_SHOW);

            let tray_hwnd = FindWindowA(
                windows::core::PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8),
                windows::core::PCSTR::null(),
            )
            .unwrap_or_default();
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
}
