/// Parse the editable settings file without discarding a UTF-8 BOM. A parse
/// failure must reach the caller rather than turning into an empty map: the
/// next save would otherwise overwrite all of the user's preferences.
pub fn read_settings_file(
    path: &std::path::Path,
) -> Result<std::collections::HashMap<String, serde_json::Value>, String> {
    match std::fs::read_to_string(path) {
        Ok(content) => serde_json::from_str(content.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("Invalid settings file: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(format!("Could not read settings file: {e}")),
    }
}

/// Write a complete file in the same directory and replace the old file only
/// after the new contents are ready. A crash or write failure leaves the old file.
pub fn atomic_write_file(path: &std::path::Path, content: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let Some(file_name) = path.file_name() else {
        return Err(format!("Invalid target path {}", path.display()));
    };
    let temp = path.with_file_name(format!(
        "{}.tmp-{}-{}",
        file_name.to_string_lossy(),
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(content)?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("Could not write {}: {e}", temp.display()));
    }

    let temp_w: Vec<u16> = temp
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dest_w: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let move_res = unsafe {
        MoveFileExW(
            PCWSTR(temp_w.as_ptr()),
            PCWSTR(dest_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if let Err(e) = move_res {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("Could not replace {}: {e}", path.display()));
    }
    Ok(())
}

pub fn write_settings_file(
    path: &std::path::Path,
    settings: &std::collections::HashMap<String, serde_json::Value>,
) -> Result<(), String> {
    let content = serde_json::to_vec(settings).map_err(|e| e.to_string())?;
    atomic_write_file(path, &content)
}

/// The four webviews may save at once. Keep each read/modify/write transaction
/// together so one window cannot replace another window's new setting.
pub fn save_setting_file(
    path: &std::path::Path,
    key: String,
    value: serde_json::Value,
) -> Result<std::collections::HashMap<String, serde_json::Value>, String> {
    let _guard = crate::state::SETTINGS_FILE_LOCK
        .lock()
        .map_err(|e| e.to_string())?;
    let mut settings = read_settings_file(path)?;
    settings.insert(key, value);
    write_settings_file(path, &settings)?;
    replace_settings_cache(settings.clone());
    Ok(settings)
}

/// Identifier of the running app. Must match `identifier` in tauri.conf.json,
/// which a unit test checks. Used to find the config directory before Tauri
/// has started, so existing users' data can be moved in time.
const CURRENT_IDENTIFIER: &str = "io.github.abdulllrahmandev.zenith";
/// Directory name used by earlier builds. Only read to carry users' files over.
const PREVIOUS_IDENTIFIER: &str = "com.sehaz.zenith";

fn copy_dir_recursive(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Carries data over from earlier builds. Runs from main() before any window
/// exists, because a webview may read settings before the setup hook runs.
///
/// 1. First run under the current identifier: copy the previous config
///    directory across. The old directory is left in place as a backup.
/// 2. Rename old setting keys and values inside settings.json.
pub fn migrate_previous_data() {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return;
    };
    let base = std::path::PathBuf::from(appdata);
    let current = base.join(CURRENT_IDENTIFIER);
    let previous = base.join(PREVIOUS_IDENTIFIER);
    let settings_path = current.join("settings.json");

    if !settings_path.exists() && previous.is_dir() {
        match copy_dir_recursive(&previous, &current) {
            Ok(()) => crate::diagnostics::record(
                "migration",
                "copied data from the previous config directory",
            ),
            Err(e) => crate::diagnostics::record("migration", &format!("copy failed: {e}")),
        }
    }
}

/// Load settings.json into the in-memory cache. Call once at startup.
pub fn init_settings_cache(app: &tauri::AppHandle) {
    use crate::state::SETTINGS_CACHE;
    use tauri::Manager;
    let cache =
        SETTINGS_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Some(path) = app
        .path()
        .app_config_dir()
        .ok()
        .map(|p| p.join("settings.json"))
    {
        if let Ok(settings) = read_settings_file(&path) {
            crate::services::sync_hook_settings_from_map(&settings);
            if let Ok(mut cache) = cache.lock() {
                *cache = settings;
            }
        }
    }
}

/// Replace the entire settings cache (used by save_setting and the file watcher).
///
/// Uses `get_or_init` rather than `get().unwrap()`: a webview can invoke
/// `save_setting` before the setup hook has initialized the cache, and a panic
/// on the main thread inside a WebView2 callback cannot unwind, which aborts
/// the process.
pub fn replace_settings_cache(new_settings: std::collections::HashMap<String, serde_json::Value>) {
    crate::services::sync_hook_settings_from_map(&new_settings);
    let cache = crate::state::SETTINGS_CACHE
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(mut cache) = cache.lock() {
        *cache = new_settings;
    }
}

pub fn get_zenith_scale(_app: &tauri::AppHandle) -> f64 {
    get_setting_str(_app, "zenith-scale")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(1.0)
}

/// Automatic size factor for the notch on a display of the given logical
/// (DPI-independent) size. A 1920x1080 logical display gets the base size,
/// smaller displays shrink it and larger ones grow it, within limits. Must
/// stay in sync with `notchScreenFactor` in `src/notchScale.ts`.
pub fn notch_screen_factor(logical_width: f64, logical_height: f64) -> f64 {
    const BASE: f64 = 1.12;
    if !(logical_width > 0.0 && logical_height > 0.0) {
        return BASE;
    }
    let ratio = (logical_width / 1920.0).min(logical_height / 1080.0);
    let factor = BASE * ratio.sqrt().clamp(0.85, 1.25);
    (factor * 100.0).round() / 100.0
}

/// The notch's full scale on `monitor`: the user's `zenith-scale` times the
/// automatic display factor.
pub fn notch_scale_for(zenith_scale: f64, monitor: &tauri::Monitor) -> f64 {
    let sf = monitor.scale_factor();
    let size = monitor.size();
    zenith_scale * notch_screen_factor(size.width as f64 / sf, size.height as f64 / sf)
}

/// Whether the notch floats below the top edge (`zenith-notch-floating`, on by default).
pub fn notch_floating(app: &tauri::AppHandle) -> bool {
    get_setting_str(app, "zenith-notch-floating").as_deref() != Some("false")
}

/// Height in CSS px of the top strip the notch reserves in fixed mode.
pub fn notch_reserved_height(floating: bool) -> f64 {
    if floating {
        50.0
    } else {
        40.0
    }
}

/// Read any string value from the settings cache. Returns None if the key is absent.
pub fn get_setting_str(_app: &tauri::AppHandle, key: &str) -> Option<String> {
    let cache = crate::state::SETTINGS_CACHE.get()?;
    let guard = cache.lock().ok()?;
    guard.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}

fn dock_setting_enabled(value: Option<&serde_json::Value>) -> bool {
    value.is_some_and(|value| value.as_str() == Some("true"))
}

/// An absent setting uses the fresh-install default (disabled); only an explicit
/// string "true" enables the dock and takes over from Windows' taskbar.
pub fn dock_enabled() -> bool {
    crate::state::SETTINGS_CACHE.get().is_some_and(|cache| {
        cache
            .lock()
            .map(|settings| dock_setting_enabled(settings.get("zenith-dock-enabled")))
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::notch_screen_factor;

    static TEST_SETTINGS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn test_settings_path() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "zenith-settings-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).expect("create test directory");
        dir.join("settings.json")
    }

    #[test]
    fn notch_factor_follows_display_size() {
        assert_eq!(notch_screen_factor(1920.0, 1080.0), 1.12);
        // Small laptop: shrinks, but not below the floor.
        assert_eq!(notch_screen_factor(1366.0, 768.0), 0.95);
        // 1440p: grows.
        assert_eq!(notch_screen_factor(2560.0, 1440.0), 1.29);
        // Ultrawide is limited by its height.
        assert_eq!(notch_screen_factor(3440.0, 1440.0), 1.29);
        // Very large displays are capped.
        assert_eq!(notch_screen_factor(3840.0, 2160.0), 1.4);
        assert_eq!(notch_screen_factor(0.0, 0.0), 1.12);
    }

    #[test]
    fn settings_bom_is_read_and_a_damaged_file_is_never_overwritten() {
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap();
        let path = test_settings_path();
        std::fs::write(&path, "\u{feff}{\"zenith-existing\":\"true\"}").unwrap();
        let settings = super::read_settings_file(&path).unwrap();
        assert_eq!(settings["zenith-existing"], "true");

        super::save_setting_file(&path, "zenith-new".into(), "false".into()).unwrap();
        let settings = super::read_settings_file(&path).unwrap();
        assert_eq!(settings.len(), 2);

        std::fs::write(&path, "{invalid").unwrap();
        assert!(super::save_setting_file(&path, "zenith-another".into(), "true".into()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{invalid");
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn simultaneous_setting_saves_keep_every_key() {
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap();
        let path = test_settings_path();
        let workers: Vec<_> = (0..12)
            .map(|index| {
                let path = path.clone();
                std::thread::spawn(move || {
                    super::save_setting_file(
                        &path,
                        format!("zenith-key-{index}"),
                        serde_json::json!(index.to_string()),
                    )
                    .unwrap();
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(super::read_settings_file(&path).unwrap().len(), 12);
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn replace_settings_cache_before_init_does_not_panic() {
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap();
        use super::replace_settings_cache;
        use crate::state::SETTINGS_CACHE;

        // Mirrors a webview invoking save_setting before the setup hook has
        // initialized the cache.
        let mut settings = std::collections::HashMap::new();
        settings.insert("zenith-test".to_string(), serde_json::json!("true"));
        replace_settings_cache(settings);

        let cache = SETTINGS_CACHE.get().expect("cache initialized");
        let guard = cache.lock().expect("cache lock");
        assert_eq!(
            guard.get("zenith-test").and_then(|value| value.as_str()),
            Some("true")
        );
    }

    #[test]
    fn dock_setting_defaults_off_and_accepts_explicit_true() {
        use super::dock_setting_enabled;

        assert!(!dock_setting_enabled(None));
        assert!(dock_setting_enabled(Some(&serde_json::json!("true"))));
        assert!(!dock_setting_enabled(Some(&serde_json::json!("false"))));
        assert!(!dock_setting_enabled(Some(&serde_json::json!("invalid"))));
        assert!(!dock_setting_enabled(Some(&serde_json::json!(true))));
    }

    #[test]
    fn current_identifier_matches_tauri_config() {
        let config = include_str!("../../tauri.conf.json");
        assert!(config.contains(&format!("\"identifier\": \"{}\"", super::CURRENT_IDENTIFIER)));
    }

    #[test]
    fn atomic_write_file_replaces_existing_file_and_cleans_up_temp() {
        let path = test_settings_path();
        let dir = path.parent().unwrap().to_path_buf();
        std::fs::write(&path, b"original").unwrap();

        super::atomic_write_file(&path, b"updated-payload").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"updated-payload");

        let leftover_tmps: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "leftover temp files: {leftover_tmps:?}"
        );

        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn atomic_write_file_preserves_existing_file_on_parent_or_replace_failure() {
        let missing_parent = std::env::temp_dir().join(format!(
            "zenith-missing-parent-{}-{}",
            std::process::id(),
            crate::utils::get_now_ms()
        ));
        let err = super::atomic_write_file(&missing_parent.join("state.json"), b"data");
        assert!(err.is_err());

        use std::os::windows::fs::OpenOptionsExt;

        let path = test_settings_path();
        let dir = path.parent().unwrap().to_path_buf();
        std::fs::write(&path, b"keep-me").unwrap();
        let lock_handle = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();

        let replace_err = super::atomic_write_file(&path, b"overwrite-attempt");
        assert!(replace_err.is_err());
        drop(lock_handle);

        assert_eq!(std::fs::read(&path).unwrap(), b"keep-me");
        let leftover_tmps: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "leftover temp files: {leftover_tmps:?}"
        );

        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
