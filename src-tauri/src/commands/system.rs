use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, Window};

use crate::state::*;
use crate::types::{
    BrightnessChangeEvent, VolumeChangeEvent, WifiStatus,
};
use std::collections::HashMap;
#[allow(unused_imports)]
use super::{window::*, apps::*, overlay::*, audio::*, integrations::*};

pub fn persist_setting_and_emit(
    app: &AppHandle,
    key: String,
    value: serde_json::Value,
) -> Result<HashMap<String, serde_json::Value>, String> {
    let path = app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("settings.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut settings = crate::utils::save_setting_file(&path, key.clone(), value.clone())?;

    let alt_key = if let Some(rest) = key.strip_prefix("zenith-") {
        Some(format!("bloom-{rest}"))
    } else {
        key.strip_prefix("bloom-").map(|rest| format!("zenith-{rest}"))
    };

    // If an alternate prefix key already exists in settings, keep it synchronized
    if let Some(ref alt) = alt_key {
        if settings.contains_key(alt) {
            settings = crate::utils::save_setting_file(&path, alt.clone(), value.clone()).unwrap_or(settings);
        }
    }

    // Broadcast so all windows sync (using the new value for both keys to avoid stale overrides)
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "key": &key, "value": &value }),
    );
    if let Some(ref alt) = alt_key {
        let _ = app.emit(
            "settings-changed",
            serde_json::json!({ "key": alt, "value": &value }),
        );
    }

    Ok(settings)
}

#[tauri::command]
pub fn save_setting(app: AppHandle, key: String, value: serde_json::Value) -> Result<(), String> {
    let settings = persist_setting_and_emit(&app, key.clone(), value.clone())?;
    if let Ok(dir) = app.path().app_config_dir() {
        crate::diagnostics::rotate_auto_backup(&dir.join("settings.json"));
    }

    if key == "zenith-language" || key == "bloom-language" {
        apply_language(&app, value.as_str());
    } else if key == "zenith-scale"
        || key == "bloom-scale"
        || key == "zenith-notch-floating"
        || key == "zenith-notch-fixed-wings"
        || key == "zenith-dock-full-width"
        || key == "zenith-dock-fixed-wings"
        || key == "zenith-dock-adaptive"
        || key == "zenith-dock-scale"
        || key == "zenith-dock-icon-size"
        || key == "zenith-dock-floating"
        || key == "zenith-dock-bottom-offset"
    {
        re_register_appbars(&app, &settings);
    } else if key == "zenith-notch-mode" || key == "bloom-notch-mode" {
        let mode_val = settings
            .get("zenith-notch-mode")
            .or_else(|| settings.get("bloom-notch-mode"))
            .and_then(|v| v.as_str());
        let reserve = crate::services::notch_mode_reserves_work_area(mode_val);
        let app_clone = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            crate::services::apply_main_appbar_mode(&app_clone, reserve);
        });
    } else if key == "zenith-dock-mode" || key == "bloom-dock-mode" {
        let is_fixed = settings
            .get("zenith-dock-mode")
            .or_else(|| settings.get("bloom-dock-mode"))
            .and_then(|v| v.as_str())
            == Some("fixed");
        let app_clone = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if is_fixed && crate::utils::dock_enabled() {
                crate::services::register_all_dock_appbars(&app_clone);
            } else {
                crate::services::unregister_all_dock_appbars(&app_clone);
            }
        });
    } else if key == "zenith-dock-position" {
        crate::services::unregister_all_dock_appbars(&app);
        reposition_displays(app.clone());
        re_register_appbars(&app, &settings);
    } else if key == "zenith-notch-display"
        || key == "bloom-notch-display"
        || key == "zenith-dock-display"
        || key == "bloom-dock-display"
    {
        if let Some(main_win) = app.get_webview_window("main") {
            if let Ok(hwnd) = main_win.hwnd() {
                crate::services::unregister_appbar_native(hwnd);
                crate::state::MAIN_APPBAR_REGISTERED.store(false, std::sync::atomic::Ordering::Relaxed);
            }
        }
        reposition_displays(app.clone());
        re_register_appbars(&app, &settings);
    } else if key == "zenith-translator-enabled" || key.starts_with("zenith-translator-hotkey-") {
        crate::translator::sync_hotkeys_from_settings(&app);
    } else if key.starts_with("zenith-notifications-") || key.starts_with("bloom-notifications-") {
        crate::notifications::sync_notifications_settings_from_map(&settings);
    } else if key.starts_with("zenith-mouse-") {
        crate::services::refresh_mouse_hook_config(&app);
    } else if key.starts_with("zenith-voice-") {
        crate::voice::sync_hotkey_from_settings(&app);
    } else if key == "zenith-converter-explorer-menu" {
        crate::converter::sync_explorer_menu_from_settings(&app);
    } else if key.starts_with("zenith-converter-") {
        crate::converter::sync_trigger_config_from_settings(&app);
    }
    Ok(())
}

#[tauri::command]
pub fn load_settings(app: AppHandle) -> Result<HashMap<String, serde_json::Value>, String> {
    let path = match app.path().app_config_dir() {
        Ok(p) => p.join("settings.json"),
        Err(_) => return Ok(HashMap::new()),
    };
    crate::utils::read_settings_file(&path)
}

/// Whether settings.json exists and parses, which load_settings can't tell
/// apart from a missing file since both load as an empty map.
#[tauri::command]
pub fn settings_file_readable(app: AppHandle) -> bool {
    app.path().app_config_dir().ok().is_some_and(|dir| {
        let path = dir.join("settings.json");
        path.exists() && crate::utils::read_settings_file(&path).is_ok()
    })
}

#[tauri::command]
pub async fn capture_window_thumbnail(
    hwnd: isize,
    max_width: u32,
    max_height: u32,
) -> Result<Option<(String, i64)>, String> {
    tauri::async_runtime::spawn_blocking(move || unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow};

        let hwnd = HWND(hwnd as *mut _);
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }

        let hwnd_key = hwnd.0 as isize;
        let is_minimized = IsIconic(hwnd).as_bool();

        let mut focus_time = 0i64;
        if let Some(map) = crate::state::FOCUS_TIMESTAMPS.get() {
            if let Ok(guard) = map.lock() {
                focus_time = guard.get(&hwnd_key).copied().unwrap_or(0);
            }
        }

        if is_minimized {
            // Never restore a minimized window to capture it: that briefly
            // un-minimizes it on screen. Thumbnails are kept warm by the
            // minimize/focus window hooks, so minimized windows normally have
            // a cached image already; without one we simply show no preview.
            let cached_img = if let Some(cache) = crate::state::THUMBNAIL_CACHE.get() {
                cache
                    .lock()
                    .ok()
                    .and_then(|g| g.get(&hwnd_key).map(|(img, _)| img.clone()))
            } else {
                None
            };
            return cached_img.map(|img| (img, focus_time));
        }

        let result = crate::utils::capture_hwnd_to_base64(hwnd, max_width, max_height);

        if let Some(ref img) = result {
            crate::services::cache_thumbnail(hwnd_key, img.clone());
        }

        result.map(|img| (img, focus_time))
    })
    .await
    .map_err(|e| e.to_string())
}

// ── Radio helpers — Windows Runtime Windows.Devices.Radios ───────────────────
// Replaces PowerShell -ExecutionPolicy Bypass scripts for WiFi/Bluetooth state.

pub(super) fn get_radio_state_sync(kind: windows::Devices::Radios::RadioKind) -> Result<bool, String> {
    use windows::Devices::Radios::{Radio, RadioState};
    let _com = crate::utils::ComGuard::new_mta();
    let radios = Radio::GetRadiosAsync()
        .and_then(|op| op.get())
        .map_err(|e| e.to_string())?;
    for i in 0..radios.Size().unwrap_or(0) {
        if let Ok(radio) = radios.GetAt(i) {
            if radio.Kind().ok() == Some(kind) {
                return Ok(radio.State().ok() == Some(RadioState::On));
            }
        }
    }
    Ok(false)
}

const RADIO_OP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(6);

pub(super) fn set_radio_state_sync(
    kind: windows::Devices::Radios::RadioKind,
    enabled: bool,
) -> Result<(), String> {
    use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioState};
    let _com = crate::utils::ComGuard::new_mta();
    let radios = Radio::GetRadiosAsync()
        .and_then(|op| op.get())
        .map_err(|e| e.to_string())?;
    let target = if enabled {
        RadioState::On
    } else {
        RadioState::Off
    };
    let mut found = false;
    let mut last_error: Option<String> = None;
    for i in 0..radios.Size().unwrap_or(0) {
        let Ok(radio) = radios.GetAt(i) else {
            continue;
        };
        if radio.Kind().ok() != Some(kind) {
            continue;
        }
        found = true;
        if radio.State().ok() == Some(target) {
            return Ok(());
        }
        match radio.SetStateAsync(target).and_then(|op| op.get()) {
            Ok(RadioAccessStatus::Allowed) => return Ok(()),
            Ok(status) => {
                last_error = Some(format!("Failed to set radio state ({status:?})"));
            }
            Err(e) => {
                last_error = Some(format!("Failed to change radio state: {e}"));
            }
        }
    }
    if found {
        Err(last_error.unwrap_or_else(|| format!("Failed to set radio state ({kind:?})")))
    } else {
        Err(format!("Requested radio ({kind:?}) not found"))
    }
}

/// Live volume and mute state of the default render endpoint, also refreshing
/// the cached volume state. The system worker only emits `volume-change`
/// when the value differs from its last poll, and its first poll happens before
/// the overlay webview can register listeners, so HUDs must seed themselves
/// with this instead of the cached default.
#[tauri::command]
pub async fn get_volume_state() -> Result<VolumeChangeEvent, String> {
    tauri::async_runtime::spawn_blocking(|| unsafe {
        use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
        use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator};
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

        let _com = crate::utils::ComGuard::new_mta();
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(
            &windows::Win32::Media::Audio::MMDeviceEnumerator,
            None,
            CLSCTX_ALL,
        )
        .map_err(|e| e.to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| e.to_string())?;
        let endpoint: IAudioEndpointVolume = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| e.to_string())?;
        let volume = endpoint
            .GetMasterVolumeLevelScalar()
            .map_err(|e| e.to_string())?;
        let is_muted = endpoint.GetMute().map(|m| m.as_bool()).unwrap_or(false);
        CURRENT_VOLUME.store((volume * 100.0) as u32, Ordering::Relaxed);
        Ok(VolumeChangeEvent { volume, is_muted })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn get_brightness() -> u32 {
    crate::state::CURRENT_BRIGHTNESS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Wi-Fi radio and association state, so the notch quick settings tile can show
/// Off / On / the connected network. The radio state alone only says Wi-Fi is
/// on, so the WLAN API supplies the association.
#[tauri::command]
pub async fn get_wifi_status() -> Result<WifiStatus, String> {
    tauri::async_runtime::spawn_blocking(|| -> Result<WifiStatus, String> {
        let enabled = get_radio_state_sync(windows::Devices::Radios::RadioKind::WiFi)?;
        let ssid = if enabled {
            crate::wifi::connected_ssid()
        } else {
            None
        };
        Ok(WifiStatus {
            enabled,
            connected: ssid.is_some(),
            ssid,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_wifi_state(enabled: bool) -> Result<(), String> {
    tokio::time::timeout(
        RADIO_OP_TIMEOUT,
        tauri::async_runtime::spawn_blocking(move || {
            set_radio_state_sync(windows::Devices::Radios::RadioKind::WiFi, enabled)
        }),
    )
    .await
    .map_err(|_| "timeout".to_string())?
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_bluetooth_state() -> Result<bool, String> {
    tokio::time::timeout(
        RADIO_OP_TIMEOUT,
        tauri::async_runtime::spawn_blocking(|| {
            get_radio_state_sync(windows::Devices::Radios::RadioKind::Bluetooth)
        }),
    )
    .await
    .map_err(|_| "timeout".to_string())?
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_bluetooth_state(enabled: bool) -> Result<(), String> {
    tokio::time::timeout(
        RADIO_OP_TIMEOUT,
        tauri::async_runtime::spawn_blocking(move || {
            set_radio_state_sync(windows::Devices::Radios::RadioKind::Bluetooth, enabled)
        }),
    )
    .await
    .map_err(|_| "timeout".to_string())?
    .map_err(|e| e.to_string())?
}

// Settings openers — use ShellExecuteA directly instead of spawning powershell

#[tauri::command]
pub fn open_bluetooth_settings() {
    unsafe {
        use windows::Win32::UI::Shell::ShellExecuteA;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let _ = ShellExecuteA(
            None,
            windows::core::PCSTR(c"open".as_ptr() as *const u8),
            windows::core::PCSTR(c"ms-settings:bluetooth".as_ptr() as *const u8),
            windows::core::PCSTR::null(),
            windows::core::PCSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[tauri::command]
pub fn set_brightness(app: AppHandle, brightness: u32) {
    let val = brightness.min(100);
    crate::state::CURRENT_BRIGHTNESS.store(val, Ordering::Relaxed);
    crate::state::LAST_BRIGHTNESS_CHANGE.store(crate::utils::get_now_ms(), Ordering::Relaxed);
    let _ = app.emit(
        "brightness-change",
        BrightnessChangeEvent { brightness: val },
    );
    if let Some(tx) = crate::state::BRIGHTNESS_SENDER.get() {
        let _ = tx.send(val);
    }
}

#[tauri::command]
pub async fn get_battery_saver_state() -> Result<bool, String> {
    // Uses Windows Runtime PowerManager — no PowerShell required.
    tauri::async_runtime::spawn_blocking(|| {
        let _com = crate::utils::ComGuard::new_mta();
        use windows::System::Power::{EnergySaverStatus, PowerManager};
        match PowerManager::EnergySaverStatus() {
            Ok(status) => Ok(status == EnergySaverStatus::On),
            Err(_) => Ok(false), // No battery / not supported on this device
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn open_battery_saver_settings() {
    unsafe {
        use windows::Win32::UI::Shell::ShellExecuteA;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let _ = ShellExecuteA(
            None,
            windows::core::PCSTR(c"open".as_ptr() as *const u8),
            windows::core::PCSTR(c"ms-settings:batterysaver".as_ptr() as *const u8),
            windows::core::PCSTR::null(),
            windows::core::PCSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

static KEEP_AWAKE_ENABLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static KEEP_AWAKE_TX: std::sync::OnceLock<std::sync::mpsc::Sender<bool>> =
    std::sync::OnceLock::new();

pub fn set_keep_awake_native(enabled: bool) {
    KEEP_AWAKE_ENABLED.store(enabled, std::sync::atomic::Ordering::Relaxed);
    let tx = KEEP_AWAKE_TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        std::thread::spawn(move || {
            use windows::Win32::System::Power::{
                SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
            };
            while let Ok(active) = rx.recv() {
                unsafe {
                    if active {
                        let _ = SetThreadExecutionState(
                            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
                        );
                    } else {
                        let _ = SetThreadExecutionState(ES_CONTINUOUS);
                    }
                }
            }
        });
        tx
    });
    let _ = tx.send(enabled);
}

#[tauri::command]
pub fn get_keep_awake_state() -> bool {
    KEEP_AWAKE_ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

#[tauri::command]
pub fn set_keep_awake_state(enabled: bool) -> bool {
    set_keep_awake_native(enabled);
    enabled
}

// --- System metrics for status widgets ---

#[tauri::command]
pub fn get_cpu_usage() -> Result<u32, String> {
    use std::sync::{LazyLock, Mutex};
    static PREV_TIMES: LazyLock<Mutex<(u64, u64, u64)>> =
        LazyLock::new(|| Mutex::new((0, 0, 0)));

    unsafe {
        let mut idle = windows::Win32::Foundation::FILETIME::default();
        let mut kernel = windows::Win32::Foundation::FILETIME::default();
        let mut user = windows::Win32::Foundation::FILETIME::default();
        windows::Win32::System::Threading::GetSystemTimes(
            Some(&mut idle),
            Some(&mut kernel),
            Some(&mut user),
        )
        .map_err(|e| format!("GetSystemTimes failed: {e}"))?;

        let idle_u64 = (idle.dwHighDateTime as u64) << 32 | idle.dwLowDateTime as u64;
        let kernel_u64 = (kernel.dwHighDateTime as u64) << 32 | kernel.dwLowDateTime as u64;
        let user_u64 = (user.dwHighDateTime as u64) << 32 | user.dwLowDateTime as u64;

        let (prev_idle, prev_kernel, prev_user) = {
            let mut prev = crate::utils::lock_recover(&PREV_TIMES);
            let old = *prev;
            *prev = (idle_u64, kernel_u64, user_u64);
            old
        };

        let idle_delta = idle_u64.saturating_sub(prev_idle);
        let kernel_delta = kernel_u64.saturating_sub(prev_kernel);
        let user_delta = user_u64.saturating_sub(prev_user);
        let total = kernel_delta.saturating_add(user_delta);

        if total == 0 {
            return Ok(0);
        }
        let active = total.saturating_sub(idle_delta);
        let usage = ((active.saturating_mul(100)) / total).min(100);
        Ok(usage as u32)
    }
}

#[tauri::command]
pub fn get_ram_usage() -> Result<f32, String> {
    unsafe {
        let mut mem = windows::Win32::System::SystemInformation::MEMORYSTATUSEX::default();
        mem.dwLength =
            std::mem::size_of::<windows::Win32::System::SystemInformation::MEMORYSTATUSEX>() as u32;
        windows::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut mem)
            .map_err(|e| format!("GlobalMemoryStatusEx failed: {e}"))?;
        Ok(mem.dwMemoryLoad as f32)
    }
}

#[tauri::command]
pub fn get_disk_space() -> Result<u64, String> {
    let mut drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    if !drive.ends_with('\\') {
        drive.push('\\');
    }
    let drive_hstring = windows::core::HSTRING::from(drive);
    unsafe {
        let mut free_bytes = 0u64;
        let mut total_bytes = 0u64;
        let mut total_free = 0u64;
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            &drive_hstring,
            Some(&mut free_bytes),
            Some(&mut total_bytes),
            Some(&mut total_free),
        )
        .map_err(|e| format!("GetDiskFreeSpaceEx failed: {e}"))?;
        Ok(free_bytes / (1024 * 1024 * 1024))
    }
}

#[tauri::command]
pub fn get_network_speed() -> Result<(u64, u64), String> {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;
    static LAST_SAMPLE: OnceLock<Mutex<Option<(Instant, u64, u64)>>> = OnceLock::new();

    let (mut total_in, mut total_out) = (0u64, 0u64);
    unsafe {
        // GetIfTable2 allocates the table and writes its address here.
        let mut out = std::mem::MaybeUninit::<
            *mut windows::Win32::NetworkManagement::IpHelper::MIB_IF_TABLE2,
        >::uninit();
        let ret = windows::Win32::NetworkManagement::IpHelper::GetIfTable2(out.as_mut_ptr());
        if !ret.is_ok() {
            return Err(format!("GetIfTable2 failed: {ret:?}"));
        }
        let Some(table) = std::ptr::NonNull::new(out.assume_init()) else {
            return Err("GetIfTable2 returned no table".to_string());
        };
        let table_ptr = table.as_ptr();
        // `Table` is declared with one element but holds `NumEntries` rows, so
        // read them through a pointer to the whole allocation, not the array.
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table_ptr).Table)
                .cast::<windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2>(),
            table.as_ref().NumEntries as usize,
        );
        for row in rows {
            total_in = total_in.saturating_add(row.InOctets);
            total_out = total_out.saturating_add(row.OutOctets);
        }
        windows::Win32::NetworkManagement::IpHelper::FreeMibTable(table_ptr as *const _);
    }

    let now = Instant::now();
    let mut last = LAST_SAMPLE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|e| e.to_string())?;
    let speed = if let Some((previous, sent, recv)) = *last {
        let elapsed_ms = now.duration_since(previous).as_millis().max(1);
        let rate = |current: u64, previous: u64| {
            ((current.saturating_sub(previous) as u128 * 1000) / elapsed_ms).min(u64::MAX as u128)
                as u64
        };
        (rate(total_out, sent), rate(total_in, recv))
    } else {
        (0, 0)
    };
    *last = Some((now, total_out, total_in));
    Ok(speed)
}

pub fn get_windows_accent_color() -> Option<String> {
    unsafe {
        use windows::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ, REG_BINARY,
            REG_DWORD,
        };

        // 1. Try reading AccentPalette from Explorer\Accent for the true system accent color
        let subkey =
            windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent");
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), KEY_READ, &mut hkey).is_ok() {
            let mut value_type = REG_BINARY;
            let mut palette = [0u8; 32];
            let mut value_size = 32u32;
            let val_name = windows::core::w!("AccentPalette");
            if RegQueryValueExW(
                hkey,
                val_name,
                None,
                Some(&mut value_type),
                Some(palette.as_mut_ptr()),
                Some(&mut value_size),
            )
            .is_ok()
            {
                let _ = RegCloseKey(hkey);
                if value_size >= 15 {
                    // bytes 12, 13, 14 are R, G, B of the active accent color
                    let r = palette[12];
                    let g = palette[13];
                    let b = palette[14];
                    return Some(format!("#{:02x}{:02x}{:02x}", r, g, b));
                }
            } else {
                let _ = RegCloseKey(hkey);
            }
        }

        // 2. Fallback to DWM\AccentColor
        let subkey = windows::core::w!("Software\\Microsoft\\Windows\\DWM");
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), KEY_READ, &mut hkey).is_ok() {
            let mut value_type = REG_DWORD;
            let mut color_val = 0u32;
            let mut value_size = std::mem::size_of::<u32>() as u32;
            let val_name = windows::core::w!("AccentColor");
            if RegQueryValueExW(
                hkey,
                val_name,
                None,
                Some(&mut value_type),
                Some(&mut color_val as *mut u32 as *mut u8),
                Some(&mut value_size),
            )
            .is_ok()
            {
                let _ = RegCloseKey(hkey);
                // color_val is AABBGGRR (ABGR format)
                let r = (color_val & 0xff) as u8;
                let g = ((color_val >> 8) & 0xff) as u8;
                let b = ((color_val >> 16) & 0xff) as u8;
                return Some(format!("#{:02x}{:02x}{:02x}", r, g, b));
            }
            let _ = RegCloseKey(hkey);
        }
    }
    None
}

#[tauri::command]
pub fn get_system_accent_color() -> Result<String, String> {
    // Try reading registry first for exact Windows accent color
    if let Some(color) = get_windows_accent_color() {
        return Ok(color);
    }

    // Fallback to DwmGetColorizationColor
    unsafe {
        let mut color = 0u32;
        let mut opaque = windows::core::BOOL(0);
        if windows::Win32::Graphics::Dwm::DwmGetColorizationColor(&mut color, &mut opaque).is_ok() {
            let r = ((color >> 16) & 0xff) as u8;
            let g = ((color >> 8) & 0xff) as u8;
            let b = (color & 0xff) as u8;
            let hex = format!("#{:02x}{:02x}{:02x}", r, g, b);
            Ok(hex)
        } else {
            Err("Failed to query colorization color".into())
        }
    }
}

/// Export and import both pick their file in a native dialog opened from
/// Rust, so the path a webview can influence never reaches the filesystem
/// commands. A script injection in any Zenith window would otherwise turn
/// these into arbitrary file read/write as the user.
#[tauri::command]
pub async fn export_settings_to_file(
    app: AppHandle,
    window: Window,
) -> Result<Option<String>, String> {
    if window.label() != "settings" {
        return Err("Settings export is only available from the Settings window".into());
    }
    let source = app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("settings.json");
    if !source.exists() {
        return Err("No settings file found".into());
    }
    let content = std::fs::read_to_string(&source).map_err(|e| e.to_string())?;
    // Validate it's valid JSON before offering it for export.
    crate::utils::read_settings_file(&source)?;

    let picked = tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        app.dialog()
            .file()
            .set_parent(&window)
            .set_title("Export Zenith Settings")
            .set_file_name("zenith-settings.json")
            .add_filter("JSON", &["json"])
            .blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;

    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path = file_path.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, content).map_err(|e| format!("Failed to write file: {}", e))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn import_settings_from_file(
    app: AppHandle,
    window: Window,
) -> Result<Option<String>, String> {
    if window.label() != "settings" {
        return Err("Settings import is only available from the Settings window".into());
    }
    let picked = tauri::async_runtime::spawn_blocking({
        let app = app.clone();
        move || {
            use tauri_plugin_dialog::DialogExt;
            app.dialog()
                .file()
                .set_parent(&window)
                .set_title("Import Zenith Settings")
                .add_filter("JSON", &["json"])
                .blocking_pick_file()
        }
    })
    .await
    .map_err(|e| e.to_string())?;

    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path = file_path.into_path().map_err(|e| e.to_string())?;
    let file = std::fs::File::open(&path).map_err(|e| format!("Failed to open file: {}", e))?;
    let size = file
        .metadata()
        .map_err(|e| format!("Failed to inspect file: {}", e))?
        .len();
    if size > MAX_SETTINGS_IMPORT_BYTES {
        return Err("Settings file exceeds the 1 MiB import limit".into());
    }
    let content = read_settings_import(file)?;
    apply_imported_settings(&app, &content)?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

pub(super) const MAX_SETTINGS_IMPORT_BYTES: u64 = 1024 * 1024;

pub(super) fn read_settings_import(reader: impl std::io::Read) -> Result<String, String> {
    use std::io::Read;

    // Bound the read as well as checking metadata, in case the file grows.
    let mut bytes = Vec::new();
    reader
        .take(MAX_SETTINGS_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read file: {}", e))?;
    if bytes.len() as u64 > MAX_SETTINGS_IMPORT_BYTES {
        return Err("Settings file exceeds the 1 MiB import limit".into());
    }
    String::from_utf8(bytes).map_err(|e| format!("Settings file is not valid UTF-8: {}", e))
}

pub(super) fn apply_imported_settings(app: &AppHandle, settings: &str) -> Result<(), String> {
    let imported: HashMap<String, serde_json::Value> =
        serde_json::from_str(settings.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("Invalid JSON: {}", e))?;



    let path = app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("settings.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let _guard = SETTINGS_FILE_LOCK.lock().map_err(|e| e.to_string())?;
    let previous = crate::utils::read_settings_file(&path)?;
    crate::utils::write_settings_file(&path, &imported)?;
    crate::utils::replace_settings_cache(imported.clone());
    drop(_guard);

    // Broadcast changes for every imported key so all windows re-sync
    for (key, value) in &imported {
        let _ = app.emit(
            "settings-changed",
            serde_json::json!({ "key": key, "value": value }),
        );
    }

    // Keys the imported file doesn't have must leave each window's localStorage
    // mirror too, or they come back from it on the next start. Same sentinels
    // as reset_settings are kept.
    let keep = ["zenith-first-run", "zenith-app-version"];
    for key in previous.keys().filter(|key| {
        key.starts_with("zenith-") && !keep.contains(&key.as_str()) && !imported.contains_key(*key)
    }) {
        let _ = app.emit(
            "settings-external-changed",
            serde_json::json!({ "key": key, "value": null }),
        );
    }

    if imported.contains_key("zenith-scale")
        || imported.contains_key("bloom-scale")
        || imported.contains_key("zenith-notch-floating")
        || imported.contains_key("zenith-dock-floating")
        || imported.contains_key("zenith-dock-bottom-offset")
        || imported.contains_key("zenith-dock-position")
        || imported.contains_key("zenith-notch-display")
        || imported.contains_key("bloom-notch-display")
        || imported.contains_key("zenith-dock-display")
        || imported.contains_key("bloom-dock-display")
    {
        re_register_appbars(app, &imported);
    }
    sync_language_from_cache(app);
    crate::notifications::sync_notifications_settings_from_map(&imported);
    crate::services::refresh_mouse_hook_config(app);
    crate::translator::sync_hotkeys_from_settings(app);
    crate::voice::sync_hotkey_from_settings(app);
    crate::converter::sync_trigger_config_from_settings(app);
    crate::converter::sync_explorer_menu_from_settings(app);

    Ok(())
}

#[tauri::command]
pub fn reset_settings(app: AppHandle) -> Result<(), String> {
    let path = app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("settings.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    // Keep non-Zenith keys (the file is user-editable) and the first-run/version
    // sentinels (lifecycle markers, not preferences — keeping them avoids
    // replaying the splash after a reset). Everything else falls back to
    // defaults in both the backend and the frontends.
    let keep = ["zenith-first-run", "zenith-app-version"];
    let _guard = SETTINGS_FILE_LOCK.lock().map_err(|e| e.to_string())?;
    let mut settings = crate::utils::read_settings_file(&path)?;
    let removed: Vec<String> = settings
        .keys()
        .filter(|key| key.starts_with("zenith-") && !keep.contains(&key.as_str()))
        .cloned()
        .collect();
    for key in &removed {
        settings.remove(key);
    }

    crate::utils::write_settings_file(&path, &settings)?;
    crate::utils::replace_settings_cache(settings.clone());
    drop(_guard);

    re_register_appbars(&app, &settings);
    apply_language(&app, None);
    crate::notifications::sync_notifications_settings_from_map(&settings);
    crate::services::refresh_mouse_hook_config(&app);
    crate::translator::sync_hotkeys_from_settings(&app);
    crate::voice::sync_hotkey_from_settings(&app);
    crate::converter::sync_trigger_config_from_settings(&app);
    crate::converter::sync_explorer_menu_from_settings(&app);
    // Mirror the external-edit watcher so every open window drops the removed
    // keys from localStorage. The caller restarts Zenith right after, but this
    // keeps the reset correct even if a window lingers.
    for key in removed {
        let _ = app.emit(
            "settings-external-changed",
            serde_json::json!({ "key": key, "value": null }),
        );
    }
    Ok(())
}

pub fn setup_settings_watcher(app: AppHandle) {
    use tauri::Manager;

    let config_dir = match app.path().app_config_dir() {
        Ok(p) => p,
        Err(_) => return,
    };
    let settings_path = config_dir.join("settings.json");

    // Initialize SETTINGS_CACHE if not yet set (backup for race with init_settings_cache)
    let _ = crate::state::SETTINGS_CACHE.set(std::sync::Mutex::new(HashMap::new()));

    std::thread::spawn(move || {
        use windows::Win32::Foundation::{
            CloseHandle, ERROR_IO_PENDING, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
        };
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
            FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
            OPEN_EXISTING,
        };
        use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
        use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

        unsafe {
            let dir_path: Vec<u16> = config_dir
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();

            let dir_handle = match CreateFileW(
                windows::core::PCWSTR(dir_path.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                windows::Win32::Storage::FileSystem::FILE_SHARE_READ
                    | windows::Win32::Storage::FileSystem::FILE_SHARE_WRITE
                    | windows::Win32::Storage::FileSystem::FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            ) {
                Ok(h) if h != INVALID_HANDLE_VALUE => h,
                _ => return,
            };

            let h_event = match CreateEventW(None, false, false, None) {
                Ok(e) => e,
                Err(_) => {
                    let _ = CloseHandle(dir_handle);
                    return;
                }
            };

            let mut notify_buffer = [0u8; 4096];

            while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                let mut bytes_returned = 0u32;
                let mut overlapped = OVERLAPPED {
                    hEvent: h_event,
                    ..Default::default()
                };
                let res = ReadDirectoryChangesW(
                    dir_handle,
                    notify_buffer.as_mut_ptr() as *mut _,
                    notify_buffer.len() as u32,
                    false,
                    FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
                    Some(&mut bytes_returned),
                    Some(&mut overlapped),
                    None,
                );

                if let Err(err) = res {
                    if err.code() != windows::core::HRESULT::from_win32(ERROR_IO_PENDING.0) {
                        break;
                    }
                }

                let mut signaled = false;
                while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                    let wait = WaitForSingleObject(h_event, 500);
                    if wait == WAIT_OBJECT_0 {
                        let mut transferred = 0u32;
                        let _ = GetOverlappedResult(dir_handle, &overlapped, &mut transferred, false);
                        signaled = true;
                        break;
                    }
                    if wait != WAIT_TIMEOUT {
                        let _ = CancelIoEx(dir_handle, Some(&overlapped));
                        let mut dummy = 0u32;
                        let _ = GetOverlappedResult(dir_handle, &overlapped, &mut dummy, true);
                        break;
                    }
                }

                if SHUTTING_DOWN.load(Ordering::Relaxed) {
                    let _ = CancelIoEx(dir_handle, Some(&overlapped));
                    let mut dummy = 0u32;
                    let _ = GetOverlappedResult(dir_handle, &overlapped, &mut dummy, true);
                    break;
                }
                if !signaled {
                    break;
                }

                std::thread::sleep(std::time::Duration::from_millis(200));

                // Keep the file read and cache comparison in the same
                // transaction as writes from the four webviews. Otherwise a
                // delayed watcher read can roll the cache back after a save.
                let changes = {
                    let Ok(_file_guard) = SETTINGS_FILE_LOCK.lock() else {
                        continue;
                    };
                    crate::utils::read_settings_file(&settings_path)
                        .ok()
                        .map(|new_settings| {
                            let cache_mutex = crate::state::SETTINGS_CACHE
                                .get_or_init(|| std::sync::Mutex::new(HashMap::new()));
                            let mut cache = crate::utils::lock_recover(cache_mutex);

                            let mut changed = Vec::new();
                            for (key, value) in &new_settings {
                                if cache.get(key) != Some(value) {
                                    changed.push((key.clone(), value.clone()));
                                }
                            }

                            let removed: Vec<String> = cache
                                .keys()
                                .filter(|k| !new_settings.contains_key(*k))
                                .cloned()
                                .collect();

                            *cache = new_settings.clone();
                            (changed, removed, new_settings)
                        })
                };
                if let Some((changed, removed, latest_settings)) = changes {
                    // Both file and cache locks are released before emitting.
                    let mut converter_changed = false;
                    let mut explorer_menu_changed = false;
                    let mut voice_changed = false;
                    let mut translator_changed = false;
                    let mut notifications_changed = false;
                    let mut mouse_changed = false;
                    let mut appbar_changed = false;
                    for (key, value) in &changed {
                        if key == "zenith-language" || key == "bloom-language" {
                            apply_language(&app, value.as_str());
                        }
                        if key == "zenith-converter-explorer-menu" {
                            explorer_menu_changed = true;
                        } else if key.starts_with("zenith-converter-") {
                            converter_changed = true;
                        } else if key.starts_with("zenith-voice-") {
                            voice_changed = true;
                        } else if key == "zenith-translator-enabled" || key.starts_with("zenith-translator-hotkey-") {
                            translator_changed = true;
                        } else if key.starts_with("zenith-notifications-") || key.starts_with("bloom-notifications-") {
                            notifications_changed = true;
                        } else if key.starts_with("zenith-mouse-") {
                            mouse_changed = true;
                        } else if matches!(
                            key.as_str(),
                            "zenith-scale"
                                | "bloom-scale"
                                | "zenith-notch-floating"
                                | "zenith-dock-floating"
                                | "zenith-dock-bottom-offset"
                                | "zenith-dock-position"
                                | "zenith-notch-mode"
                                | "bloom-notch-mode"
                                | "zenith-notch-display"
                                | "bloom-notch-display"
                                | "zenith-dock-display"
                                | "bloom-dock-display"
                        ) {
                            appbar_changed = true;
                        }
                        let _ = app.emit(
                            "settings-external-changed",
                            serde_json::json!({ "key": key, "value": value }),
                        );
                    }
                    for key in removed {
                        if key == "zenith-language" || key == "bloom-language" {
                            apply_language(&app, None);
                        }
                        if key == "zenith-converter-explorer-menu" {
                            explorer_menu_changed = true;
                        } else if key.starts_with("zenith-converter-") {
                            converter_changed = true;
                        } else if key.starts_with("zenith-voice-") {
                            voice_changed = true;
                        } else if key == "zenith-translator-enabled" || key.starts_with("zenith-translator-hotkey-") {
                            translator_changed = true;
                        } else if key.starts_with("zenith-notifications-") || key.starts_with("bloom-notifications-") {
                            notifications_changed = true;
                        } else if key.starts_with("zenith-mouse-") {
                            mouse_changed = true;
                        } else if matches!(
                            key.as_str(),
                            "zenith-scale"
                                | "bloom-scale"
                                | "zenith-notch-floating"
                                | "zenith-dock-floating"
                                | "zenith-dock-bottom-offset"
                                | "zenith-dock-position"
                                | "zenith-notch-mode"
                                | "bloom-notch-mode"
                                | "zenith-notch-display"
                                | "bloom-notch-display"
                                | "zenith-dock-display"
                                | "bloom-dock-display"
                        ) {
                            appbar_changed = true;
                        }
                        let _ = app.emit(
                            "settings-external-changed",
                            serde_json::json!({ "key": key, "value": null }),
                        );
                    }
                    if converter_changed {
                        crate::converter::sync_trigger_config_from_settings(&app);
                    }
                    if explorer_menu_changed {
                        crate::converter::sync_explorer_menu_from_settings(&app);
                    }
                    if voice_changed {
                        crate::voice::sync_hotkey_from_settings(&app);
                    }
                    if translator_changed {
                        crate::translator::sync_hotkeys_from_settings(&app);
                    }
                    if notifications_changed {
                        crate::notifications::sync_notifications_settings_from_map(&latest_settings);
                    }
                    if mouse_changed {
                        crate::services::refresh_mouse_hook_config(&app);
                    }
                    if appbar_changed {
                        re_register_appbars(&app, &latest_settings);
                    }
                }
            }

            let _ = CloseHandle(h_event);
            let _ = CloseHandle(dir_handle);
        }
    });
}

const AUTOSTART_RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const AUTOSTART_APPROVED_SUBKEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
const AUTOSTART_VALUE_NAME: &str = "zenith";
const AUTOSTART_SETTING_KEY: &str = "zenith-autostart";
const STARTUP_APPROVED_ENABLED: [u8; 12] = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

pub fn format_autostart_command(exe_path: &std::path::Path) -> String {
    let raw = exe_path.to_string_lossy();
    let trimmed = raw.strip_prefix("\\\\?\\").unwrap_or(&raw);
    format!("\"{trimmed}\"")
}

pub fn startup_approved_is_enabled(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && (bytes[0] & 0x01) == 0 && bytes[4..12].iter().all(|&b| b == 0)
}

#[cfg(any(not(debug_assertions), test))]
pub fn is_valid_autostart_command(value: &str, expected_exe: &std::path::Path) -> bool {
    value
        .trim()
        .eq_ignore_ascii_case(&format_autostart_command(expected_exe))
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_hkcu_run_value() -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };

    let subkey = to_wide_null(AUTOSTART_RUN_SUBKEY);
    let val_name = to_wide_null(AUTOSTART_VALUE_NAME);
    let mut hkey = HKEY::default();
    let open_err = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open_err.is_err() {
        return None;
    }

    let result = (|| -> Option<String> {
        let mut val_type = REG_VALUE_TYPE::default();
        let mut size_bytes = 0u32;
        let query_err = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(val_name.as_ptr()),
                None,
                Some(&mut val_type),
                None,
                Some(&mut size_bytes),
            )
        };
        if query_err.is_err() || size_bytes == 0 || (val_type != REG_SZ && val_type != REG_EXPAND_SZ)
        {
            return None;
        }
        let mut buf = vec![0u16; (size_bytes as usize).div_ceil(2)];
        let read_err = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(val_name.as_ptr()),
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut size_bytes),
            )
        };
        if read_err.is_err() {
            return None;
        }
        let actual_u16s = (size_bytes as usize) / 2;
        let slice = &buf[..actual_u16s.min(buf.len())];
        let trimmed = match slice.iter().position(|&c| c == 0) {
            Some(pos) => &slice[..pos],
            None => slice,
        };
        Some(String::from_utf16_lossy(trimmed))
    })();

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

fn read_hkcu_startup_approved() -> Option<bool> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_VALUE_TYPE,
    };

    let subkey = to_wide_null(AUTOSTART_APPROVED_SUBKEY);
    let val_name = to_wide_null(AUTOSTART_VALUE_NAME);
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    }
    .is_err()
    {
        return None;
    }

    let result = (|| -> Option<bool> {
        let mut val_type = REG_VALUE_TYPE::default();
        let mut buf = [0u8; 32];
        let mut size_bytes = buf.len() as u32;
        if unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(val_name.as_ptr()),
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr()),
                Some(&mut size_bytes),
            )
        }
        .is_err()
        {
            return None;
        }
        Some(startup_approved_is_enabled(&buf[..size_bytes as usize]))
    })();

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

fn write_hkcu_autostart(exe_path: &std::path::Path) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    let command = format_autostart_command(exe_path);
    let run_subkey = to_wide_null(AUTOSTART_RUN_SUBKEY);
    let val_name = to_wide_null(AUTOSTART_VALUE_NAME);
    let mut hkey = HKEY::default();
    let err = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(run_subkey.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if err.0 != 0 {
        return Err(format!("Failed to open Run registry key (code {})", err.0));
    }
    let cmd_wide = to_wide_null(&command);
    let cmd_bytes = unsafe {
        std::slice::from_raw_parts(
            cmd_wide.as_ptr() as *const u8,
            cmd_wide.len() * std::mem::size_of::<u16>(),
        )
    };
    let set_err =
        unsafe { RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), None, REG_SZ, Some(cmd_bytes)) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if set_err.0 != 0 {
        return Err(format!(
            "Failed to write Run registry value (code {})",
            set_err.0
        ));
    }

    let approved_subkey = to_wide_null(AUTOSTART_APPROVED_SUBKEY);
    let mut approved_key = HKEY::default();
    let approved_err = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(approved_subkey.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut approved_key,
            None,
        )
    };
    if approved_err.0 == 0 {
        let _ = unsafe {
            RegSetValueExW(
                approved_key,
                PCWSTR(val_name.as_ptr()),
                None,
                REG_BINARY,
                Some(&STARTUP_APPROVED_ENABLED),
            )
        };
        unsafe {
            let _ = RegCloseKey(approved_key);
        }
    }

    Ok(())
}

fn delete_hkcu_autostart() -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    };

    let subkey = to_wide_null(AUTOSTART_RUN_SUBKEY);
    let val_name = to_wide_null(AUTOSTART_VALUE_NAME);
    let mut hkey = HKEY::default();
    let open_err = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_err == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if open_err.0 != 0 {
        return Err(format!(
            "Failed to open Run registry key (code {})",
            open_err.0
        ));
    }
    let del_err = unsafe { RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr())) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if del_err.0 != 0 && del_err != ERROR_FILE_NOT_FOUND {
        return Err(format!(
            "Failed to delete Run registry value (code {})",
            del_err.0
        ));
    }
    Ok(())
}

pub fn sync_autostart_on_startup(app: &AppHandle) {
    #[cfg(not(debug_assertions))]
    {
        let Ok(exe_path) = std::env::current_exe() else {
            return;
        };
        let setting = crate::utils::get_setting_str(app, AUTOSTART_SETTING_KEY);
        let run_val = read_hkcu_run_value();
        let approved = read_hkcu_startup_approved().unwrap_or(true);

        if setting.as_deref() == Some("true") {
            if approved
                && !run_val
                    .as_deref()
                    .is_some_and(|v| is_valid_autostart_command(v, &exe_path))
            {
                let _ = write_hkcu_autostart(&exe_path);
            }
        } else if setting.is_none() && run_val.is_some() && approved {
            if !run_val
                .as_deref()
                .is_some_and(|v| is_valid_autostart_command(v, &exe_path))
            {
                let _ = write_hkcu_autostart(&exe_path);
            }
            let _ = persist_setting_and_emit(
                app,
                AUTOSTART_SETTING_KEY.to_string(),
                serde_json::Value::String("true".to_string()),
            );
        }
    }
    #[cfg(debug_assertions)]
    let _ = app;
}

#[tauri::command]
pub fn get_autostart_enabled(app: AppHandle) -> bool {
    let run_val = read_hkcu_run_value();
    let approved = read_hkcu_startup_approved().unwrap_or(true);
    let setting_enabled =
        crate::utils::get_setting_str(&app, AUTOSTART_SETTING_KEY).as_deref() == Some("true");

    if !approved {
        return false;
    }

    #[cfg(not(debug_assertions))]
    {
        if let Ok(exe_path) = std::env::current_exe() {
            if setting_enabled
                && !run_val
                    .as_deref()
                    .is_some_and(|v| is_valid_autostart_command(v, &exe_path))
            {
                if write_hkcu_autostart(&exe_path).is_ok() {
                    return true;
                }
            } else if let Some(ref val) = run_val {
                if !is_valid_autostart_command(val, &exe_path) {
                    let _ = write_hkcu_autostart(&exe_path);
                }
                return true;
            }
            return false;
        }
        run_val.is_some()
    }

    #[cfg(debug_assertions)]
    {
        let _ = setting_enabled;
        run_val.is_some()
    }
}

#[tauri::command]
pub fn set_autostart_enabled(app: AppHandle, enabled: bool) -> Result<bool, String> {
    if enabled && cfg!(debug_assertions) {
        return Err("Autostart cannot be enabled from dev mode".to_string());
    }
    if enabled {
        let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
        write_hkcu_autostart(&exe_path)?;
    } else {
        delete_hkcu_autostart()?;
    }
    persist_setting_and_emit(
        &app,
        AUTOSTART_SETTING_KEY.to_string(),
        serde_json::Value::String(if enabled { "true" } else { "false" }.to_string()),
    )?;
    Ok(enabled)
}

#[cfg(test)]
mod autostart_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn autostart_command_quotes_paths_with_spaces_and_strips_verbatim_prefix() {
        assert_eq!(
            format_autostart_command(Path::new(r"C:\Users\Dev - 000\AppData\Local\zenith\zenith.exe")),
            r#""C:\Users\Dev - 000\AppData\Local\zenith\zenith.exe""#
        );
        assert_eq!(
            format_autostart_command(Path::new(r"\\?\C:\Users\Dev - 000\zenith.exe")),
            r#""C:\Users\Dev - 000\zenith.exe""#
        );
    }

    #[test]
    fn startup_approved_bytes_distinguish_enabled_and_disabled() {
        assert!(startup_approved_is_enabled(&[
            0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
        ]));
        assert!(!startup_approved_is_enabled(&[
            0x03, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08
        ]));
        assert!(!startup_approved_is_enabled(&[0x02, 0x00, 0x00]));
    }

    #[test]
    fn autostart_validation_rejects_unquoted_path_with_spaces() {
        let exe = Path::new(r"C:\Users\Dev - 000\AppData\Local\zenith\zenith.exe");
        assert!(!is_valid_autostart_command(
            r"C:\Users\Dev - 000\AppData\Local\zenith\zenith.exe ",
            exe
        ));
        assert!(is_valid_autostart_command(
            r#""c:\users\dev - 000\appdata\local\zenith\zenith.exe""#,
            exe
        ));
    }
}

#[cfg(test)]
mod settings_import_tests {
    use super::{read_settings_import, MAX_SETTINGS_IMPORT_BYTES};
    use std::io::{Cursor, Read};

    #[test]
    fn accepts_utf8_settings_at_the_size_limit() {
        let mut content = String::from("{\"zenith-weather-city\":\"Montréal\"}");
        content.extend(std::iter::repeat_n(
            ' ',
            MAX_SETTINGS_IMPORT_BYTES as usize - content.len(),
        ));
        assert_eq!(read_settings_import(content.as_bytes()).unwrap(), content);
    }

    #[test]
    fn rejects_oversized_input_without_reading_the_rest() {
        let mut reader = Cursor::new(vec![b' '; MAX_SETTINGS_IMPORT_BYTES as usize + 100]);
        let error = read_settings_import(&mut reader).unwrap_err();
        assert!(error.contains("1 MiB"));
        assert_eq!(reader.position(), MAX_SETTINGS_IMPORT_BYTES + 1);
    }

    #[test]
    fn rejects_invalid_utf8_and_read_errors() {
        assert!(read_settings_import(&[0xff][..])
            .unwrap_err()
            .contains("UTF-8"));
        struct FailedReader;
        impl Read for FailedReader {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("read failed"))
            }
        }
        assert!(read_settings_import(FailedReader)
            .unwrap_err()
            .contains("read failed"));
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

#[cfg(test)]
mod pwa_icon_tests {
    use super::*;
    use crate::types::AppInfo;

    #[test]
    fn zenith_launch_targets_reuse_the_running_settings_window() {
        let identifier = "io.github.abdulllrahmandev.zenith";
        assert!(is_zenith_launch_target(identifier, identifier));
        assert!(is_zenith_launch_target("zenith-settings", identifier));
        assert!(is_zenith_launch_target(
            "C:\\Users\\test\\AppData\\Local\\zenith\\zenith.exe",
            identifier
        ));
        assert!(!is_zenith_launch_target("C:\\Apps\\Discord.exe", identifier));
        assert!(!is_zenith_launch_target("com.other.app", identifier));
    }

    #[test]
    fn aumid_detection() {
        assert!(is_aumid_path("4DF9E0F8.Netflix_mcm4njqhnhss8!Netflix.App"));
        assert!(is_aumid_path("Microsoft.VisualStudioCode"));
        assert!(is_aumid_path(
            "shell:AppsFolder\\4DF9E0F8.Netflix_mcm4njqhnhss8!Netflix.App"
        ));
        assert!(!is_aumid_path("C:\\Windows\\explorer.exe"));
        assert!(!is_aumid_path("msedge.exe"));
        assert!(!is_aumid_path(""));
    }

    #[test]
    fn command_line_arg_parsing() {
        let args = "--profile-directory=\"Profile 1\" --app-id=abcdef --ip-aumid=Package_Pub!App";
        assert_eq!(extract_arg(args, "--app-id="), Some("abcdef".into()));
        assert_eq!(
            extract_arg(args, "--profile-directory="),
            Some("Profile 1".into())
        );
        assert_eq!(
            extract_arg(args, "--ip-aumid="),
            Some("Package_Pub!App".into())
        );
        assert_eq!(extract_arg(args, "--missing="), None);
        assert_eq!(
            extract_arg(
                "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
                "shell:AppsFolder\\"
            ),
            Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into())
        );
    }

    #[test]
    fn package_family_from_paths() {
        assert_eq!(
            package_family_from_windows_apps_path("C:\\Program Files\\WindowsApps\\5319275A.WhatsAppDesktop_2.2634.101.0_x64__cv1g1gvanyjgm\\WhatsApp.Root.exe").as_deref(),
            Some("5319275A.WhatsAppDesktop_cv1g1gvanyjgm")
        );
        assert_eq!(
            package_family_from_windows_apps_path("C:\\Windows\\explorer.exe"),
            None
        );
        assert_eq!(
            package_family_from_windows_apps_path("C:\\Program Files\\App\\app.exe"),
            None
        );
    }

    #[test]
    fn browser_web_app_ids_from_aumids() {
        assert_eq!(
            browser_web_app_id_from_aumid("Chrome.edhbnieanoeijlkpgkminebadpibapgm").as_deref(),
            Some("edhbnieanoeijlkpgkminebadpibapgm")
        );
        assert_eq!(
            browser_web_app_id_from_aumid("Chrome._crx_edhbnieanoeijlkpgkminebadpibapgm")
                .as_deref(),
            Some("edhbnieanoeijlkpgkminebadpibapgm")
        );
        assert_eq!(
            browser_web_app_id_from_aumid("4DF9E0F8.Netflix_mcm4njqhnhss8!Netflix.App"),
            None
        );
        assert_eq!(browser_web_app_id_from_aumid("MSEdge"), None);
    }

    #[test]
    fn browser_pwa_aumid_detection() {
        assert!(is_browser_pwa_aumid(
            "Chrome.edhbnieanoeijlkpgkminebadpibapgm"
        ));
        assert!(is_browser_pwa_aumid(
            "Brave._crx_edhbnieanoeijlkpgkminebadpibapgm"
        ));
        assert!(is_browser_pwa_aumid(
            "Brave._crx_agimnkijcamfeangaknmldooml"
        ));
        assert!(is_browser_pwa_aumid(
            "4DF9E0F8.Netflix_mcm4njqhnhss8!Netflix.App"
        ));
        assert!(!is_browser_pwa_aumid("MSEdge"));
        assert!(!is_browser_pwa_aumid("Chrome"));
        assert!(!is_browser_pwa_aumid("Brave"));
    }

    #[test]
    fn image_size_scoring_prefers_larger_dimensions() {
        use std::path::Path;
        assert!(
            image_size_score(Path::new("C:\\x\\Icons\\256.png"))
                > image_size_score(Path::new("C:\\x\\Icons\\64.png"))
        );
        assert!(
            image_size_score(Path::new("C:\\x\\512x512.png"))
                > image_size_score(Path::new("C:\\x\\192x192.png"))
        );
        assert_eq!(image_size_score(Path::new("C:\\x\\icon.png")), 0);
    }

    #[test]
    fn pwa_shortcut_matching() {
        let app = AppInfo {
            name: "YouTube".into(),
            path: "C:\\Users\\x\\Start Menu\\Programs\\YouTube.lnk".into(),
            icon: None,
            is_running: false,
            hwnd: None,
            executable: Some("brave.exe".into()),
            all_hwnds: None,
            monitor_id: None,
            all_monitors: None,
        };
        assert!(is_pwa_shortcut_for(&app, "youtube", "brave.exe"));
        assert!(is_pwa_shortcut_for(&app, "YouTube", "BRAVE.EXE"));
        assert!(!is_pwa_shortcut_for(&app, "YouTube", "msedge.exe"));
        assert!(!is_pwa_shortcut_for(&app, "YouTube Music", "brave.exe"));
    }

    #[test]
    fn pwa_launch_target_resolution() {
        // Non-browser paths and missing titles never resolve through the cache.
        assert_eq!(
            pwa_launch_target("C:\\Windows\\notepad.exe", Some("Notepad")),
            None
        );
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                None
            ),
            None
        );
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                Some("   ")
            ),
            None
        );

        // With the installed-apps cache populated, a running PWA resolves to its
        // Start Menu shortcut and a same-titled app under another browser does not.
        let _ = INSTALLED_APPS_CACHE.set(std::sync::Mutex::new(vec![
            AppInfo {
                name: "YouTube".into(),
                path: "C:\\Start Menu\\YouTube.lnk".into(),
                icon: None,
                is_running: false,
                hwnd: None,
                executable: Some("brave.exe".into()),
                all_hwnds: None,
                monitor_id: None,
                all_monitors: None,
            },
            AppInfo {
                name: "Netflix".into(),
                path: "C:\\Start Menu\\Netflix.lnk".into(),
                icon: None,
                is_running: false,
                hwnd: None,
                executable: Some("msedge.exe".into()),
                all_hwnds: None,
                monitor_id: None,
                all_monitors: None,
            },
        ]));
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                Some("YouTube")
            ),
            Some("C:\\Start Menu\\YouTube.lnk".into())
        );
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
                Some("YouTube")
            ),
            None
        );
        assert_eq!(
            pwa_launch_target(
                "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
                Some("Netflix")
            ),
            Some("C:\\Start Menu\\Netflix.lnk".into())
        );
    }
}

