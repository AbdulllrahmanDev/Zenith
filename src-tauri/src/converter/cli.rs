use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::watch;

#[allow(unused_imports)]
use super::{drop_target::*, engines::*, overlay::*, state::*, types::*, watch::*};
use crate::utils::CREATE_NO_WINDOW;

pub(crate) fn converter_paths_from_root(root: PathBuf) -> ConverterPaths {
    let bin_dir = root.join("bin");
    ConverterPaths {
        cli_exe: bin_dir.join("filee-cli.exe"),
        bin_dir,
        engines_dir: root.join("engines"),
        state_file: root.join("state.json"),
        downloads_dir: root.join("downloads"),
        root,
    }
}

pub fn resolve_converter_paths(app: &AppHandle) -> Result<ConverterPaths, String> {
    let base = app.path().app_config_dir().map_err(|e| e.to_string())?;
    Ok(converter_paths_from_root(base.join("converter")))
}

pub fn compute_sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RawCliStderrLine {
    event: String,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    fraction: Option<f64>,
    #[serde(default)]
    outputs: Vec<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default, alias = "error_key")]
    error_key: Option<String>,
    #[serde(default, alias = "missing_engine")]
    missing_engine: Option<String>,
    #[serde(default, alias = "needs_engines")]
    needs_engines: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RawCliFileJson {
    source: String,
    state: String,
    #[serde(default)]
    outputs: Vec<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default, alias = "error_key")]
    error_key: Option<String>,
    #[serde(default, alias = "missing_engine")]
    missing_engine: Option<String>,
    #[serde(default, alias = "needs_engines")]
    needs_engines: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct RawCliStdoutDoc {
    #[serde(default)]
    files: Vec<RawCliFileJson>,
}

pub(super) fn extract_missing_engine(
    explicit: Option<&str>,
    error_key: Option<&str>,
    needs_engines: &[String],
) -> Option<String> {
    if let Some(id) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(id.to_string());
    }
    if let Some(key) = error_key.map(str::trim) {
        if let Some(id) = key
            .strip_prefix("MissingEngine:")
            .or_else(|| key.strip_prefix("MISSING_ENGINE:"))
            .or_else(|| key.strip_prefix("missing_engine:"))
        {
            let trimmed = id.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    needs_engines
        .iter()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn parse_cli_stderr_line(line: &str) -> Option<CliEvent> {
    let trimmed = line.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() || !trimmed.starts_with('{') {
        return None;
    }

    let raw: RawCliStderrLine = serde_json::from_str(trimmed).ok()?;
    match raw.event.as_str() {
        "progress" => {
            let source = raw.source?;
            let raw_fraction = raw.fraction?;
            if !raw_fraction.is_finite() {
                return None;
            }
            let fraction = raw_fraction.clamp(0.0, 1.0);
            Some(CliEvent::Progress { source, fraction })
        }
        "file" => {
            let source = raw.source?;
            let state = raw.state?;
            let missing_engine = extract_missing_engine(
                raw.missing_engine.as_deref(),
                raw.error_key.as_deref(),
                &raw.needs_engines,
            );
            Some(CliEvent::FileDone {
                source,
                outputs: raw.outputs,
                state,
                error: raw.error,
                error_key: raw.error_key,
                missing_engine,
            })
        }
        _ => None,
    }
}

pub(super) fn parse_cli_stdout_json(stdout_bytes: &[u8]) -> Option<Vec<ConvertedFileItem>> {
    let text = String::from_utf8_lossy(stdout_bytes);
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return None;
    }
    let doc: RawCliStdoutDoc = serde_json::from_str(trimmed).ok()?;
    Some(
        doc.files
            .into_iter()
            .map(|f| {
                let missing_engine = extract_missing_engine(
                    f.missing_engine.as_deref(),
                    f.error_key.as_deref(),
                    &f.needs_engines,
                );
                ConvertedFileItem {
                    source: f.source,
                    state: f.state,
                    outputs: f.outputs,
                    error: f.error,
                    error_key: f.error_key,
                    missing_engine,
                }
            })
            .collect(),
    )
}

pub(super) fn format_cli_error(code_label: &str, default_detail: &str, stderr_tail: &str) -> String {
    let tail = stderr_tail.trim();
    if tail.is_empty() {
        format!("{code_label}: {default_detail}")
    } else {
        format!("{code_label}: {tail}")
    }
}

pub fn map_cli_exit_code(
    code: Option<i32>,
    missing_engine: Option<&str>,
    stderr_tail: &str,
) -> Result<CliOutcome, String> {
    let missing = missing_engine.map(str::trim).filter(|s| !s.is_empty());
    match code {
        Some(0) => Ok(CliOutcome::Completed),
        Some(1) => {
            if let Some(engine) = missing {
                Err(format!("MISSING_ENGINE:{engine}"))
            } else {
                Err(format_cli_error(
                    "CONVERSION_FAILED",
                    "One or more files failed to convert",
                    stderr_tail,
                ))
            }
        }
        Some(2) => Err(format_cli_error(
            "USAGE_ERROR",
            "Invalid arguments or missing input file",
            stderr_tail,
        )),
        Some(3) => Err(format_cli_error(
            "NOTHING_TO_CONVERT",
            "No convertible files found",
            stderr_tail,
        )),
        None => Err("CANCELLED".to_string()),
        Some(other) => {
            if let Some(engine) = missing {
                Err(format!("MISSING_ENGINE:{engine}"))
            } else {
                Err(format_cli_error(
                    &format!("CLI_EXIT_{other}"),
                    "Converter exited with an unexpected error",
                    stderr_tail,
                ))
            }
        }
    }
}

pub(super) fn strip_trailing_sep_preserving_root(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed == "\\" || trimmed == "/" {
        return trimmed.to_string();
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() == 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return trimmed.to_string();
    }
    let stripped = trimmed.trim_end_matches(['\\', '/']);
    if stripped.len() == 2
        && stripped.as_bytes()[0].is_ascii_alphabetic()
        && stripped.as_bytes()[1] == b':'
    {
        format!("{stripped}\\")
    } else if stripped.is_empty() {
        trimmed
            .chars()
            .next()
            .map(|c| c.to_string())
            .unwrap_or_default()
    } else {
        stripped.to_string()
    }
}

pub fn build_convert_args(req: &ConvertRequest, _paths: &ConverterPaths) -> Vec<String> {
    let mut args = Vec::with_capacity(req.inputs.len() + 14);
    args.push("convert".to_string());
    for input in &req.inputs {
        let normalized = strip_trailing_sep_preserving_root(input);
        if !normalized.is_empty() {
            args.push(normalized);
        }
    }

    // `filee convert` rejects specifying both `--to` and `--preset`.
    if let Some(preset) = req.preset.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--preset".to_string());
        args.push(preset.to_string());
    } else if !req.to.trim().is_empty() {
        args.push("--to".to_string());
        args.push(req.to.trim().to_string());
    }

    if let Some(out_dir) = req
        .output_dir
        .as_deref()
        .map(strip_trailing_sep_preserving_root)
        .filter(|s| !s.is_empty())
    {
        args.push("-o".to_string());
        args.push(out_dir);
    }

    if let Some(quality) = req.quality {
        args.push("-q".to_string());
        args.push(quality.clamp(1, 100).to_string());
    }

    if let Some(pages) = req.pages.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--pages".to_string());
        args.push(pages.to_string());
    }

    if let Some(every) = req.split_every.filter(|&n| n > 0) {
        args.push("--split-every".to_string());
        args.push(every.to_string());
    } else if let Some(parts) = req.split_parts.filter(|&n| n >= 2) {
        args.push("--split-parts".to_string());
        args.push(parts.to_string());
    }

    match req
        .conflict
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("overwrite") => args.push("--overwrite".to_string()),
        Some("skip") => args.push("--skip".to_string()),
        Some("rename") | Some("") => {}
        Some(_) => {}
        None => {
            if req.overwrite == Some(true) {
                args.push("--overwrite".to_string());
            }
        }
    }

    if req.keep_dates == Some(true) {
        args.push("--keep-dates".to_string());
    }

    if req.zip == Some(true) {
        args.push("--zip".to_string());
    }

    if let Some(fs) = req
        .iso_filesystem
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--iso-filesystem".to_string());
        args.push(fs.to_string());
    }

    if let Some(label) = req
        .iso_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--iso-label".to_string());
        args.push(label.to_string());
    }

    args.push("--json".to_string());
    args
}

pub(super) fn build_cli_command(exe: &Path, args: &[String], paths: &ConverterPaths) -> std::process::Command {
    use std::os::windows::process::CommandExt;

    let mut cmd = std::process::Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        // Isolate all Filee state, caches, and optional engines strictly inside Zenith's converter root.
        .env("FILEE_DATA_DIR", &paths.root)
        .env("FILEE_APPDATA", &paths.root)
        .env("FILEE_HOME", &paths.root)
        .env("APPDATA", &paths.root)
        .env("LOCALAPPDATA", &paths.root);
    cmd
}

pub(super) fn register_active_job(job_id: &str) -> Result<(ActiveJobGuard, watch::Receiver<bool>), String> {
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let mut jobs = active_jobs_map()
        .lock()
        .map_err(|_| "Converter jobs lock poisoned".to_string())?;
    if jobs.contains_key(job_id) {
        return Err(format!("JOB_ALREADY_ACTIVE: {job_id}"));
    }
    jobs.insert(
        job_id.to_string(),
        ActiveJobState {
            pid: None,
            cancelled: false,
            cancel_tx,
        },
    );
    Ok((
        ActiveJobGuard {
            job_id: job_id.to_string(),
        },
        cancel_rx,
    ))
}

pub(super) fn attach_job_pid(job_id: &str, pid: Option<u32>) -> bool {
    if let Ok(mut jobs) = active_jobs_map().lock() {
        if CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire) {
            return false;
        }
        if let Some(state) = jobs.get_mut(job_id) {
            if state.cancelled {
                return false;
            }
            state.pid = pid;
            return true;
        }
    }
    false
}

pub(super) fn mark_job_cancelled(job_id: &str) -> Option<u32> {
    let mut jobs = active_jobs_map().lock().ok()?;
    let state = jobs.get_mut(job_id)?;
    state.cancelled = true;
    let _ = state.cancel_tx.send(true);
    state.pid.take()
}

pub(super) fn collect_descendant_pids(root_pid: u32) -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut children_by_parent: HashMap<u32, Vec<u32>> = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return vec![root_pid];
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            children_by_parent
                .entry(entry.th32ParentProcessID)
                .or_default()
                .push(entry.th32ProcessID);
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }

    let mut order = Vec::new();
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    visited.insert(root_pid);
    queue.push_back(root_pid);

    while let Some(pid) = queue.pop_front() {
        order.push(pid);
        if let Some(kids) = children_by_parent.get(&pid) {
            for &kid in kids {
                if visited.insert(kid) {
                    queue.push_back(kid);
                }
            }
        }
    }
    // Terminate children before parent so subprocess handles close cleanly.
    order.reverse();
    order
}

pub(super) fn terminate_process_tree(root_pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    for pid in collect_descendant_pids(root_pid) {
        unsafe {
            if let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(handle, 1);
                let _ = CloseHandle(handle);
            }
        }
    }
}

pub(super) async fn wait_for_cancel(rx: &mut watch::Receiver<bool>) {
    if rx.wait_for(|&c| c).await.is_err() {
        std::future::pending::<()>().await;
    }
}

pub(super) async fn terminate_child_and_tree(child: &mut tokio::process::Child, pid: Option<u32>) {
    if let Some(p) = pid {
        terminate_process_tree(p);
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

pub(super) fn push_stderr_tail(tail: &mut VecDeque<String>, line: &str) {
    let clean = line.trim();
    if clean.is_empty() {
        return;
    }
    if tail.len() >= MAX_STDERR_TAIL_LINES {
        tail.pop_front();
    }
    let truncated: String = clean.chars().take(500).collect();
    tail.push_back(truncated);
}

pub(super) fn emit_converter_event(app: &AppHandle, job_id: &str, event: &CliEvent) {
    let payload = match event {
        CliEvent::Progress { source, fraction } => ConverterProgressEvent {
            job_id: job_id.to_string(),
            kind: "progress".to_string(),
            source: source.clone(),
            fraction: Some(*fraction),
            state: None,
            outputs: Vec::new(),
            error: None,
            error_key: None,
            missing_engine: None,
        },
        CliEvent::FileDone {
            source,
            outputs,
            state,
            error,
            error_key,
            missing_engine,
        } => ConverterProgressEvent {
            job_id: job_id.to_string(),
            kind: "file".to_string(),
            source: source.clone(),
            fraction: None,
            state: Some(state.clone()),
            outputs: outputs.clone(),
            error: error.clone(),
            error_key: error_key.clone(),
            missing_engine: missing_engine.clone(),
        },
    };
    let _ = app.emit("converter-progress", payload);
}

pub(super) const MAX_IMAGE_PREVIEW_EDGE: u32 = 1280;
pub(super) const MAX_CROP_SOURCE_BYTES: u64 = 128 * 1024 * 1024;
pub(super) const MAX_CROP_IMAGE_DIM: u32 = 16384;
pub(super) const MAX_CROP_DECODE_ALLOC_BYTES: u64 = 512 * 1024 * 1024;

pub(super) fn decode_image_with_limits(
    path: &Path,
    max_file_bytes: u64,
    max_dim: u32,
    max_alloc: u64,
) -> Result<image::DynamicImage, String> {
    let meta = std::fs::metadata(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("IMAGE_NOT_FOUND: Image file does not exist: {}", path.display())
        } else {
            format!("IMAGE_IO_ERROR: Failed to inspect {}: {e}", path.display())
        }
    })?;
    if !meta.is_file() {
        return Err(format!(
            "IMAGE_NOT_FOUND: Image path is not a file: {}",
            path.display()
        ));
    }
    if meta.len() > max_file_bytes {
        return Err(format!(
            "IMAGE_TOO_LARGE: Image {} exceeds the {} MB limit",
            path.display(),
            max_file_bytes / (1024 * 1024)
        ));
    }

    let mut reader = image::ImageReader::open(path)
        .map_err(|e| format!("IMAGE_DECODE_FAILED: Failed to open {}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| {
            format!(
                "IMAGE_DECODE_FAILED: Failed to detect format for {}: {e}",
                path.display()
            )
        })?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_dim);
    limits.max_image_height = Some(max_dim);
    limits.max_alloc = Some(max_alloc);
    reader.limits(limits);

    reader
        .decode()
        .map_err(|e| format!("IMAGE_DECODE_FAILED: Failed to decode {}: {e}", path.display()))
}

pub fn clamp_crop_box(
    crop: &CropBox,
    img_width: u32,
    img_height: u32,
) -> Result<(u32, u32, u32, u32), String> {
    if img_width == 0 || img_height == 0 {
        return Err("INVALID_IMAGE: Source image has zero dimensions".to_string());
    }
    if crop.width == 0 || crop.height == 0 {
        return Err("INVALID_CROP: Crop width and height must be at least 1 pixel".to_string());
    }

    let (raw_x, raw_y, raw_w, raw_h) = match (crop.ref_width, crop.ref_height) {
        (Some(rw), Some(rh)) if rw > 0 && rh > 0 && (rw != img_width || rh != img_height) => {
            let sx = img_width as f64 / rw as f64;
            let sy = img_height as f64 / rh as f64;
            (
                ((crop.x as f64) * sx).round().max(0.0) as u32,
                ((crop.y as f64) * sy).round().max(0.0) as u32,
                ((crop.width as f64) * sx).round().max(1.0) as u32,
                ((crop.height as f64) * sy).round().max(1.0) as u32,
            )
        }
        _ => (crop.x, crop.y, crop.width, crop.height),
    };

    let x = raw_x.min(img_width - 1);
    let y = raw_y.min(img_height - 1);
    let max_w = img_width - x;
    let max_h = img_height - y;
    let w = raw_w.clamp(1, max_w);
    let h = raw_h.clamp(1, max_h);
    Ok((x, y, w, h))
}

pub(super) fn sanitize_path_stem(src_path: &Path) -> String {
    let raw_stem = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("image");
    let safe: String = raw_stem
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = safe.trim();
    if trimmed.is_empty() {
        "image".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn crop_image_to_temp_png(
    src_path: &Path,
    crop: &CropBox,
    temp_dir: &Path,
) -> Result<PathBuf, String> {
    let img = decode_image_with_limits(
        src_path,
        MAX_CROP_SOURCE_BYTES,
        MAX_CROP_IMAGE_DIM,
        MAX_CROP_DECODE_ALLOC_BYTES,
    )?;
    let (x, y, w, h) = clamp_crop_box(crop, img.width(), img.height())?;
    let cropped = img.crop_imm(x, y, w, h);

    std::fs::create_dir_all(temp_dir).map_err(|e| {
        format!(
            "TEMP_DIR_ERROR: Failed to create crop temp dir {}: {e}",
            temp_dir.display()
        )
    })?;

    let stem = sanitize_path_stem(src_path);
    let mut out_path = temp_dir.join(format!("{stem}.png"));
    if out_path.exists() {
        let mut idx = 1u32;
        loop {
            let sub_dir = temp_dir.join(format!("item_{idx}"));
            let candidate = sub_dir.join(format!("{stem}.png"));
            if !candidate.exists() {
                std::fs::create_dir_all(&sub_dir).map_err(|e| {
                    format!(
                        "TEMP_DIR_ERROR: Failed to create crop temp dir {}: {e}",
                        sub_dir.display()
                    )
                })?;
                out_path = candidate;
                break;
            }
            idx += 1;
        }
    }

    cropped
        .save_with_format(&out_path, image::ImageFormat::Png)
        .map_err(|e| {
            format!(
                "IMAGE_ENCODE_FAILED: Failed to save cropped PNG {}: {e}",
                out_path.display()
            )
        })?;
    Ok(out_path)
}

pub fn load_image_preview_sync(src_path: &Path) -> Result<ImagePreviewPayload, String> {
    use base64::Engine;

    let img = decode_image_with_limits(
        src_path,
        MAX_CROP_SOURCE_BYTES,
        MAX_CROP_IMAGE_DIM,
        MAX_CROP_DECODE_ALLOC_BYTES,
    )?;
    let width = img.width();
    let height = img.height();
    if width == 0 || height == 0 {
        return Err("INVALID_IMAGE: Source image has zero dimensions".to_string());
    }

    let preview = if width > MAX_IMAGE_PREVIEW_EDGE || height > MAX_IMAGE_PREVIEW_EDGE {
        img.resize(
            MAX_IMAGE_PREVIEW_EDGE,
            MAX_IMAGE_PREVIEW_EDGE,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };

    let mut png_bytes = Vec::new();
    preview
        .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .map_err(|e| format!("IMAGE_ENCODE_FAILED: Failed to encode preview PNG: {e}"))?;

    Ok(ImagePreviewPayload {
        data_url: format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png_bytes)
        ),
        width,
        height,
    })
}

#[tauri::command]
pub async fn converter_load_image_preview(path: String) -> Result<ImagePreviewPayload, String> {
    let trimmed = path.trim().to_string();
    if trimmed.is_empty() {
        return Err("INVALID_PATH: Image path is required".to_string());
    }
    tokio::task::spawn_blocking(move || load_image_preview_sync(Path::new(&trimmed)))
        .await
        .map_err(|e| format!("PREVIEW_TASK_FAILED: {e}"))?
}

pub(super) struct CropTempCleanup(PathBuf);

impl Drop for CropTempCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn remap_cropped_source(source: &str, temp_to_orig: &HashMap<String, String>) -> String {
    if temp_to_orig.is_empty() {
        return source.to_string();
    }
    if let Some(orig) = temp_to_orig.get(source) {
        return orig.clone();
    }
    let normalized = source.replace('/', "\\").to_ascii_lowercase();
    temp_to_orig
        .get(&normalized)
        .cloned()
        .unwrap_or_else(|| source.to_string())
}

pub(super) fn remap_cli_event(event: CliEvent, temp_to_orig: &HashMap<String, String>) -> CliEvent {
    if temp_to_orig.is_empty() {
        return event;
    }
    match event {
        CliEvent::Progress { source, fraction } => CliEvent::Progress {
            source: remap_cropped_source(&source, temp_to_orig),
            fraction,
        },
        CliEvent::FileDone {
            source,
            outputs,
            state,
            error,
            error_key,
            missing_engine,
        } => CliEvent::FileDone {
            source: remap_cropped_source(&source, temp_to_orig),
            outputs,
            state,
            error,
            error_key,
            missing_engine,
        },
    }
}

pub(super) async fn run_single_cli_convert(
    app: &AppHandle,
    paths: &ConverterPaths,
    cli_req: &ConvertRequest,
    cancel_rx: &mut watch::Receiver<bool>,
    temp_to_orig: &HashMap<String, String>,
) -> Result<(Vec<ConvertedFileItem>, Option<String>, Option<String>), String> {
    if CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire) {
        return Err("CANCELLED".to_string());
    }

    let args = build_convert_args(cli_req, paths);
    let std_cmd = build_cli_command(&paths.cli_exe, &args, paths);
    let mut cmd = tokio::process::Command::from(std_cmd);
    cmd.kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("CLI_SPAWN_FAILED: {e}"))?;
    let pid = child.id();

    if CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire) || !attach_job_pid(&cli_req.job_id, pid) {
        terminate_child_and_tree(&mut child, pid).await;
        return Err("CANCELLED".to_string());
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let read_stdout = async move {
        let mut bytes = Vec::new();
        if let Some(out) = stdout {
            let mut limited = out.take(MAX_STDOUT_BYTES as u64);
            let _ = limited.read_to_end(&mut bytes).await;
        }
        bytes
    };

    let app_for_stderr = app.clone();
    let job_id_for_stderr = cli_req.job_id.clone();
    let temp_map_for_stderr = temp_to_orig.clone();
    let read_stderr = async move {
        let mut stderr_files = Vec::new();
        let mut missing_engine: Option<String> = None;
        let mut tail = VecDeque::with_capacity(MAX_STDERR_TAIL_LINES);

        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::with_capacity(512);
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) => break,
                    Ok(_) => {
                        if buf.len() > MAX_STDERR_LINE_BYTES {
                            buf.truncate(MAX_STDERR_LINE_BYTES);
                        }
                        let line = String::from_utf8_lossy(&buf);
                        if let Some(event) = parse_cli_stderr_line(&line) {
                            let remapped = remap_cli_event(event, &temp_map_for_stderr);
                            emit_converter_event(&app_for_stderr, &job_id_for_stderr, &remapped);
                            if let CliEvent::FileDone {
                                source,
                                outputs,
                                state,
                                error,
                                error_key,
                                missing_engine: file_missing,
                            } = remapped
                            {
                                if missing_engine.is_none() {
                                    missing_engine = file_missing.clone();
                                }
                                stderr_files.push(ConvertedFileItem {
                                    source,
                                    state,
                                    outputs,
                                    error,
                                    error_key,
                                    missing_engine: file_missing,
                                });
                            }
                        } else {
                            push_stderr_tail(&mut tail, &line);
                        }
                    }
                    Err(_) => break,
                }
            }
        }

        let tail_joined = tail.into_iter().collect::<Vec<_>>().join(" | ");
        (stderr_files, missing_engine, tail_joined)
    };

    let io_result = {
        let io_fut = std::pin::pin!(futures_util::future::join(read_stdout, read_stderr));
        let cancel_fut = std::pin::pin!(wait_for_cancel(cancel_rx));
        match futures_util::future::select(io_fut, cancel_fut).await {
            futures_util::future::Either::Left((res, _)) => Some(res),
            futures_util::future::Either::Right((_, _)) => None,
        }
    };
    let Some((stdout_bytes, (stderr_files, mut missing_engine, stderr_tail))) = io_result else {
        terminate_child_and_tree(&mut child, pid).await;
        return Err("CANCELLED".to_string());
    };

    let wait_result = {
        let wait_fut = std::pin::pin!(child.wait());
        let cancel_fut = std::pin::pin!(wait_for_cancel(cancel_rx));
        match futures_util::future::select(wait_fut, cancel_fut).await {
            futures_util::future::Either::Left((res, _)) => Some(res),
            futures_util::future::Either::Right((_, _)) => None,
        }
    };
    let Some(wait_status_res) = wait_result else {
        terminate_child_and_tree(&mut child, pid).await;
        return Err("CANCELLED".to_string());
    };
    let status = wait_status_res.map_err(|e| format!("CLI_WAIT_FAILED: {e}"))?;

    if *cancel_rx.borrow() {
        return Err("CANCELLED".to_string());
    }

    let mut files = match parse_cli_stdout_json(&stdout_bytes) {
        Some(parsed) if !parsed.is_empty() => parsed,
        _ => stderr_files,
    };
    if !temp_to_orig.is_empty() {
        for item in &mut files {
            item.source = remap_cropped_source(&item.source, temp_to_orig);
        }
    }

    if missing_engine.is_none() {
        missing_engine = files.iter().find_map(|f| f.missing_engine.clone());
    }

    let detail_tail = if !stderr_tail.is_empty() {
        stderr_tail
    } else {
        files
            .iter()
            .find_map(|f| f.error.clone())
            .unwrap_or_default()
    };

    let outcome = map_cli_exit_code(status.code(), missing_engine.as_deref(), &detail_tail);
    match outcome {
        Ok(_) => Ok((files, missing_engine, None)),
        Err(err) => {
            if err.starts_with("CONVERSION_FAILED:")
                && missing_engine.is_none()
                && !files.is_empty()
            {
                Ok((files, missing_engine, Some(err)))
            } else {
                Err(err)
            }
        }
    }
}

#[tauri::command]
pub async fn converter_convert(
    app: AppHandle,
    req: ConvertRequest,
) -> Result<ConvertJobResult, String> {
    if req.job_id.trim().is_empty() {
        return Err("INVALID_REQUEST: job_id is required".to_string());
    }
    if req.inputs.is_empty() {
        return Err("NOTHING_TO_CONVERT: No input files provided".to_string());
    }
    let has_target = !req.to.trim().is_empty()
        || req
            .preset
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty());
    if !has_target {
        return Err("INVALID_REQUEST: Target format or preset is required".to_string());
    }

    let paths = resolve_converter_paths(&app)?;
    for dir in [&paths.root, &paths.bin_dir, &paths.engines_dir, &paths.downloads_dir] {
        std::fs::create_dir_all(dir).map_err(|e| format!("Failed to prepare converter folder: {e}"))?;
    }
    if !paths.cli_exe.is_file() {
        return Err(format!(
            "CORE_NOT_INSTALLED: Converter runtime missing at {}",
            paths.cli_exe.display()
        ));
    }

    let (_guard, mut cancel_rx) = register_active_job(&req.job_id)?;

    let mut _crop_cleanup: Option<CropTempCleanup> = None;
    let mut temp_to_orig: HashMap<String, String> = HashMap::new();

    let runs: Vec<ConvertRequest> = if let Some(ref crop) = req.crop {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let safe_job: String = req
            .job_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let temp_root = paths
            .downloads_dir
            .join(format!("crop_{safe_job}_{nanos}"));
        _crop_cleanup = Some(CropTempCleanup(temp_root.clone()));

        let inputs_clone = req.inputs.clone();
        let crop_clone = crop.clone();
        let cropped_pairs = tokio::task::spawn_blocking(move || -> Result<Vec<(String, String)>, String> {
            let mut pairs = Vec::with_capacity(inputs_clone.len());
            for (idx, orig) in inputs_clone.into_iter().enumerate() {
                let slot_dir = temp_root.join(format!("item_{idx}"));
                let cropped_path = crop_image_to_temp_png(Path::new(&orig), &crop_clone, &slot_dir)?;
                pairs.push((orig, cropped_path.to_string_lossy().to_string()));
            }
            Ok(pairs)
        })
        .await
        .map_err(|e| format!("CROP_TASK_FAILED: {e}"))??;

        if *cancel_rx.borrow() {
            return Err("CANCELLED".to_string());
        }

        for (orig, temp) in &cropped_pairs {
            temp_to_orig.insert(temp.clone(), orig.clone());
            temp_to_orig.insert(temp.replace('/', "\\").to_ascii_lowercase(), orig.clone());
        }

        let explicit_out_dir = req
            .output_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        if explicit_out_dir.is_some() {
            let mut r = req.clone();
            r.inputs = cropped_pairs.into_iter().map(|(_, t)| t).collect();
            r.crop = None;
            vec![r]
        } else {
            let mut grouped: Vec<(Option<String>, Vec<String>)> = Vec::new();
            for (orig, temp) in cropped_pairs {
                let parent = Path::new(&orig)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty());
                if let Some(existing) = grouped.iter_mut().find(|(dir, _)| *dir == parent) {
                    existing.1.push(temp);
                } else {
                    grouped.push((parent, vec![temp]));
                }
            }
            grouped
                .into_iter()
                .map(|(dir, group_inputs)| {
                    let mut r = req.clone();
                    r.inputs = group_inputs;
                    r.output_dir = dir;
                    r.crop = None;
                    r
                })
                .collect()
        }
    } else {
        vec![req.clone()]
    };

    let mut all_files = Vec::new();
    let mut missing_engine: Option<String> = None;
    let mut conversion_err: Option<String> = None;

    for cli_req in &runs {
        let (mut run_files, run_missing, run_err) =
            run_single_cli_convert(&app, &paths, cli_req, &mut cancel_rx, &temp_to_orig).await?;
        if missing_engine.is_none() {
            missing_engine = run_missing;
        }
        if conversion_err.is_none() {
            conversion_err = run_err;
        }
        all_files.append(&mut run_files);
    }

    if let Some(err) = conversion_err {
        if missing_engine.is_none() && !all_files.is_empty() {
            record_conversion_history(&app, &paths, &req, &all_files).await;
        }
        return Err(err);
    }

    record_conversion_history(&app, &paths, &req, &all_files).await;
    Ok(ConvertJobResult {
        job_id: req.job_id,
        files: all_files,
        missing_engine,
    })
}

#[tauri::command]
pub async fn converter_cancel(job_id: String) -> Result<(), String> {
    if let Some(pid) = mark_job_cancelled(&job_id) {
        terminate_process_tree(pid);
    }
    Ok(())
}

// ─── State Persistence (`state.json`), Thumbnails & Recent Conversions ────────

pub(super) const MAX_RECENT_CONVERSIONS: usize = 50;
