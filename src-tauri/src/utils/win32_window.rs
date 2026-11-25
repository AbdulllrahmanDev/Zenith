use windows::Win32::Foundation::HWND;

/// True when the window's client area covers its monitor and it is not a
/// standard (captioned) maximized window — i.e. a real fullscreen window.
pub fn is_window_fullscreen(hwnd: HWND) -> bool {
    unsafe {
        use windows::Win32::Foundation::{POINT, RECT};
        use windows::Win32::Graphics::Gdi::{
            ClientToScreen, GetMonitorInfoA, MonitorFromWindow, MONITORINFO,
            MONITOR_DEFAULTTONEAREST,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClientRect, GetWindowLongW, IsZoomed, GWL_STYLE, WS_CAPTION, WS_MAXIMIZE,
        };

        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_invalid() {
            return false;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoA(monitor, &mut info).as_bool() {
            return false;
        }
        let screen = info.rcMonitor;

        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client).is_err() {
            return false;
        }
        let mut top_left = POINT {
            x: client.left,
            y: client.top,
        };
        let mut bottom_right = POINT {
            x: client.right,
            y: client.bottom,
        };
        let _ = ClientToScreen(hwnd, &mut top_left);
        let _ = ClientToScreen(hwnd, &mut bottom_right);

        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let is_maximized_standard = (IsZoomed(hwnd).as_bool() || (style & WS_MAXIMIZE.0) != 0)
            && (style & WS_CAPTION.0) != 0;

        let client_fullscreen = top_left.x <= screen.left
            && top_left.y <= screen.top
            && bottom_right.x >= screen.right
            && bottom_right.y >= screen.bottom;
        client_fullscreen && !is_maximized_standard
    }
}

pub fn get_hwnd_monitor_id(hwnd: HWND) -> Option<String> {
    unsafe {
        use windows::Win32::Graphics::Gdi::{
            GetMonitorInfoA, MonitorFromWindow, MONITORINFOEXA, MONITOR_DEFAULTTONEAREST,
        };
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_invalid() {
            return None;
        }
        let mut info = MONITORINFOEXA::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXA>() as u32;
        if GetMonitorInfoA(monitor, &mut info as *mut _ as *mut _).as_bool() {
            std::ffi::CStr::from_ptr(info.szDevice.as_ptr())
                .to_str()
                .ok()
                .map(|s| s.to_string())
        } else {
            Some(format!("monitor-{}", monitor.0 as usize))
        }
    }
}

pub fn get_target_monitor(app: &tauri::AppHandle, key: &str) -> Option<tauri::Monitor> {
    let chosen_display = super::get_setting_str(app, key);
    if let Ok(monitors) = app.available_monitors() {
        if let Some(target_id) = chosen_display {
            if target_id != "all" && target_id != "primary" && !target_id.is_empty() {
                for (idx, m) in monitors.iter().enumerate() {
                    let fallback_id = format!("display-{}", idx + 1);
                    if m.name() == Some(&target_id)
                        || fallback_id == target_id
                        || m.name()
                            .map(|n| n.eq_ignore_ascii_case(&target_id))
                            .unwrap_or(false)
                    {
                        return Some(m.clone());
                    }
                }
            }
        }
    }
    app.primary_monitor().ok().flatten()
}

/// Reads the `System.AppUserModel.ID` shell property of a window.
///
/// This is the same identity the taskbar uses to group windows: for Store/UWP
/// apps it is the package AppUserModelID, for installed browser web apps it is
/// the browser's web app id. Unlike the process command line it is always
/// available on the window itself.
pub fn get_window_app_user_model_id(hwnd: HWND) -> Option<String> {
    get_window_string_property(hwnd, 5)
}

/// Reads the `System.AppUserModel.RelaunchCommand` shell property of a window:
/// the command the taskbar pins and relaunches for it. Apps whose UI window is
/// owned by a helper process set it to their real executable (Steam's window
/// belongs to steamwebhelper.exe but relaunches Steam.exe).
pub fn get_window_relaunch_command(hwnd: HWND) -> Option<String> {
    get_window_string_property(hwnd, 2)
}

/// The executable named by a relaunch command, when the command is a bare,
/// existing `.exe` path without arguments. Commands with arguments (browser
/// profiles, launchers) are not an app identity and are ignored.
pub fn relaunch_executable(command: &str) -> Option<String> {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => {
            let end = rest.find('"')?;
            if !rest[end + 1..].trim().is_empty() {
                return None;
            }
            &rest[..end]
        }
        None => command,
    };
    if !exe.to_lowercase().ends_with(".exe") || !std::path::Path::new(exe).is_file() {
        return None;
    }
    Some(exe.to_string())
}

/// Package AppUserModelID of a packaged process, which the taskbar uses when
/// the window itself carries none (Snipping Tool's `XamlWindow`).
pub unsafe fn process_app_user_model_id(
    process: windows::Win32::Foundation::HANDLE,
) -> Option<String> {
    use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    let status = GetApplicationUserModelId(
        process,
        &mut len,
        Some(windows::core::PWSTR(buf.as_mut_ptr())),
    );
    if status.0 != 0 || len == 0 {
        return None;
    }
    let text = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]);
    Some(text.trim().to_string()).filter(|s| !s.is_empty())
}

fn get_window_string_property(hwnd: HWND, pid: u32) -> Option<String> {
    unsafe {
        use windows::Win32::Foundation::PROPERTYKEY;
        use windows::Win32::System::Com::StructuredStorage::{
            PropVariantClear, PropVariantToStringAlloc,
        };
        use windows::Win32::UI::Shell::PropertiesSystem::{
            IPropertyStore, SHGetPropertyStoreForWindow,
        };

        const PKEY_APP_USER_MODEL: PROPERTYKEY = PROPERTYKEY {
            fmtid: windows::core::GUID {
                data1: 0x9F4C2855,
                data2: 0x9F79,
                data3: 0x4B39,
                data4: [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
            },
            pid: 0,
        };
        let key = PROPERTYKEY {
            pid,
            ..PKEY_APP_USER_MODEL
        };

        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let mut prop = store.GetValue(&key).ok()?;
        let result = PropVariantToStringAlloc(&prop).ok().map(|pwstr| {
            let value = String::from_utf16_lossy(pwstr.as_wide()).trim().to_string();
            windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as _));
            value
        });
        let _ = PropVariantClear(&mut prop);
        result.filter(|s| !s.is_empty())
    }
}

/// Makes a window click-through or not by its WS_EX_TRANSPARENT bit alone,
/// keeping WS_EX_LAYERED set in both states.
///
/// tao's `set_ignore_cursor_events` sets both bits when ignoring and clears
/// both otherwise. A window with a region (window_region.rs) that isn't
/// layered loses its transparency: its clear pixels inside the region paint
/// opaque. Writes only when the style differs, so it can be called on every
/// cursor update, which also restores the bits if tao rewrites the extended
/// style (it does on its own flag changes, such as show and hide). Returns
/// whether it changed anything.
pub fn set_click_through(hwnd: HWND, ignore: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    };
    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let wanted = click_through_style(current, ignore);
        if wanted == current {
            return false;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted as isize);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        true
    }
}

/// The extended style with WS_EX_LAYERED set and WS_EX_TRANSPARENT set only
/// when ignoring input, every other bit kept.
fn click_through_style(style: u32, ignore: bool) -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::{
        WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    let base = (style | WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
    if ignore {
        base | WS_EX_TRANSPARENT.0
    } else {
        base & !WS_EX_TRANSPARENT.0
    }
}

/// Re-assert HWND_TOPMOST without activating the window.
///
/// Tauri's `set_always_on_top(true)` calls `SetWindowPos(HWND_TOPMOST)` without
/// `SWP_NOACTIVATE`, which causes Windows to send `WM_ACTIVATE` to the WebView2 window.
/// This activation message makes the WebView compositor briefly blank/hide the window,
/// and can also strip the `WS_EX_NOACTIVATE` extended style.
///
/// This helper uses the raw Win32 call with the correct flags and re-stamps
/// `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` to prevent both problems.
pub fn re_assert_topmost(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSENDCHANGING, SWP_NOSIZE, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW,
        };
        // Set topmost without activating or notifying the window
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
        );
        // Re-stamp NOACTIVATE + TOOLWINDOW — HWND_TOPMOST can cause these to be reset
        // by the shell on some Windows builds
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
        let new_ex = ex | WS_EX_NOACTIVATE.0 as usize | WS_EX_TOOLWINDOW.0 as usize;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
    }
}

/// Captures an HWND to a base64-encoded PNG thumbnail, scaling it down if it exceeds max_width x max_height.
pub fn capture_hwnd_to_base64(hwnd: HWND, max_width: u32, max_height: u32) -> Option<String> {
    unsafe {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
            ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowPlacement, IsWindow, WINDOWPLACEMENT,
        };
        #[link(name = "user32")]
        extern "system" {
            pub fn PrintWindow(hwnd: HWND, hdcBlt: HDC, nFlags: u32) -> i32;
        }

        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }

        let mut rect = RECT::default();
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if rect.right == 0
            && rect.bottom == 0
            && windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rect).is_err()
        {
            return None;
        }
        let mut width = rect.right - rect.left;
        let mut height = rect.bottom - rect.top;
        if width <= 10 || height <= 10 {
            let mut wp = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if GetWindowPlacement(hwnd, &mut wp).is_ok() {
                width = wp.rcNormalPosition.right - wp.rcNormalPosition.left;
                height = wp.rcNormalPosition.bottom - wp.rcNormalPosition.top;
            }
        }
        if width <= 100 || height <= 100 || width > 7680 || height > 4320 {
            return None;
        }

        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let hbm_mem = CreateCompatibleBitmap(hdc_screen, width, height);
        let h_old = SelectObject(hdc_mem, hbm_mem.into());
        let success = PrintWindow(hwnd, hdc_mem, 2);

        let mut result = None;
        if success != 0 {
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [windows::Win32::Graphics::Gdi::RGBQUAD::default(); 1],
            };
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            if GetDIBits(
                hdc_mem,
                hbm_mem,
                0,
                height as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            ) != 0
            {
                for chunk in pixels.as_chunks_mut::<4>().0 {
                    let b = chunk[0];
                    let r = chunk[2];
                    chunk[0] = r;
                    chunk[2] = b;
                    chunk[3] = 255;
                }
                if let Ok(Some(png_base64)) =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if let Some(mut img) =
                            image::RgbaImage::from_raw(width as u32, height as u32, pixels)
                        {
                            if img.width() > max_width || img.height() > max_height {
                                let dyn_img = image::DynamicImage::ImageRgba8(img);
                                img = dyn_img
                                    .resize(
                                        max_width,
                                        max_height,
                                        image::imageops::FilterType::Triangle,
                                    )
                                    .into_rgba8();
                            }
                            let mut buf = std::io::Cursor::new(Vec::new());
                            if image::write_buffer_with_format(
                                &mut buf,
                                &img,
                                img.width(),
                                img.height(),
                                image::ColorType::Rgba8,
                                image::ImageFormat::Png,
                            )
                            .is_ok()
                            {
                                use base64::Engine;
                                let b64 = base64::engine::general_purpose::STANDARD
                                    .encode(buf.into_inner());
                                return Some(format!("data:image/png;base64,{}", b64));
                            }
                        }
                        None
                    }))
                {
                    result = Some(png_base64);
                }
            }
        }
        SelectObject(hdc_mem, h_old);
        let _ = DeleteObject(hbm_mem.into());
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);

        result
    }
}

#[cfg(test)]
mod tests {
    use super::{click_through_style, relaunch_executable};

    #[test]
    fn relaunch_identity_requires_an_existing_executable_without_arguments() {
        let exe = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert_eq!(relaunch_executable(&exe), Some(exe.clone()));
        assert_eq!(
            relaunch_executable(&format!("\"{exe}\"")),
            Some(exe.clone())
        );
        assert_eq!(
            relaunch_executable(&format!("\"{exe}\" --profile-directory=Default")),
            None
        );
        assert_eq!(relaunch_executable(&format!("{exe} --argument")), None);
        assert_eq!(relaunch_executable("C:\\does\\not\\exist.exe"), None);
        assert_eq!(relaunch_executable(""), None);
    }

    #[test]
    fn click_through_keeps_the_window_layered() {
        const LAYERED: u32 = 0x0008_0000;
        const TRANSPARENT: u32 = 0x0000_0020;
        const NOACTIVATE: u32 = 0x0800_0000;
        const TOOLWINDOW: u32 = 0x0000_0080;
        // tao's interactive style: neither bit. Taking clicks adds layered.
        assert_eq!(
            click_through_style(NOACTIVATE, false),
            NOACTIVATE | LAYERED | TOOLWINDOW
        );
        // Click-through adds both; other bits are kept.
        assert_eq!(
            click_through_style(NOACTIVATE, true),
            NOACTIVATE | LAYERED | TOOLWINDOW | TRANSPARENT
        );
        // Back to taking clicks drops only the transparent bit.
        assert_eq!(
            click_through_style(NOACTIVATE | LAYERED | TRANSPARENT, false),
            NOACTIVATE | LAYERED | TOOLWINDOW
        );
    }
}
