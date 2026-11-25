use std::path::PathBuf;
use std::sync::OnceLock;
use tauri::Manager;

pub static ORIGINAL_TRAY_RECT: std::sync::Mutex<Option<windows::Win32::Foundation::RECT>> =
    std::sync::Mutex::new(None);
static ORIGINAL_SEC_TRAY_RECTS: std::sync::Mutex<
    Option<std::collections::HashMap<isize, windows::Win32::Foundation::RECT>>,
> = std::sync::Mutex::new(None);
static ORIGINAL_TASKBAR_STATE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static TASKBAR_OWNER_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static TASKBAR_OWNER_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

static TASKBAR_MARKER: OnceLock<PathBuf> = OnceLock::new();
static TASKBAR_WATCHDOG_STARTED: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// Point the crash-recovery marker at this user's app config dir (called from setup).
pub fn init_taskbar_marker(app: &tauri::AppHandle) {
    if let Ok(dir) = app.path().app_config_dir() {
        let _ = TASKBAR_MARKER.set(dir.join("taskbar_hidden.flag"));
    }
}

/// A separate Zenith process restores Explorer's taskbar when this process is
/// terminated without running Tauri's exit handlers.
pub fn start_taskbar_watchdog() -> std::io::Result<()> {
    let mut started = TASKBAR_WATCHDOG_STARTED
        .lock()
        .map_err(|_| std::io::Error::other("taskbar watchdog lock poisoned"))?;
    if *started {
        return Ok(());
    }
    let marker = TASKBAR_MARKER.get().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "taskbar marker path unavailable",
        )
    })?;
    if let Some(dir) = marker.parent() {
        std::fs::create_dir_all(dir)?;
    }
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new(std::env::current_exe()?)
        .arg("--taskbar-watchdog")
        .arg(std::process::id().to_string())
        .arg(marker)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    *started = true;
    Ok(())
}

pub fn run_taskbar_watchdog(parent_pid: u32, marker: PathBuf) {
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE,
    };
    // Only treat a missing PID as an already-exited parent. Access denied or
    // another wait failure must not restore the taskbar over a live Zenith.
    unsafe {
        match OpenProcess(PROCESS_SYNCHRONIZE, false, parent_pid) {
            Ok(parent) => {
                let result = WaitForSingleObject(parent, INFINITE);
                let _ = CloseHandle(parent);
                if result != WAIT_OBJECT_0 {
                    return;
                }
            }
            Err(_) if GetLastError() == ERROR_INVALID_PARAMETER => {}
            Err(_) => {
                return;
            }
        }
    }
    let _ = TASKBAR_MARKER.set(marker.clone());
    // Explorer can be restarting at the same time. Retry briefly, but never
    // act on a marker owned by a replacement Zenith process.
    for _ in 0..120 {
        if std::fs::read_to_string(&marker)
            .ok()
            .and_then(|contents| parse_marker_pid(&contents))
            != Some(parent_pid)
        {
            return;
        }
        restore_taskbar_after_crash();
        if !marker.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// True if a previous Zenith session died without restoring the native taskbar.
pub fn taskbar_marker_exists() -> bool {
    TASKBAR_MARKER.get().is_some_and(|p| p.exists())
}

/// The marker records the user's own taskbar state (`ABM_GETSTATE`) from
/// before Zenith forced auto-hide, so a crash can't lose it. Markers written by
/// older versions only contain "1" and carry no state.
fn marker_contents(
    original_state: i32,
    pid: u32,
    primary: Option<windows::Win32::Foundation::RECT>,
    secondaries: &std::collections::HashMap<isize, windows::Win32::Foundation::RECT>,
) -> String {
    let mut contents = format!("abstate={original_state}\npid={pid}\n");
    if let Some(rect) = primary {
        contents.push_str(&format!(
            "primary={},{},{},{}\n",
            rect.left, rect.top, rect.right, rect.bottom
        ));
    }
    // One line per secondary taskbar, keyed by its window, for every monitor.
    let mut secondaries: Vec<_> = secondaries.iter().collect();
    secondaries.sort_by_key(|(hwnd, _)| **hwnd);
    for (hwnd, rect) in secondaries {
        contents.push_str(&format!(
            "secondary={hwnd},{},{},{},{}\n",
            rect.left, rect.top, rect.right, rect.bottom
        ));
    }
    contents
}

fn parse_marker_state(contents: &str) -> Option<i32> {
    contents
        .lines()
        .next()?
        .strip_prefix("abstate=")?
        .parse()
        .ok()
}

fn parse_marker_pid(contents: &str) -> Option<u32> {
    contents
        .lines()
        .find_map(|line| line.strip_prefix("pid=")?.parse().ok())
}

fn parse_rect<'a>(
    mut parts: impl Iterator<Item = &'a str>,
) -> Option<windows::Win32::Foundation::RECT> {
    let mut next = || parts.next()?.parse::<i32>().ok();
    let rect = windows::Win32::Foundation::RECT {
        left: next()?,
        top: next()?,
        right: next()?,
        bottom: next()?,
    };
    parts.next().is_none().then_some(rect)
}

fn parse_marker_rect(contents: &str, key: &str) -> Option<windows::Win32::Foundation::RECT> {
    parse_rect(
        contents
            .lines()
            .find_map(|line| line.strip_prefix(key))?
            .split(','),
    )
}

fn parse_marker_secondaries(
    contents: &str,
) -> std::collections::HashMap<isize, windows::Win32::Foundation::RECT> {
    contents
        .lines()
        .filter_map(|line| {
            let mut parts = line.strip_prefix("secondary=")?.split(',');
            let hwnd = parts.next()?.parse::<isize>().ok()?;
            Some((hwnd, parse_rect(parts)?))
        })
        .collect()
}

/// Restores the native taskbar after a previous session died with it hidden.
/// The state saved in the marker becomes the original to restore; without it,
/// the current state would be captured instead, and that is Zenith's own
/// auto-hide.
pub fn restore_taskbar_after_crash() {
    let saved = TASKBAR_MARKER
        .get()
        .and_then(|p| std::fs::read_to_string(p).ok());
    if let Some(contents) = saved {
        if let Some(state) = parse_marker_state(&contents) {
            ORIGINAL_TASKBAR_STATE.store(state, std::sync::atomic::Ordering::Relaxed);
        }
        // An unplaced rectangle would park the taskbar in the screen's corner.
        if let Some(rect) = parse_marker_rect(&contents, "primary=").filter(is_placed_rect) {
            if let Ok(mut guard) = ORIGINAL_TRAY_RECT.lock() {
                *guard = Some(rect);
            }
        }
        let mut secondaries = parse_marker_secondaries(&contents);
        secondaries.retain(|_, rect| is_placed_rect(rect));
        if !secondaries.is_empty() {
            if let Ok(mut guard) = ORIGINAL_SEC_TRAY_RECTS.lock() {
                guard
                    .get_or_insert_with(std::collections::HashMap::new)
                    .extend(secondaries);
            }
        }
    }
    set_taskbar_visibility(true, true);
}

pub fn secondary_taskbar_windows() -> Vec<windows::Win32::Foundation::HWND> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameA};

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let windows = &mut *(lparam.0 as *mut Vec<HWND>);
        let mut class = [0u8; 64];
        let length = GetClassNameA(hwnd, &mut class);
        if &class[..length as usize] == b"Shell_SecondaryTrayWnd" {
            windows.push(hwnd);
        }
        BOOL(1)
    }

    let mut windows = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM(&mut windows as *mut Vec<HWND> as isize),
        );
    }
    windows
}

pub fn any_native_taskbar_visible() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowA, IsWindowVisible};
    unsafe {
        let primary = windows::core::PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8);
        let primary_vis = FindWindowA(primary, windows::core::PCSTR::null()).is_ok_and(|hwnd| {
            IsWindowVisible(hwnd).as_bool() || placed_taskbar_rect(hwnd).is_some()
        });

        primary_vis
            || secondary_taskbar_windows()
                .into_iter()
                .any(|hwnd| IsWindowVisible(hwnd).as_bool() || placed_taskbar_rect(hwnd).is_some())
    }
}

fn reset_taskbar_rects_after_shell_restart() {
    if let Ok(mut guard) = ORIGINAL_TRAY_RECT.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = ORIGINAL_SEC_TRAY_RECTS.lock() {
        *guard = None;
    }
}

/// Explorer can recreate the tray windows while Zenith remains active. A new
/// owner or primary HWND invalidates the saved tray rectangles; a DPI broadcast
/// with the same HWND must not discard them while the taskbar is parked offscreen.
pub fn refresh_taskbar_owner() -> bool {
    use std::sync::atomic::Ordering;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowA, GetWindowThreadProcessId};
    unsafe {
        let class = windows::core::PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8);
        let Ok(hwnd) = FindWindowA(class, windows::core::PCSTR::null()) else {
            return false;
        };
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        let previous = TASKBAR_OWNER_PID.swap(pid, Ordering::Relaxed);
        let previous_hwnd = TASKBAR_OWNER_HWND.swap(hwnd.0 as isize, Ordering::Relaxed);
        if (previous != 0 && previous != pid)
            || (previous_hwnd != 0 && previous_hwnd != hwnd.0 as isize)
        {
            reset_taskbar_rects_after_shell_restart();
            return true;
        }
        false
    }
}

/// A taskbar window's rectangle, if Explorer has placed it on screen. Right
/// after Explorer restarts, a new taskbar can still report an empty rectangle;
/// saving that would restore the taskbar to the screen's corner later, so it
/// is left unsaved and restoring asks Explorer for the position instead.
fn placed_taskbar_rect(
    hwnd: windows::Win32::Foundation::HWND,
) -> Option<windows::Win32::Foundation::RECT> {
    let mut rect = windows::Win32::Foundation::RECT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rect) }.ok()?;
    is_placed_rect(&rect).then_some(rect)
}

fn is_placed_rect(rect: &windows::Win32::Foundation::RECT) -> bool {
    rect.right > rect.left && rect.bottom > rect.top && rect.left > -9000 && rect.top > -9000
}

pub fn set_taskbar_visibility(visible: bool, always_on_top: bool) -> bool {
    // Delayed AppBar and tray callbacks cannot hide Windows' taskbar after the
    // dock has been disabled or while its tray is in use.
    if !visible
        && (!super::dock_enabled()
            || crate::state::TRAY_INTERACTION_ACTIVE.load(std::sync::atomic::Ordering::Relaxed))
    {
        return false;
    }
    refresh_taskbar_owner();
    unsafe {
        use windows::Win32::UI::Shell::{
            SHAppBarMessage, ABM_GETSTATE, ABM_GETTASKBARPOS, ABM_SETSTATE, APPBARDATA,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowA, GetWindowRect, IsWindowVisible, ShowWindow, SW_HIDE, SW_SHOW,
        };

        // Startup retries and display/AppBar handlers can still try to hide the
        // taskbar after shutdown restored it, leaving the user without one.
        if !visible && crate::state::SHUTTING_DOWN.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }

        let tray_class = windows::core::PCSTR(c"Shell_TrayWnd".as_ptr() as *const u8);
        let Ok(tray_hwnd) = FindWindowA(tray_class, windows::core::PCSTR::null()) else {
            return false;
        };
        // Every secondary taskbar, including third and later monitors.
        let secondary_trays = secondary_taskbar_windows();

        // Legacy crash markers did not save the original window rectangle.
        // Explorer's AppBar position can still recover it after Zenith moved the
        // taskbar window off-screen.
        if visible {
            if let Ok(mut guard) = ORIGINAL_TRAY_RECT.lock() {
                if guard.is_none() {
                    let mut position = APPBARDATA {
                        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                        hWnd: tray_hwnd,
                        ..Default::default()
                    };
                    if SHAppBarMessage(ABM_GETTASKBARPOS, &mut position) != 0
                        && is_placed_rect(&position.rc)
                    {
                        *guard = Some(position.rc);
                    }
                }
            }
        }

        if !visible {
            if let Ok(mut guard) = ORIGINAL_TRAY_RECT.lock() {
                if guard.is_none() {
                    *guard = placed_taskbar_rect(tray_hwnd);
                }
            }
            if let Ok(mut guard) = ORIGINAL_SEC_TRAY_RECTS.lock() {
                let rects = guard.get_or_insert_with(std::collections::HashMap::new);
                for hwnd in &secondary_trays {
                    if let Some(rect) = placed_taskbar_rect(*hwnd) {
                        rects.entry(hwnd.0 as isize).or_insert(rect);
                    }
                }
            }
        }

        // Save original taskbar state before modifying
        if ORIGINAL_TASKBAR_STATE.load(std::sync::atomic::Ordering::Relaxed) == -1 {
            let mut get_abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: tray_hwnd,
                ..Default::default()
            };
            let original_state = SHAppBarMessage(ABM_GETSTATE, &mut get_abd);
            ORIGINAL_TASKBAR_STATE
                .store(original_state as i32, std::sync::atomic::Ordering::Relaxed);
        }

        // Persist the original state and placement before hiding. The watchdog
        // restores it if this process is force-killed, and startup is a fallback.
        // Written after the original state is known, so the marker can carry it.
        if !visible {
            if start_taskbar_watchdog().is_err() {
                return false;
            }
            let Some(p) = TASKBAR_MARKER.get() else {
                return false;
            };
            let original = ORIGINAL_TASKBAR_STATE.load(std::sync::atomic::Ordering::Relaxed);
            let primary = ORIGINAL_TRAY_RECT.lock().ok().and_then(|guard| *guard);
            let secondaries = ORIGINAL_SEC_TRAY_RECTS
                .lock()
                .ok()
                .and_then(|guard| guard.clone())
                .unwrap_or_default();
            let contents = marker_contents(original, std::process::id(), primary, &secondaries);
            let existing = std::fs::read_to_string(p).ok();
            // Never take over a marker that another Zenith process owns.
            if (existing.is_some() || p.exists())
                && existing.as_deref().and_then(parse_marker_pid) != Some(std::process::id())
            {
                return false;
            }
            // Rewritten when a monitor added since the last hide brings another
            // taskbar, so the watchdog can restore it as well.
            if existing.as_deref() != Some(contents.as_str()) {
                use std::io::Write;
                let written = std::fs::File::create(p).and_then(|mut file| {
                    file.write_all(contents.as_bytes())?;
                    file.sync_all()
                });
                if written.is_err() {
                    return false;
                }
            }
        }

        let state_val = if visible {
            let orig = ORIGINAL_TASKBAR_STATE.load(std::sync::atomic::Ordering::Relaxed);
            if orig != -1 {
                orig as isize
            } else {
                if always_on_top {
                    2
                } else {
                    1
                }
            }
        } else {
            1 // Force Auto-hide when hiding
        };

        // 1. Set the taskbar state (Auto-hide or Always-on-top)
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: tray_hwnd,
            lParam: windows::Win32::Foundation::LPARAM(state_val),
            ..Default::default()
        };
        SHAppBarMessage(ABM_SETSTATE, &mut abd);

        // 2. Control visibility of the primary taskbar
        let mut primary_positioned = true;
        {
            use windows::Win32::UI::WindowsAndMessaging::{
                GetWindowLongA, SetLayeredWindowAttributes, SetWindowLongA, SetWindowPos,
                GWL_EXSTYLE, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_LAYERED,
                WS_EX_TRANSPARENT,
            };
            if visible {
                // Revert any lingering WS_EX_LAYERED / WS_EX_TRANSPARENT left by
                // open_system_tray if the user quit before the tray thread cleaned up.
                let ex = GetWindowLongA(tray_hwnd, GWL_EXSTYLE);
                let cleaned = ex & !(WS_EX_LAYERED.0 as i32) & !(WS_EX_TRANSPARENT.0 as i32);
                if cleaned != ex {
                    let _ = SetLayeredWindowAttributes(
                        tray_hwnd,
                        windows::Win32::Foundation::COLORREF(0),
                        255,
                        LWA_ALPHA,
                    );
                    let _ = SetWindowLongA(tray_hwnd, GWL_EXSTYLE, cleaned);
                }
                if let Ok(guard) = ORIGINAL_TRAY_RECT.lock() {
                    if let Some(rect) = *guard {
                        primary_positioned = SetWindowPos(
                            tray_hwnd,
                            None,
                            rect.left,
                            rect.top,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        )
                        .is_ok();
                    }
                }
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(tray_hwnd, true);
                let _ = ShowWindow(tray_hwnd, SW_SHOW);
            } else {
                if let Ok(mut guard) = ORIGINAL_TRAY_RECT.lock() {
                    if guard.is_none() {
                        *guard = placed_taskbar_rect(tray_hwnd);
                    }
                }
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(tray_hwnd, false);
                let _ = ShowWindow(tray_hwnd, SW_HIDE);
                // Move it far off-screen to prevent any "thin line" artifacts or flashes
                let _ = SetWindowPos(
                    tray_hwnd,
                    None,
                    -10000,
                    -10000,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }

        // 3. Control every secondary taskbar (multi-monitor)
        let mut secondary_positioned = true;
        for &secondary_tray_hwnd in &secondary_trays {
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
            };
            if visible {
                let saved = ORIGINAL_SEC_TRAY_RECTS.lock().ok().and_then(|guard| {
                    guard
                        .as_ref()
                        .and_then(|rects| rects.get(&(secondary_tray_hwnd.0 as isize)).copied())
                });
                if let Some(rect) = saved {
                    secondary_positioned &= SetWindowPos(
                        secondary_tray_hwnd,
                        None,
                        rect.left,
                        rect.top,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                    .is_ok();
                }
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                    secondary_tray_hwnd,
                    true,
                );
                let _ = ShowWindow(secondary_tray_hwnd, SW_SHOW);
            } else {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                    secondary_tray_hwnd,
                    false,
                );
                let _ = ShowWindow(secondary_tray_hwnd, SW_HIDE);
                let _ = SetWindowPos(
                    secondary_tray_hwnd,
                    None,
                    -10000,
                    -10000,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        let on_screen = |hwnd| {
            let mut rect = windows::Win32::Foundation::RECT::default();
            GetWindowRect(hwnd, &mut rect).is_ok() && rect.left > -9000 && rect.top > -9000
        };
        let primary_matches = primary_positioned
            && IsWindowVisible(tray_hwnd).as_bool() == visible
            && (!visible || on_screen(tray_hwnd));
        let secondary_matches = secondary_positioned
            && secondary_trays.iter().all(|&hwnd| {
                IsWindowVisible(hwnd).as_bool() == visible && (!visible || on_screen(hwnd))
            });
        if visible && primary_matches && secondary_matches {
            if let Some(p) = TASKBAR_MARKER.get() {
                if p.exists() && std::fs::remove_file(p).is_err() {
                    return false;
                }
            }
            // Restored taskbars no longer need their saved placement.
            if let Ok(mut guard) = ORIGINAL_SEC_TRAY_RECTS.lock() {
                if let Some(rects) = guard.as_mut() {
                    for hwnd in &secondary_trays {
                        rects.remove(&(hwnd.0 as isize));
                    }
                }
            }
        }
        primary_matches && secondary_matches
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_placed_rect, marker_contents, parse_marker_pid, parse_marker_rect,
        parse_marker_secondaries, parse_marker_state,
    };
    use std::collections::HashMap;

    #[test]
    fn taskbar_marker_round_trips_the_original_state() {
        for state in [0, 1, 2, 3] {
            let rect = windows::Win32::Foundation::RECT {
                left: 12,
                top: 34,
                right: 1234,
                bottom: 56,
            };
            let contents = marker_contents(state, 1234, Some(rect), &HashMap::new());
            assert_eq!(parse_marker_state(&contents), Some(state));
            assert_eq!(parse_marker_pid(&contents), Some(1234));
            assert_eq!(parse_marker_rect(&contents, "primary="), Some(rect));
            assert!(parse_marker_secondaries(&contents).is_empty());
        }
    }

    #[test]
    fn taskbar_marker_round_trips_every_secondary_taskbar() {
        let rect = |left, top| windows::Win32::Foundation::RECT {
            left,
            top,
            right: left + 1920,
            bottom: top + 48,
        };
        let secondaries = HashMap::from([(0x1010, rect(1920, 1032)), (0x2020, rect(-1920, 1032))]);
        let contents = marker_contents(1, 7, None, &secondaries);
        assert_eq!(parse_marker_rect(&contents, "primary="), None);
        assert_eq!(parse_marker_secondaries(&contents), secondaries);
        // A damaged line is skipped without losing the others.
        let damaged = format!("{contents}secondary=99,1,2,3\nsecondary=x,1,2,3,4\n");
        assert_eq!(parse_marker_secondaries(&damaged), secondaries);
    }

    #[test]
    fn legacy_and_damaged_markers_carry_no_state() {
        // Older versions wrote a bare "1": it must not be read as auto-hide.
        assert_eq!(parse_marker_state("1"), None);
        assert_eq!(parse_marker_state(""), None);
        assert_eq!(parse_marker_state("abstate="), None);
        assert_eq!(parse_marker_state("abstate=x"), None);
        assert_eq!(parse_marker_state("abstate=2\r\n"), Some(2));
        assert_eq!(parse_marker_pid("abstate=2\r\n"), None);
        assert_eq!(parse_marker_rect("primary=1,2,3", "primary="), None);
    }

    #[test]
    fn unplaced_taskbar_rects_are_not_restored() {
        let rect = |left, top, right, bottom| windows::Win32::Foundation::RECT {
            left,
            top,
            right,
            bottom,
        };
        assert!(is_placed_rect(&rect(0, 1020, 1920, 1080)));
        assert!(is_placed_rect(&rect(-1920, 1032, 0, 1080)));
        // A taskbar Explorer hasn't placed yet, and one Zenith parked off-screen.
        assert!(!is_placed_rect(&rect(0, 0, 0, 0)));
        assert!(!is_placed_rect(&rect(-10000, -10000, -8080, -9952)));
    }
}
