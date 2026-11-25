use super::ole_drop::{
    is_converter_session_current, prepare_converter_overlay_open, CONVERTER_DRAG_IS_BROWSER,
    CONVERTER_OVERLAY_OPEN,
};
use super::state::normalize_directory_hints_for_ui;
use super::CONVERTER_SHUTTING_DOWN;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

// ─── Explorer Context Menu & CLI `--convert` Handoff ─────────────────────────

const EXPLORER_FILE_SHELL_KEY: &str = r"Software\Classes\*\shell\ZenithConvert";
const EXPLORER_DIR_SHELL_KEY: &str = r"Software\Classes\Directory\shell\ZenithConvert";
const EXPLORER_MENU_LABEL: &str = "Convert with Zenith";
const CLI_HANDOFF_MUTEX_NAME: &str = "ZenithConverterHandoffLock";
const CURRENT_APP_IDENTIFIER: &str = "io.github.abdulllrahmandev.zenith";

pub fn parse_convert_cli_args<I: IntoIterator<Item = String>>(args: I) -> Vec<String> {
    let mut found_flag = false;
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for raw in args {
        let trimmed = raw.trim();
        if !found_flag {
            if trimmed.eq_ignore_ascii_case("--convert") {
                found_flag = true;
            }
            continue;
        }
        if trimmed.is_empty()
            || trimmed.starts_with("--")
            || matches!(trimmed, "-h" | "-v" | "-?")
        {
            continue;
        }
        let owned = trimmed.to_string();
        if seen.insert(owned.clone()) {
            out.push(owned);
        }
    }
    out
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn reg_set_sz(
    hkey: windows::Win32::System::Registry::HKEY,
    value_name: Option<&str>,
    data: &str,
) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegSetValueExW, REG_SZ};

    let name_wide = value_name.map(to_wide_null);
    let data_wide = to_wide_null(data);
    let byte_slice = unsafe {
        std::slice::from_raw_parts(
            data_wide.as_ptr() as *const u8,
            data_wide.len() * std::mem::size_of::<u16>(),
        )
    };
    let name_ptr = name_wide
        .as_ref()
        .map(|w| PCWSTR(w.as_ptr()))
        .unwrap_or_else(PCWSTR::null);
    let err = unsafe { RegSetValueExW(hkey, name_ptr, None, REG_SZ, Some(byte_slice)) };
    if err.0 != 0 {
        return Err(format!(
            "REGISTRY_ERROR: RegSetValueExW failed with code {}",
            err.0
        ));
    }
    Ok(())
}

fn write_hkcu_shell_entry(
    subkey: &str,
    label: &str,
    icon: &str,
    command: &str,
) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE,
    };

    let subkey_wide = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let err = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_wide.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if err.0 != 0 {
        return Err(format!(
            "REGISTRY_ERROR: Failed to create HKCU\\{subkey} (code {})",
            err.0
        ));
    }
    let write_parent = (|| -> Result<(), String> {
        reg_set_sz(hkey, None, label)?;
        reg_set_sz(hkey, Some("Icon"), icon)?;
        Ok(())
    })();
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    write_parent?;

    let cmd_subkey = format!("{subkey}\\command");
    let cmd_wide = to_wide_null(&cmd_subkey);
    let mut cmd_hkey = HKEY::default();
    let err = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(cmd_wide.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut cmd_hkey,
            None,
        )
    };
    if err.0 != 0 {
        return Err(format!(
            "REGISTRY_ERROR: Failed to create HKCU\\{cmd_subkey} (code {})",
            err.0
        ));
    }
    let write_cmd = reg_set_sz(cmd_hkey, None, command);
    unsafe {
        let _ = RegCloseKey(cmd_hkey);
    }
    write_cmd
}

fn delete_hkcu_shell_entry(subkey: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};

    let subkey_wide = to_wide_null(subkey);
    let err = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(subkey_wide.as_ptr())) };
    if err.0 != 0 && err != ERROR_FILE_NOT_FOUND && err != ERROR_PATH_NOT_FOUND {
        return Err(format!(
            "REGISTRY_ERROR: Failed to remove HKCU\\{subkey} (code {})",
            err.0
        ));
    }
    Ok(())
}

fn hkcu_shell_entry_exists(subkey: &str) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };

    let subkey_wide = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let err = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_wide.as_ptr()),
            None,
            KEY_READ,
            &mut hkey,
        )
    };
    if err.0 == 0 {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        true
    } else {
        false
    }
}

pub fn apply_explorer_menu_registry(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("REGISTRY_ERROR: Failed to resolve executable path: {e}"))?;
        let exe_raw = exe_path.to_string_lossy();
        let exe_clean = exe_raw.strip_prefix(r"\\?\").unwrap_or(&exe_raw);
        let icon = format!("{exe_clean},0");
        let cmd = format!("\"{exe_clean}\" --convert \"%1\"");
        write_hkcu_shell_entry(EXPLORER_FILE_SHELL_KEY, EXPLORER_MENU_LABEL, &icon, &cmd)?;
        if let Err(err) =
            write_hkcu_shell_entry(EXPLORER_DIR_SHELL_KEY, EXPLORER_MENU_LABEL, &icon, &cmd)
        {
            let _ = delete_hkcu_shell_entry(EXPLORER_FILE_SHELL_KEY);
            return Err(err);
        }
    } else {
        delete_hkcu_shell_entry(EXPLORER_FILE_SHELL_KEY)?;
        delete_hkcu_shell_entry(EXPLORER_DIR_SHELL_KEY)?;
    }
    Ok(())
}

pub fn sync_explorer_menu_from_settings(app: &AppHandle) {
    let enabled = crate::utils::get_setting_str(app, "zenith-converter-explorer-menu")
        .is_some_and(|v| v == "true");

    if enabled
        || hkcu_shell_entry_exists(EXPLORER_FILE_SHELL_KEY)
        || hkcu_shell_entry_exists(EXPLORER_DIR_SHELL_KEY)
    {
        if let Err(err) = apply_explorer_menu_registry(enabled) {
            eprintln!("Failed to sync Windows Explorer context menu: {err}");
        }
    }
}

#[tauri::command]
pub async fn converter_toggle_explorer_menu(
    app: AppHandle,
    enabled: bool,
) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || apply_explorer_menu_registry(enabled))
        .await
        .map_err(|e| format!("REGISTRY_ERROR: {e}"))??;

    crate::commands::persist_setting_and_emit(
        &app,
        "zenith-converter-explorer-menu".to_string(),
        serde_json::Value::String(if enabled { "true" } else { "false" }.to_string()),
    )?;
    Ok(enabled)
}

fn cli_handoff_file_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join(CURRENT_APP_IDENTIFIER)
            .join("converter")
            .join("cli-handoff.json"),
    )
}

struct NamedMutexGuard(windows::Win32::Foundation::HANDLE);

impl Drop for NamedMutexGuard {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::ReleaseMutex;
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

fn acquire_cli_handoff_mutex() -> Option<NamedMutexGuard> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};

    let name_wide = to_wide_null(CLI_HANDOFF_MUTEX_NAME);
    unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(name_wide.as_ptr())).ok()?;
        let wait = WaitForSingleObject(handle, 2000);
        // WAIT_OBJECT_0 (0) or WAIT_ABANDONED (0x80) both grant ownership.
        if wait.0 == 0 || wait.0 == 0x80 {
            Some(NamedMutexGuard(handle))
        } else {
            let _ = CloseHandle(handle);
            None
        }
    }
}

pub fn write_cli_handoff_paths(paths: &[String]) -> Result<(), String> {
    let Some(file_path) = cli_handoff_file_path() else {
        return Err("APPDATA environment variable is missing".to_string());
    };
    let _guard = acquire_cli_handoff_mutex();

    if let Some(parent) = file_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let mut merged: Vec<String> = match std::fs::read_to_string(&file_path) {
        Ok(raw) => serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    for p in paths {
        let trimmed = p.trim();
        if !trimmed.is_empty() && !merged.iter().any(|existing| existing == trimmed) {
            merged.push(trimmed.to_string());
        }
    }

    let json = serde_json::to_string(&merged).map_err(|e| e.to_string())?;
    crate::utils::atomic_write_file(&file_path, json.as_bytes())?;
    Ok(())
}

pub fn take_cli_handoff_paths() -> Vec<String> {
    let Some(file_path) = cli_handoff_file_path() else {
        return Vec::new();
    };
    let _guard = acquire_cli_handoff_mutex();

    let paths = match std::fs::read_to_string(&file_path) {
        Ok(raw) => serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let _ = std::fs::remove_file(&file_path);
    paths
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

struct CliBatchState {
    pending: Vec<String>,
    generation: u64,
    startup_pending: bool,
}

static CLI_BATCH_ACCUMULATOR: Mutex<CliBatchState> = Mutex::new(CliBatchState {
    pending: Vec::new(),
    generation: 0,
    startup_pending: false,
});

const CLI_BATCH_QUIET_MS: u64 = 150;
const CLI_SPLASH_WAIT_STEP_MS: u64 = 150;
const CLI_SPLASH_WAIT_MAX_ATTEMPTS: usize = 120;

fn normalize_cli_dedup_key(raw: &str) -> String {
    let replaced = raw.trim().replace('/', "\\");
    let stripped = if replaced.len() > 3 {
        replaced.trim_end_matches('\\')
    } else {
        replaced.as_str()
    };
    stripped.to_ascii_lowercase()
}

fn merge_cli_batch_paths(existing: &mut Vec<String>, incoming: Vec<String>) {
    let mut seen: HashSet<String> = existing
        .iter()
        .map(|p| normalize_cli_dedup_key(p))
        .filter(|k| !k.is_empty())
        .collect();
    for raw in incoming {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = normalize_cli_dedup_key(trimmed);
        if !key.is_empty() && seen.insert(key) {
            existing.push(trimmed.to_string());
        }
    }
}

fn spawn_cli_batch_flush(app: AppHandle, expected_gen: u64) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(CLI_BATCH_QUIET_MS)).await;

        for _ in 0..CLI_SPLASH_WAIT_MAX_ATTEMPTS {
            if crate::state::SHUTTING_DOWN.load(Ordering::Acquire)
                || CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire)
            {
                return;
            }
            let still_current = CLI_BATCH_ACCUMULATOR
                .lock()
                .map(|st| st.generation == expected_gen && !st.startup_pending)
                .unwrap_or(false);
            if !still_current {
                return;
            }
            if app.get_webview_window("overlay").is_some()
                && !crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(CLI_SPLASH_WAIT_STEP_MS)).await;
        }

        if crate::state::SHUTTING_DOWN.load(Ordering::Acquire)
            || CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire)
        {
            return;
        }

        let overlay_ready = app.get_webview_window("overlay").is_some()
            && !crate::state::OVERLAY_IN_SPLASH.load(Ordering::Relaxed);

        let drained = {
            let Ok(mut st) = CLI_BATCH_ACCUMULATOR.lock() else {
                return;
            };
            if st.generation != expected_gen || st.startup_pending {
                return;
            }
            if !overlay_ready {
                st.pending.clear();
                return;
            }
            std::mem::take(&mut st.pending)
        };

        if !drained.is_empty() {
            open_converter_donut_from_cli(&app, drained);
        }
    });
}

pub fn begin_cli_startup_batch(initial_paths: &[String]) {
    if let Ok(mut st) = CLI_BATCH_ACCUMULATOR.lock() {
        st.startup_pending = true;
        st.generation = st.generation.wrapping_add(1);
        merge_cli_batch_paths(&mut st.pending, initial_paths.to_vec());
    }
}

pub fn finish_cli_startup_batch(app: &AppHandle) {
    let flush_gen = {
        let Ok(mut st) = CLI_BATCH_ACCUMULATOR.lock() else {
            return;
        };
        st.startup_pending = false;
        if st.pending.is_empty() {
            None
        } else {
            st.generation = st.generation.wrapping_add(1);
            Some(st.generation)
        }
    };
    if let Some(gen) = flush_gen {
        spawn_cli_batch_flush(app.clone(), gen);
    }
}

pub fn cancel_cli_startup_batch() {
    if let Ok(mut st) = CLI_BATCH_ACCUMULATOR.lock() {
        st.startup_pending = false;
        st.pending.clear();
        st.generation = st.generation.wrapping_add(1);
    }
}

pub fn enqueue_cli_convert_paths(app: &AppHandle, paths: Vec<String>) {
    if paths.is_empty()
        || crate::state::SHUTTING_DOWN.load(Ordering::Acquire)
        || CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire)
    {
        return;
    }
    let flush_gen = {
        let Ok(mut st) = CLI_BATCH_ACCUMULATOR.lock() else {
            return;
        };
        merge_cli_batch_paths(&mut st.pending, paths);
        if st.pending.is_empty() || st.startup_pending {
            None
        } else {
            st.generation = st.generation.wrapping_add(1);
            Some(st.generation)
        }
    };
    if let Some(gen) = flush_gen {
        spawn_cli_batch_flush(app.clone(), gen);
    }
}

pub fn open_converter_donut_from_cli(app: &AppHandle, paths: Vec<String>) {
    if crate::state::SHUTTING_DOWN.load(Ordering::Acquire)
        || CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire)
    {
        return;
    }
    let clean_paths = normalize_directory_hints_for_ui(paths);
    if clean_paths.is_empty() {
        return;
    }

    let mut pt = windows::Win32::Foundation::POINT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
    }

    CONVERTER_DRAG_IS_BROWSER.store(false, Ordering::Relaxed);
    let session_id = prepare_converter_overlay_open();
    crate::commands::show_overlay_for_converter(app, pt.x, pt.y, session_id);

    if !is_converter_session_current(session_id) || !CONVERTER_OVERLAY_OPEN.load(Ordering::Acquire) {
        return;
    }

    let (x, y) = crate::services::screen_to_radial_css(pt.x, pt.y);
    let _ = app.emit_to(
        "overlay",
        "converter-donut-open",
        serde_json::json!({
            "x": x,
            "y": y,
            "paths": clean_paths,
            "virtualNames": Vec::<String>::new(),
            "urls": Vec::<String>::new(),
            "isBrowserDrag": false,
            "fromCli": true,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_convert_cli_args_extracts_paths_after_flag() {
        assert_eq!(
            parse_convert_cli_args(vec![
                "Zenith.exe".to_string(),
                "--convert".to_string(),
                r"C:\a.png".to_string(),
                r"D:\b.docx".to_string(),
            ]),
            vec![r"C:\a.png".to_string(), r"D:\b.docx".to_string()]
        );
        assert_eq!(
            parse_convert_cli_args(vec![
                "Zenith.exe".to_string(),
                "--convert".to_string(),
                "".to_string(),
                "--self-flag".to_string(),
                r"C:\c.webp".to_string(),
            ]),
            vec![r"C:\c.webp".to_string()]
        );
        assert!(parse_convert_cli_args(vec!["Zenith.exe".to_string()]).is_empty());
    }

    #[test]
    fn parse_convert_cli_args_deduplicates_and_handles_case() {
        assert_eq!(
            parse_convert_cli_args(vec![
                "Zenith.exe".to_string(),
                "--CONVERT".to_string(),
                r"C:\photo.png".to_string(),
                r"C:\photo.png".to_string(),
                "-h".to_string(),
                r"D:\Docs".to_string(),
            ]),
            vec![r"C:\photo.png".to_string(), r"D:\Docs".to_string()]
        );
    }

    #[test]
    fn merge_cli_batch_paths_coalesces_and_deduplicates_across_case_and_slashes() {
        let mut acc = vec![r"C:\Photos\a.png".to_string()];
        merge_cli_batch_paths(
            &mut acc,
            vec![
                "c:/photos/a.png".to_string(),
                r"  C:\Photos\b.jpg  ".to_string(),
                "".to_string(),
                r"D:\Folder\".to_string(),
            ],
        );
        merge_cli_batch_paths(&mut acc, vec![r"d:\folder".to_string(), r"C:\Photos\c.webp".to_string()]);
        assert_eq!(
            acc,
            vec![
                r"C:\Photos\a.png".to_string(),
                r"C:\Photos\b.jpg".to_string(),
                r"D:\Folder\".to_string(),
                r"C:\Photos\c.webp".to_string(),
            ]
        );
    }
}
