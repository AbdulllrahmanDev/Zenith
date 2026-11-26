use std::collections::HashMap;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, Window};

use super::{re_register_appbars, reposition_displays};
use crate::state::*;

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
        key.strip_prefix("bloom-")
            .map(|rest| format!("zenith-{rest}"))
    };

    // If an alternate prefix key already exists in settings, keep it synchronized
    if let Some(ref alt) = alt_key {
        if settings.contains_key(alt) {
            settings =
                crate::utils::save_setting_file(&path, alt.clone(), value.clone()).unwrap_or(settings);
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

pub(crate) fn save_setting_sync(
    app: AppHandle,
    key: String,
    value: serde_json::Value,
) -> Result<(), String> {
    let settings = persist_setting_and_emit(&app, key.clone(), value.clone())?;

    if key == "zenith-language" || key == "bloom-language" {
        apply_language(&app, value.as_str());
    } else if key == "zenith-scale" || key == "bloom-scale" || key == "zenith-notch-floating" {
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
    } else if key == "zenith-notch-display"
        || key == "bloom-notch-display"
        || key == "zenith-dock-display"
        || key == "bloom-dock-display"
    {
        if let Some(main_win) = app.get_webview_window("main") {
            if let Ok(hwnd) = main_win.hwnd() {
                crate::services::unregister_appbar_native(hwnd);
                crate::state::MAIN_APPBAR_REGISTERED
                    .store(false, std::sync::atomic::Ordering::Relaxed);
            }
        }
        reposition_displays(app.clone());
        re_register_appbars(&app, &settings);
    } else if key == "zenith-translator-enabled" || key.starts_with("zenith-translator-hotkey-") {
        crate::translator::sync_hotkeys_from_settings(&app);
    } else if key == "zenith-converter-explorer-menu" {
        crate::converter::sync_explorer_menu_from_settings(&app);
    } else if key.starts_with("zenith-converter-") {
        crate::converter::sync_trigger_config_from_settings(&app);
    } else if key.starts_with("zenith-notifications-") || key.starts_with("bloom-notifications-") {
        crate::notifications::sync_notifications_settings_from_cache();
    }
    Ok(())
}

#[tauri::command]
pub async fn save_setting(
    app: AppHandle,
    key: String,
    value: serde_json::Value,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || save_setting_sync(app, key, value))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn load_settings(app: AppHandle) -> Result<HashMap<String, serde_json::Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = match app.path().app_config_dir() {
            Ok(p) => p.join("settings.json"),
            Err(_) => return Ok(HashMap::new()),
        };
        crate::utils::read_settings_file(&path)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Whether settings.json exists and parses, which load_settings can't tell
/// apart from a missing file since both load as an empty map.
#[tauri::command]
pub async fn settings_file_readable(app: AppHandle) -> bool {
    tauri::async_runtime::spawn_blocking(move || {
        app.path().app_config_dir().ok().is_some_and(|dir| {
            let path = dir.join("settings.json");
            path.exists() && crate::utils::read_settings_file(&path).is_ok()
        })
    })
    .await
    .unwrap_or(false)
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

const MAX_SETTINGS_IMPORT_BYTES: u64 = 1024 * 1024;

fn read_settings_import(reader: impl std::io::Read) -> Result<String, String> {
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

fn apply_imported_settings(app: &AppHandle, settings: &str) -> Result<(), String> {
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

    if imported.contains_key("zenith-scale") {
        re_register_appbars(app, &imported);
    }
    sync_language_from_cache(app);
    crate::converter::sync_trigger_config_from_settings(app);
    crate::converter::sync_explorer_menu_from_settings(app);
    crate::notifications::sync_notifications_settings_from_cache();

    Ok(())
}

#[tauri::command]
pub async fn reset_settings(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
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
        crate::utils::replace_settings_cache(settings);
        drop(_guard);

        apply_language(&app, None);
        crate::converter::sync_trigger_config_from_settings(&app);
        crate::converter::sync_explorer_menu_from_settings(&app);
        crate::notifications::sync_notifications_settings_from_cache();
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
    })
    .await
    .map_err(|e| e.to_string())?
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
            crate::state::SETTINGS_WATCHER_EVENT_HANDLE
                .store(h_event.0 as isize, Ordering::SeqCst);

            let mut notify_buffer = [0u8; 4096];
            let mut bytes_returned = 0u32;

            loop {
                if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                    break;
                }
                let mut overlapped = OVERLAPPED {
                    hEvent: h_event,
                    ..Default::default()
                };
                let success = ReadDirectoryChangesW(
                    dir_handle,
                    notify_buffer.as_mut_ptr() as *mut _,
                    notify_buffer.len() as u32,
                    false,
                    FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
                    Some(&mut bytes_returned),
                    Some(&mut overlapped),
                    None,
                );

                if let Err(err) = success {
                    if err.code() != windows::core::HRESULT::from_win32(ERROR_IO_PENDING.0) {
                        break;
                    }
                }

                let mut signaled = false;
                while !crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                    let wait = WaitForSingleObject(h_event, 500);
                    if wait == WAIT_OBJECT_0 {
                        signaled = true;
                        break;
                    }
                    if wait != WAIT_TIMEOUT {
                        break;
                    }
                }
                if !signaled || crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                    let _ = CancelIoEx(dir_handle, Some(&overlapped));
                    let mut dummy = 0u32;
                    let _ = GetOverlappedResult(dir_handle, &overlapped, &mut dummy, true);
                    break;
                }
                let mut bytes_transferred = 0u32;
                if GetOverlappedResult(dir_handle, &overlapped, &mut bytes_transferred, false)
                    .is_err()
                {
                    break;
                }

                std::thread::sleep(std::time::Duration::from_millis(200));
                if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                    break;
                }

                // Keep the file read and cache comparison in the same
                // transaction as writes from the four webviews. Otherwise a
                // delayed watcher read can roll the cache back after a save.
                let mut synced_settings = None;
                let changes = {
                    let Ok(_file_guard) = SETTINGS_FILE_LOCK.lock() else {
                        continue;
                    };
                    crate::utils::read_settings_file(&settings_path)
                        .ok()
                        .map(|new_settings| {
                            let mut cache = crate::state::SETTINGS_CACHE
                                .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());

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
                            synced_settings = Some(new_settings);
                            (changed, removed)
                        })
                };
                if let Some(ref s) = synced_settings {
                    crate::services::sync_hook_settings_from_map(s);
                    crate::notifications::sync_notifications_settings_from_map(s);
                }
                if let Some((changed, removed)) = changes {
                    // Both file and cache locks are released before emitting.
                    let mut converter_changed = false;
                    let mut explorer_menu_changed = false;
                    for (key, value) in &changed {
                        if key == "zenith-language" || key == "bloom-language" {
                            apply_language(&app, value.as_str());
                        }
                        if key == "zenith-converter-explorer-menu" {
                            explorer_menu_changed = true;
                        } else if key.starts_with("zenith-converter-") {
                            converter_changed = true;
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
                }
            }

            crate::state::SETTINGS_WATCHER_EVENT_HANDLE.store(0, Ordering::SeqCst);
            let _ = CloseHandle(h_event);
            let _ = CloseHandle(dir_handle);
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalizedUiStrings {
    pub settings_window_title: &'static str,
    pub open_settings: &'static str,
    pub restart_zenith: &'static str,
    pub quit_zenith: &'static str,
}

pub fn localized_strings(lang: Option<&str>) -> LocalizedUiStrings {
    match lang {
        Some("ar") => LocalizedUiStrings {
            settings_window_title: "الإعدادات",
            open_settings: "فتح الإعدادات",
            restart_zenith: "إعادة تشغيل Zenith",
            quit_zenith: "إغلاق Zenith",
        },
        _ => LocalizedUiStrings {
            settings_window_title: "Settings",
            open_settings: "Open Settings",
            restart_zenith: "Restart Zenith",
            quit_zenith: "Quit Zenith",
        },
    }
}

pub fn apply_language(app: &AppHandle, lang: Option<&str>) {
    let strings = localized_strings(lang);
    if let Some(handles) = crate::state::TRAY_MENU_HANDLES.get() {
        let _ = handles.settings.set_text(strings.open_settings);
        let _ = handles.restart.set_text(strings.restart_zenith);
        let _ = handles.quit.set_text(strings.quit_zenith);
    }
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.set_title(strings.settings_window_title);
    }
}

pub fn sync_language_from_cache(app: &AppHandle) {
    let lang = crate::utils::get_setting_str(app, "zenith-language");
    apply_language(app, lang.as_deref());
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
mod localization_tests {
    use super::localized_strings;

    #[test]
    fn defaults_to_english() {
        let s = localized_strings(None);
        assert_eq!(s.settings_window_title, "Settings");
        assert_eq!(s.open_settings, "Open Settings");
        assert_eq!(s.restart_zenith, "Restart Zenith");
        assert_eq!(s.quit_zenith, "Quit Zenith");

        assert_eq!(
            localized_strings(Some("en")).settings_window_title,
            "Settings"
        );
        assert_eq!(
            localized_strings(Some("fr")).settings_window_title,
            "Settings"
        );
    }

    #[test]
    fn supports_arabic() {
        let s = localized_strings(Some("ar"));
        assert_eq!(s.settings_window_title, "الإعدادات");
        assert_eq!(s.open_settings, "فتح الإعدادات");
        assert_eq!(s.restart_zenith, "إعادة تشغيل Zenith");
        assert_eq!(s.quit_zenith, "إغلاق Zenith");
    }
}
