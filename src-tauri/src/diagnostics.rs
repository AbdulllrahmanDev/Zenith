use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

const MAX_LOG_BYTES: u64 = 1024 * 1024;
static LOG_PATH: OnceLock<Mutex<PathBuf>> = OnceLock::new();

pub fn initialize() {
    let Some(local_data) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let directory = PathBuf::from(local_data).join("io.github.abdulllrahmandev.zenith");
    if fs::create_dir_all(&directory).is_err() {
        return;
    }
    let _ = LOG_PATH.set(Mutex::new(directory.join("diagnostics.log")));

    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|location| format!("{}:{}", location.file(), location.line()))
            .unwrap_or_else(|| "unknown".into());
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|value| (*value).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".into());
        record("panic", &format!("at={location} message={message}"));
        previous_hook(info);
    }));
    record("startup", concat!("version=", env!("CARGO_PKG_VERSION")));
}

pub fn record(event: &str, detail: &str) {
    let Some(path) = LOG_PATH.get() else {
        return;
    };
    // Threads log at the same moment during startup, so wait briefly for the
    // lock rather than dropping the line. The wait is bounded, so a panic
    // raised while this thread already holds the lock can't deadlock.
    let mut attempts = 0;
    let path = loop {
        match path.try_lock() {
            Ok(path) => break path,
            // A thread that panicked mid-write leaves the path itself intact.
            Err(std::sync::TryLockError::Poisoned(poisoned)) => break poisoned.into_inner(),
            Err(_) if attempts < 50 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            Err(_) => return,
        }
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let detail: String = detail
        .chars()
        .take(500)
        .map(|ch| if ch == '\r' || ch == '\n' { ' ' } else { ch })
        .collect();
    let line = format!(
        "{}.{:03} pid={} {} {}\n",
        now.as_secs(),
        now.subsec_millis(),
        std::process::id(),
        event,
        detail
    );
    let _ = append_line(&path, &line);
}

fn append_line(path: &Path, line: &str) -> io::Result<()> {
    if fs::metadata(path)
        .map(|metadata| metadata.len() + line.len() as u64 > MAX_LOG_BYTES)
        .unwrap_or(false)
    {
        let previous = path.with_extension("log.old");
        let _ = fs::remove_file(&previous);
        fs::rename(path, previous)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())
}

const BACKUP_ALLOWED_FILES: [&str; 3] = ["settings.json", "tasks_store.json", "ai_chats.json"];
const BACKUP_THROTTLE_SECS: u64 = 30;
static BACKUP_LAST_ROTATED: LazyLock<Mutex<HashMap<PathBuf, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn rotate_auto_backup(path: &Path) {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    if !BACKUP_ALLOWED_FILES.contains(&name) {
        return;
    }
    if !fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false) {
        return;
    }
    if let Ok(mut guard) = BACKUP_LAST_ROTATED.lock() {
        let now = Instant::now();
        if let Some(prev) = guard.get(path) {
            if now.duration_since(*prev) < Duration::from_secs(BACKUP_THROTTLE_SECS) {
                return;
            }
        }
        guard.insert(path.to_path_buf(), now);
    }
    rotate_auto_backup_unthrottled(path);
}

pub fn rotate_auto_backup_unthrottled(path: &Path) {
    let Some(parent) = path.parent() else {
        return;
    };
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    if !fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false) {
        return;
    }
    let backups_dir = parent.join("backups");
    if fs::create_dir_all(&backups_dir).is_err() {
        return;
    }
    let slot3 = backups_dir.join(format!("{name}.bak.3"));
    let slot2 = backups_dir.join(format!("{name}.bak.2"));
    let slot1 = backups_dir.join(format!("{name}.bak.1"));

    if slot2.exists() {
        let _ = fs::copy(&slot2, &slot3);
    }
    if slot1.exists() {
        let _ = fs::copy(&slot1, &slot2);
    }
    let _ = fs::copy(path, &slot1);
}

#[derive(Clone, Serialize)]
pub struct BackupEntry {
    pub file_name: String,
    pub slot: u8,
    pub modified_ms: u64,
    pub size_bytes: u64,
}

#[derive(Clone, Serialize)]
pub struct SystemDiagnostics {
    pub version: String,
    pub autostart_enabled: bool,
    pub notifications_enabled: bool,
    pub mouse_hook_active: bool,
    pub local_ai_installed: bool,
    pub recent_logs: Vec<String>,
}

#[tauri::command]
pub fn list_auto_backups(app: AppHandle) -> Result<Vec<BackupEntry>, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    let backups_dir = dir.join("backups");
    let mut entries = Vec::new();
    if !backups_dir.exists() {
        return Ok(entries);
    }
    for file_name in BACKUP_ALLOWED_FILES {
        for slot in 1u8..=3u8 {
            let p = backups_dir.join(format!("{file_name}.bak.{slot}"));
            if let Ok(meta) = fs::metadata(&p) {
                let modified_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                entries.push(BackupEntry {
                    file_name: file_name.to_string(),
                    slot,
                    modified_ms,
                    size_bytes: meta.len(),
                });
            }
        }
    }
    Ok(entries)
}

#[tauri::command]
pub fn restore_auto_backup(app: AppHandle, file_name: String, slot: u8) -> Result<(), String> {
    if !BACKUP_ALLOWED_FILES.contains(&file_name.as_str()) {
        return Err("Unsupported backup file".to_string());
    }
    if !(1..=3).contains(&slot) {
        return Err("Invalid backup slot".to_string());
    }
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    let backup_path = dir.join("backups").join(format!("{file_name}.bak.{slot}"));
    let target_path = dir.join(&file_name);
    let bytes = fs::read(&backup_path).map_err(|e| format!("Failed to read backup: {e}"))?;
    crate::utils::atomic_write_file(&target_path, &bytes)?;

    if file_name == "settings.json" {
        if let Ok(parsed) = crate::utils::read_settings_file(&target_path) {
            if let Some(cache) = crate::state::SETTINGS_CACHE.get() {
                if let Ok(mut guard) = cache.lock() {
                    *guard = parsed.clone();
                }
            }
            for (k, v) in parsed {
                let _ = app.emit(
                    "settings-external-changed",
                    serde_json::json!({ "key": k, "value": v }),
                );
            }
        }
    }
    record(
        "backup_restore",
        &format!("file={file_name} slot={slot}"),
    );
    Ok(())
}

#[tauri::command]
pub fn get_system_diagnostics(app: AppHandle) -> SystemDiagnostics {
    let autostart_enabled = crate::commands::get_autostart_enabled(app.clone());
    let notifications_enabled = crate::state::SETTINGS_CACHE
        .get()
        .and_then(|c| c.lock().ok())
        .and_then(|g| g.get("zenith-notifications-enabled").cloned())
        .and_then(|v| v.as_str().map(|s| s != "false"))
        .unwrap_or(true);
    let mouse_hook_active = app.get_webview_window("main").is_some();
    let local_ai_installed = std::env::var_os("LOCALAPPDATA")
        .map(|d| {
            PathBuf::from(d)
                .join("io.github.abdulllrahmandev.zenith")
                .join("local-ai")
                .exists()
        })
        .unwrap_or(false);

    let recent_logs = LOG_PATH
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|p| fs::read_to_string(&*p).ok())
        .map(|content| {
            let lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
            let start = lines.len().saturating_sub(40);
            lines[start..].to_vec()
        })
        .unwrap_or_default();

    SystemDiagnostics {
        version: env!("CARGO_PKG_VERSION").to_string(),
        autostart_enabled,
        notifications_enabled,
        mouse_hook_active,
        local_ai_installed,
        recent_logs,
    }
}

#[tauri::command]
pub fn reset_system_hooks(app: AppHandle) -> Result<(), String> {
    crate::commands::restore_overlay_click_through(&app);
    crate::services::reconcile_main_appbar(&app);
    record("diagnostics_reset_hooks", "manual reset from Settings");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{append_line, MAX_LOG_BYTES};

    #[test]
    fn log_rotates_before_exceeding_limit() {
        let directory = std::env::temp_dir().join(format!(
            "zenith-log-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("diagnostics.log");
        std::fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize]).unwrap();
        append_line(&path, "new event\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new event\n");
        assert_eq!(
            std::fs::metadata(path.with_extension("log.old"))
                .unwrap()
                .len(),
            MAX_LOG_BYTES
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(path.with_extension("log.old")).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn rolling_backups_keep_three_slots() {
        let dir = std::env::temp_dir().join(format!(
            "zenith-backup-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("settings.json");

        std::fs::write(&target, "{\"v\":1}").unwrap();
        super::rotate_auto_backup_unthrottled(&target);
        std::fs::write(&target, "{\"v\":2}").unwrap();
        super::rotate_auto_backup_unthrottled(&target);
        std::fs::write(&target, "{\"v\":3}").unwrap();
        super::rotate_auto_backup_unthrottled(&target);

        let backups = dir.join("backups");
        assert_eq!(std::fs::read_to_string(backups.join("settings.json.bak.1")).unwrap(), "{\"v\":3}");
        assert_eq!(std::fs::read_to_string(backups.join("settings.json.bak.2")).unwrap(), "{\"v\":2}");
        assert_eq!(std::fs::read_to_string(backups.join("settings.json.bak.3")).unwrap(), "{\"v\":1}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
