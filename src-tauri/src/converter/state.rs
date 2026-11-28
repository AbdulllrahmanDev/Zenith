use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

#[allow(unused_imports)]
use super::{cli::*, drop_target::*, engines::*, overlay::*, types::*, watch::*};

pub(super) const MAX_THUMBNAIL_SOURCE_BYTES: u64 = 32 * 1024 * 1024;
pub(super) static STATE_FILE_LOCK: Mutex<()> = Mutex::new(());

pub(super) fn load_converter_state_unlocked(state_file: &Path) -> Result<ConverterState, String> {
    let raw = match std::fs::read_to_string(state_file) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ConverterState::default());
        }
        Err(err) => {
            return Err(format!(
                "STATE_IO_ERROR: Failed to read {}: {err}",
                state_file.display()
            ));
        }
    };

    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Err(format!(
            "STATE_CORRUPT: Converter state file {} is empty",
            state_file.display()
        ));
    }

    serde_json::from_str::<ConverterState>(trimmed).map_err(|err| {
        format!(
            "STATE_CORRUPT: Failed to parse converter state at {}: {err}",
            state_file.display()
        )
    })
}

pub(super) fn normalize_state_recent(state: &mut ConverterState) {
    state
        .recent
        .sort_by_key(|entry| std::cmp::Reverse(entry.timestamp_ms));
    if state.recent.len() > MAX_RECENT_CONVERSIONS {
        state.recent.truncate(MAX_RECENT_CONVERSIONS);
    }
}

pub(super) fn save_converter_state_atomic_unlocked(
    state_file: &Path,
    state: &mut ConverterState,
) -> Result<(), String> {
    normalize_state_recent(state);

    let Some(parent) = state_file.parent() else {
        return Err("STATE_IO_ERROR: Invalid converter state path".to_string());
    };
    std::fs::create_dir_all(parent).map_err(|err| {
        format!(
            "STATE_IO_ERROR: Failed to create converter state folder {}: {err}",
            parent.display()
        )
    })?;

    let json = serde_json::to_string_pretty(state)
        .map_err(|err| format!("STATE_SERIALIZE_ERROR: {err}"))?;

    let tmp_name = format!(
        "{}.tmp.{}.{}",
        state_file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("state.json"),
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let tmp_path = parent.join(tmp_name);

    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "STATE_IO_ERROR: Failed to write temp state {}: {err}",
            tmp_path.display()
        ));
    }

    if let Err(err) = std::fs::rename(&tmp_path, state_file) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "STATE_IO_ERROR: Failed to finalize converter state {}: {err}",
            state_file.display()
        ));
    }

    Ok(())
}

pub fn load_converter_state(paths: &ConverterPaths) -> Result<ConverterState, String> {
    let _guard = STATE_FILE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    load_converter_state_unlocked(&paths.state_file)
}

#[allow(dead_code)]
pub fn save_converter_state_atomic(
    paths: &ConverterPaths,
    state: &mut ConverterState,
) -> Result<(), String> {
    let _guard = STATE_FILE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    save_converter_state_atomic_unlocked(&paths.state_file, state)
}

pub fn update_converter_state<F>(
    paths: &ConverterPaths,
    mutate: F,
) -> Result<ConverterState, String>
where
    F: FnOnce(&mut ConverterState),
{
    let _guard = STATE_FILE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut state = load_converter_state_unlocked(&paths.state_file)?;
    mutate(&mut state);
    save_converter_state_atomic_unlocked(&paths.state_file, &mut state)?;
    Ok(state)
}

pub fn generate_thumbnail_data_url(path: &Path) -> Option<String> {
    use base64::Engine;

    let thumb =
        decode_image_with_limits(path, MAX_THUMBNAIL_SOURCE_BYTES, 8192, 256 * 1024 * 1024)
            .ok()?
            .thumbnail(64, 64);
    let mut png = Vec::new();
    thumb
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;

    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&png)
    ))
}

pub(super) fn infer_output_format(output_path: &str, req: &ConvertRequest) -> String {
    let trimmed_out = output_path.trim();
    if !trimmed_out.is_empty() {
        let p = Path::new(trimmed_out);
        if p.is_dir() {
            return "folder".to_string();
        }
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            let lower = name.to_ascii_lowercase();
            for compound in ["tar.gz", "tar.bz2", "tar.xz", "tar.zst", "kepub.epub"] {
                if lower.ends_with(&format!(".{compound}")) {
                    return compound.to_string();
                }
            }
        }
        if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            let clean = ext.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                return clean;
            }
        }
    }

    let req_to = req.to.trim().trim_start_matches('.').to_ascii_lowercase();
    if !req_to.is_empty() && req_to != "*" && req_to != "*audio" {
        return req_to;
    }
    if req_to == "*audio" {
        return "audio".to_string();
    }
    req.preset
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("file")
        .to_ascii_lowercase()
}

pub(super) fn build_recent_entries(req: &ConvertRequest, files: &[ConvertedFileItem]) -> Vec<RecentConversion> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    files
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| {
            let status = item.state.trim().to_ascii_lowercase();
            if status == "cancelled" {
                return None;
            }
            let src_path = Path::new(&item.source);
            let source_name = src_path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&item.source)
                .to_string();
            let source_ext = src_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            let output_path = item.outputs.first().cloned().unwrap_or_default();
            let output_format = infer_output_format(&output_path, req);
            let thumbnail_data_url = if !output_path.is_empty() && status == "done" {
                generate_thumbnail_data_url(Path::new(&output_path))
            } else {
                None
            };

            Some(RecentConversion {
                id: format!("{}-{}-{}", req.job_id, idx, now_ms),
                source_path: item.source.clone(),
                source_name,
                source_ext,
                output_path,
                output_format,
                timestamp_ms: now_ms,
                thumbnail_data_url,
                status: if status.is_empty() {
                    "done".to_string()
                } else {
                    status
                },
            })
        })
        .collect()
}

pub(super) async fn record_conversion_history(
    app: &AppHandle,
    paths: &ConverterPaths,
    req: &ConvertRequest,
    files: &[ConvertedFileItem],
) {
    if files.is_empty() {
        return;
    }
    let paths_clone = paths.clone();
    let req_clone = req.clone();
    let files_clone = files.to_vec();

    let res = tokio::task::spawn_blocking(move || -> Result<Option<ConverterState>, String> {
        let entries = build_recent_entries(&req_clone, &files_clone);
        if entries.is_empty() {
            return Ok(None);
        }
        let updated = update_converter_state(&paths_clone, |state| {
            for entry in entries.into_iter().rev() {
                state.recent.insert(0, entry);
            }
        })?;
        Ok(Some(updated))
    })
    .await;

    match res {
        Ok(Ok(Some(updated))) => {
            let _ = app.emit("converter-state-changed", &updated);
        }
        Ok(Ok(None)) => {}
        Ok(Err(err)) => {
            eprintln!("Failed to record converter history: {err}");
        }
        Err(err) => {
            eprintln!("Converter history task failed: {err}");
        }
    }
}

pub(super) fn sanitize_profile(mut profile: ToolbarProfileState) -> ToolbarProfileState {
    profile.id = profile.id.trim().to_string();
    profile.category = profile.category.trim().to_string();
    profile.label = profile.label.trim().to_string();
    profile.primary_ids = profile
        .primary_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    profile.secondary_ids = profile
        .secondary_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    profile
}

pub(super) fn sanitize_preset(mut preset: ConverterPresetConfig) -> ConverterPresetConfig {
    preset.id = preset.id.trim().to_string();
    preset.name = preset.name.trim().to_string();
    preset.target_format = preset.target_format.trim().trim_start_matches('.').to_ascii_lowercase();
    preset.quality = preset.quality.map(|q| q.clamp(1, 100));
    preset.pages = preset
        .pages
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    preset.split_every = preset.split_every.filter(|&n| n > 0);
    preset.split_parts = if preset.split_every.is_some() {
        None
    } else {
        preset.split_parts.filter(|&n| n >= 2)
    };
    preset.conflict = preset
        .conflict
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| matches!(s.as_str(), "rename" | "overwrite" | "skip"));
    preset.iso_filesystem = preset
        .iso_filesystem
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| matches!(s.as_str(), "joliet" | "udf201"));
    preset.iso_label = preset
        .iso_label
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    preset
}

#[tauri::command]
pub async fn converter_get_state(app: AppHandle) -> Result<ConverterState, String> {
    let paths = resolve_converter_paths(&app)?;
    tokio::task::spawn_blocking(move || load_converter_state(&paths))
        .await
        .map_err(|e| format!("Failed to load converter state: {e}"))?
}

#[tauri::command]
pub async fn converter_save_profiles(
    app: AppHandle,
    profiles: Vec<ToolbarProfileState>,
) -> Result<ConverterState, String> {
    let paths = resolve_converter_paths(&app)?;
    let sanitized: Vec<ToolbarProfileState> = profiles
        .into_iter()
        .map(sanitize_profile)
        .filter(|p| !p.id.is_empty() && !p.category.is_empty())
        .collect();

    let updated = tokio::task::spawn_blocking(move || {
        update_converter_state(&paths, |state| {
            state.profiles = sanitized;
        })
    })
    .await
    .map_err(|e| format!("Failed to save converter profiles: {e}"))??;

    let _ = app.emit("converter-state-changed", &updated);
    Ok(updated)
}

#[tauri::command]
pub async fn converter_save_presets(
    app: AppHandle,
    presets: Vec<ConverterPresetConfig>,
) -> Result<ConverterState, String> {
    let paths = resolve_converter_paths(&app)?;
    let paths_for_reconcile = paths.clone();
    let sanitized: Vec<ConverterPresetConfig> = presets
        .into_iter()
        .map(sanitize_preset)
        .filter(|p| !p.id.is_empty() && !p.target_format.is_empty())
        .collect();

    let updated = tokio::task::spawn_blocking(move || {
        update_converter_state(&paths, |state| {
            state.presets = sanitized;
        })
    })
    .await
    .map_err(|e| format!("Failed to save converter presets: {e}"))??;

    let _ = app.emit("converter-state-changed", &updated);
    if updated.watch_rules.iter().any(|r| r.enabled) {
        let statuses = reconcile_watches(app.clone(), paths_for_reconcile, updated.clone()).await;
        let _ = app.emit("converter-watch-status", &statuses);
    }
    Ok(updated)
}

#[tauri::command]
pub async fn converter_clear_history(app: AppHandle) -> Result<ConverterState, String> {
    let paths = resolve_converter_paths(&app)?;
    let updated = tokio::task::spawn_blocking(move || {
        update_converter_state(&paths, |state| {
            state.recent.clear();
        })
    })
    .await
    .map_err(|e| format!("Failed to clear converter history: {e}"))??;

    let _ = app.emit("converter-state-changed", &updated);
    Ok(updated)
}

#[tauri::command]
pub async fn converter_open_output(
    path: String,
    reveal_in_folder: Option<bool>,
) -> Result<(), String> {
    let reveal_in_folder = reveal_in_folder.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err("INVALID_PATH: Output path is empty".to_string());
        }

        let normalized = trimmed.replace('/', "\\");
        let clean = if normalized.len() > 3 {
            normalized.trim_end_matches('\\').to_string()
        } else {
            normalized
        };

        let target = Path::new(&clean);
        if !target.exists() {
            return Err(format!(
                "FILE_NOT_FOUND: '{}' no longer exists on disk",
                target.display()
            ));
        }

        if reveal_in_folder {
            use std::os::windows::process::CommandExt;
            let escaped = clean.replace('"', "");
            std::process::Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{escaped}\""))
                .spawn()
                .map_err(|e| format!("OPEN_FAILED: Failed to open Explorer: {e}"))?;
            Ok(())
        } else {
            tauri_plugin_opener::open_path(&clean, None::<&str>)
                .map_err(|e| format!("OPEN_FAILED: {e}"))
        }
    })
    .await
    .map_err(|e| format!("OPEN_FAILED: {e}"))?
}

// ─── Watch Folders Supervisor, Clean Shutdown, Explorer Menu & CLI Handoff ──

pub(super) const EXPLORER_FILE_SHELL_KEY: &str = r"Software\Classes\*\shell\ZenithConvert";
pub(super) const EXPLORER_DIR_SHELL_KEY: &str = r"Software\Classes\Directory\shell\ZenithConvert";
pub(super) const EXPLORER_MENU_LABEL: &str = "Convert with Zenith";
pub(super) const CLI_HANDOFF_MUTEX_NAME: &str = "ZenithConverterHandoffLock";
