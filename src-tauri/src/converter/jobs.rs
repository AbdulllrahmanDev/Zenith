use super::state::{record_conversion_history, strip_trailing_sep_preserving_root};
use super::{
    resolve_converter_paths, CliEvent, CliOutcome, ConvertJobResult, ConvertRequest,
    ConvertedFileItem, ConverterPaths, ConverterProgressEvent, CropBox, ImagePreviewPayload,
    CONVERTER_SHUTTING_DOWN, CREATE_NO_WINDOW, MAX_STDERR_LINE_BYTES, MAX_STDERR_TAIL_LINES,
    MAX_STDOUT_BYTES,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::watch;

struct ActiveJobState {
    pid: Option<u32>,
    cancelled: bool,
    cancel_tx: watch::Sender<bool>,
}

static ACTIVE_CONVERTER_JOBS: OnceLock<Mutex<HashMap<String, ActiveJobState>>> = OnceLock::new();

fn active_jobs_map() -> &'static Mutex<HashMap<String, ActiveJobState>> {
    ACTIVE_CONVERTER_JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

struct ActiveJobGuard {
    job_id: String,
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        if let Ok(mut jobs) = active_jobs_map().lock() {
            jobs.remove(&self.job_id);
        }
    }
}

pub(crate) fn drain_active_job_pids_for_shutdown() -> Vec<u32> {
    let mut pids_to_kill = Vec::new();
    if let Ok(mut jobs) = active_jobs_map().lock() {
        for state in jobs.values_mut() {
            state.cancelled = true;
            let _ = state.cancel_tx.send(true);
            if let Some(pid) = state.pid.take() {
                pids_to_kill.push(pid);
            }
        }
    }
    pids_to_kill
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCliStderrLine {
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
struct RawCliFileJson {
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
struct RawCliStdoutDoc {
    #[serde(default)]
    files: Vec<RawCliFileJson>,
}

pub(crate) fn extract_missing_engine(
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

fn parse_cli_stdout_json(stdout_bytes: &[u8]) -> Option<Vec<ConvertedFileItem>> {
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

pub(crate) fn format_cli_error(code_label: &str, default_detail: &str, stderr_tail: &str) -> String {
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

pub(crate) fn build_cli_command(
    exe: &Path,
    args: &[String],
    paths: &ConverterPaths,
) -> std::process::Command {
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

fn register_active_job(job_id: &str) -> Result<(ActiveJobGuard, watch::Receiver<bool>), String> {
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

fn attach_job_pid(job_id: &str, pid: Option<u32>) -> bool {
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

fn mark_job_cancelled(job_id: &str) -> Option<u32> {
    let mut jobs = active_jobs_map().lock().ok()?;
    let state = jobs.get_mut(job_id)?;
    state.cancelled = true;
    let _ = state.cancel_tx.send(true);
    state.pid.take()
}

fn collect_descendant_pids(root_pid: u32) -> Vec<u32> {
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

pub(crate) fn terminate_process_tree(root_pid: u32) {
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

pub(crate) async fn wait_for_cancel(rx: &mut watch::Receiver<bool>) {
    if rx.wait_for(|&c| c).await.is_err() {
        std::future::pending::<()>().await;
    }
}

pub(crate) async fn terminate_child_and_tree(child: &mut tokio::process::Child, pid: Option<u32>) {
    if let Some(p) = pid {
        terminate_process_tree(p);
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

pub(crate) fn push_stderr_tail(tail: &mut VecDeque<String>, line: &str) {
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

fn emit_converter_event(app: &AppHandle, job_id: &str, event: &CliEvent) {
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

const MAX_IMAGE_PREVIEW_EDGE: u32 = 1280;
const MAX_CROP_SOURCE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_CROP_IMAGE_DIM: u32 = 16384;
const MAX_CROP_DECODE_ALLOC_BYTES: u64 = 512 * 1024 * 1024;

pub(crate) fn decode_image_with_limits(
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

fn sanitize_path_stem(src_path: &Path) -> String {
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

struct CropTempCleanup(PathBuf);

impl Drop for CropTempCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn remap_cropped_source(source: &str, temp_to_orig: &HashMap<String, String>) -> String {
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

fn remap_cli_event(event: CliEvent, temp_to_orig: &HashMap<String, String>) -> CliEvent {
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

async fn run_single_cli_convert(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::converter::{
        compute_sha256_hex, converter_paths_from_root, normalize_directory_hints_for_ui,
    };

    fn test_paths() -> ConverterPaths {
        let root = PathBuf::from(
            r"C:\Users\Test\AppData\Roaming\io.github.abdulllrahmandev.zenith\converter",
        );
        converter_paths_from_root(root)
    }

    #[test]
    fn parse_cli_stderr_line_handles_progress_file_and_noise() {
        assert_eq!(
            parse_cli_stderr_line(r#"{"event":"progress","source":"a.heic","fraction":0.45}"#),
            Some(CliEvent::Progress {
                source: "a.heic".to_string(),
                fraction: 0.45,
            })
        );

        assert_eq!(
            parse_cli_stderr_line(
                r#"{"event":"file","source":"a.heic","state":"Failed","errorKey":"MissingEngine:ffmpeg"}"#
            ),
            Some(CliEvent::FileDone {
                source: "a.heic".to_string(),
                outputs: Vec::new(),
                state: "Failed".to_string(),
                error: None,
                error_key: Some("MissingEngine:ffmpeg".to_string()),
                missing_engine: Some("ffmpeg".to_string()),
            })
        );

        assert_eq!(
            parse_cli_stderr_line(
                r#"{"event":"file","source":"b.mp4","state":"failed","outputs":[],"error":"No converter","errorKey":"error.no_route","needsEngines":["ffmpeg"]}"#
            ),
            Some(CliEvent::FileDone {
                source: "b.mp4".to_string(),
                outputs: Vec::new(),
                state: "failed".to_string(),
                error: Some("No converter".to_string()),
                error_key: Some("error.no_route".to_string()),
                missing_engine: Some("ffmpeg".to_string()),
            })
        );

        assert_eq!(parse_cli_stderr_line(""), None);
        assert_eq!(parse_cli_stderr_line("   \r\n  "), None);
        assert_eq!(parse_cli_stderr_line("not json at all"), None);
        assert_eq!(
            parse_cli_stderr_line(r#"{"event":"progress","source":"a.heic""#),
            None
        );
        assert_eq!(
            parse_cli_stderr_line(r#"{"event":"unknown","foo":1}"#),
            None
        );
    }

    #[test]
    fn map_cli_exit_code_surfaces_missing_engine_and_errors() {
        assert_eq!(
            map_cli_exit_code(Some(0), None, ""),
            Ok(CliOutcome::Completed)
        );
        assert_eq!(
            map_cli_exit_code(Some(1), Some("ffmpeg"), "some stderr"),
            Err("MISSING_ENGINE:ffmpeg".to_string())
        );

        let fail_err = map_cli_exit_code(Some(1), None, "codec unsupported").unwrap_err();
        assert!(fail_err.starts_with("CONVERSION_FAILED:"), "got: {fail_err}");
        assert!(fail_err.contains("codec unsupported"));

        let usage_err = map_cli_exit_code(Some(2), None, "filee: unknown format").unwrap_err();
        assert!(usage_err.starts_with("USAGE_ERROR:"), "got: {usage_err}");
        assert!(usage_err.contains("unknown format"));

        let nothing_err =
            map_cli_exit_code(Some(3), None, "filee: no files to convert.").unwrap_err();
        assert!(
            nothing_err.starts_with("NOTHING_TO_CONVERT:"),
            "got: {nothing_err}"
        );

        assert_eq!(
            map_cli_exit_code(None, None, ""),
            Err("CANCELLED".to_string())
        );
    }

    #[test]
    fn build_convert_args_includes_json_output_quality_and_crop() {
        let paths = test_paths();
        let req = ConvertRequest {
            job_id: "job-1".to_string(),
            inputs: vec![
                r"C:\Temp\cropped photo.png".to_string(),
                r"C:\Temp\second.heic".to_string(),
            ],
            to: "webp".to_string(),
            preset: None,
            output_dir: Some(r"C:\Out Dir".to_string()),
            quality: Some(85),
            pages: Some("1-3,5".to_string()),
            split_every: None,
            split_parts: None,
            conflict: None,
            overwrite: Some(true),
            keep_dates: Some(true),
            zip: Some(true),
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };

        let args = build_convert_args(&req, &paths);
        assert_eq!(
            args,
            vec![
                "convert",
                r"C:\Temp\cropped photo.png",
                r"C:\Temp\second.heic",
                "--to",
                "webp",
                "-o",
                r"C:\Out Dir",
                "-q",
                "85",
                "--pages",
                "1-3,5",
                "--overwrite",
                "--keep-dates",
                "--zip",
                "--json",
            ]
        );

        let iso_req = ConvertRequest {
            job_id: "job-2".to_string(),
            inputs: vec![r"C:\Folder".to_string()],
            to: "iso".to_string(),
            preset: None,
            output_dir: None,
            quality: None,
            pages: None,
            split_every: None,
            split_parts: None,
            conflict: None,
            overwrite: Some(false),
            keep_dates: None,
            zip: None,
            iso_filesystem: Some("udf201".to_string()),
            iso_label: Some("MY_DISC".to_string()),
            crop: None,
        };
        let iso_args = build_convert_args(&iso_req, &paths);
        assert_eq!(
            iso_args,
            vec![
                "convert",
                r"C:\Folder",
                "--to",
                "iso",
                "--iso-filesystem",
                "udf201",
                "--iso-label",
                "MY_DISC",
                "--json",
            ]
        );

        let preset_req = ConvertRequest {
            job_id: "job-3".to_string(),
            inputs: vec![r"C:\Doc.pdf".to_string()],
            to: "pdf".to_string(),
            preset: Some("compress-pdf".to_string()),
            output_dir: None,
            quality: None,
            pages: None,
            split_every: None,
            split_parts: None,
            conflict: None,
            overwrite: None,
            keep_dates: None,
            zip: None,
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };
        assert_eq!(
            build_convert_args(&preset_req, &paths),
            vec![
                "convert",
                r"C:\Doc.pdf",
                "--preset",
                "compress-pdf",
                "--json",
            ]
        );

        let split_skip_req = ConvertRequest {
            job_id: "job-4".to_string(),
            inputs: vec![r"C:\Book.pdf".to_string()],
            to: "pdf".to_string(),
            preset: None,
            output_dir: None,
            quality: None,
            pages: Some("1-20".to_string()),
            split_every: Some(5),
            split_parts: Some(3),
            conflict: Some("skip".to_string()),
            overwrite: Some(true),
            keep_dates: None,
            zip: None,
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };
        assert_eq!(
            build_convert_args(&split_skip_req, &paths),
            vec![
                "convert",
                r"C:\Book.pdf",
                "--to",
                "pdf",
                "--pages",
                "1-20",
                "--split-every",
                "5",
                "--skip",
                "--json",
            ]
        );

        let parts_rename_req = ConvertRequest {
            job_id: "job-5".to_string(),
            inputs: vec![r"C:\Book.pdf".to_string()],
            to: "pdf".to_string(),
            preset: None,
            output_dir: None,
            quality: None,
            pages: None,
            split_every: None,
            split_parts: Some(4),
            conflict: Some("rename".to_string()),
            overwrite: Some(true),
            keep_dates: None,
            zip: None,
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };
        assert_eq!(
            build_convert_args(&parts_rename_req, &paths),
            vec![
                "convert",
                r"C:\Book.pdf",
                "--to",
                "pdf",
                "--split-parts",
                "4",
                "--json",
            ]
        );
    }

    #[test]
    fn converter_paths_and_isolated_env_stay_under_zenith_converter_root() {
        let paths = test_paths();
        assert_eq!(paths.bin_dir, paths.root.join("bin"));
        assert_eq!(paths.cli_exe, paths.root.join("bin").join("filee-cli.exe"));
        assert_eq!(paths.engines_dir, paths.root.join("engines"));
        assert_eq!(paths.state_file, paths.root.join("state.json"));
        assert_eq!(paths.downloads_dir, paths.root.join("downloads"));

        let args = vec!["convert".to_string(), "--json".to_string()];
        let cmd = build_cli_command(&paths.cli_exe, &args, &paths);
        assert_eq!(cmd.get_program(), paths.cli_exe.as_os_str());
        let envs: HashMap<_, _> = cmd
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_string_lossy().to_string(), v?.to_string_lossy().to_string())))
            .collect();
        let expected_root = paths.root.to_string_lossy().to_string();
        for var in [
            "FILEE_DATA_DIR",
            "FILEE_APPDATA",
            "FILEE_HOME",
            "APPDATA",
            "LOCALAPPDATA",
        ] {
            assert_eq!(envs.get(var), Some(&expected_root));
        }
    }

    #[test]
    fn parse_cli_stdout_json_and_sha256_and_job_cancel_lifecycle() {
        let stdout = br#"{"preset":"webp","target":"webp","converted":1,"skipped":0,"failed":0,"files":[{"source":"a.png","state":"done","outputs":["a.webp"]}]}"#;
        let parsed = parse_cli_stdout_json(stdout).expect("valid stdout json");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].outputs, vec!["a.webp"]);
        assert_eq!(parse_cli_stdout_json(b"not json"), None);
        assert_eq!(parse_cli_stdout_json(b""), None);

        assert_eq!(
            compute_sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let job_id = format!("test-cancel-{}", std::process::id());
        let (guard, rx) = register_active_job(&job_id).expect("register job");
        assert!(attach_job_pid(&job_id, Some(424242)));
        assert_eq!(mark_job_cancelled(&job_id), Some(424242));
        assert!(*rx.borrow());
        assert!(!attach_job_pid(&job_id, Some(999)));
        drop(guard);
        assert!(active_jobs_map()
            .lock()
            .unwrap()
            .get(&job_id)
            .is_none());
    }

    #[test]
    fn crop_image_region_clamps_bounds() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_crop_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let img_path = base.join("sample.png");
        let img = image::RgbaImage::from_pixel(100, 80, image::Rgba([40, 140, 240, 255]));
        img.save(&img_path).unwrap();

        let clamped = clamp_crop_box(
            &CropBox {
                x: 90,
                y: 70,
                width: 50,
                height: 40,
                ref_width: None,
                ref_height: None,
            },
            100,
            80,
        )
        .expect("out-of-bounds crop should clamp within image");
        assert_eq!(clamped, (90, 70, 10, 10));

        assert!(
            clamp_crop_box(
                &CropBox {
                    x: 10,
                    y: 10,
                    width: 0,
                    height: 20,
                    ref_width: None,
                    ref_height: None,
                },
                100,
                80,
            )
            .is_err(),
            "zero width crop must be rejected"
        );
        assert!(
            clamp_crop_box(
                &CropBox {
                    x: 10,
                    y: 10,
                    width: 20,
                    height: 0,
                    ref_width: None,
                    ref_height: None,
                },
                100,
                80,
            )
            .is_err(),
            "zero height crop must be rejected"
        );
        assert!(
            clamp_crop_box(
                &CropBox {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10,
                    ref_width: None,
                    ref_height: None,
                },
                0,
                80,
            )
            .is_err(),
            "zero-dimension source image must be rejected"
        );

        let temp_dir = base.join("out");
        let out_png = crop_image_to_temp_png(
            &img_path,
            &CropBox {
                x: 90,
                y: 70,
                width: 50,
                height: 40,
                ref_width: None,
                ref_height: None,
            },
            &temp_dir,
        )
        .expect("crop_image_to_temp_png should succeed");
        assert!(out_png.is_file());
        let cropped = image::open(&out_png).expect("cropped png should be readable");
        assert_eq!((cropped.width(), cropped.height()), (10, 10));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn crop_image_to_temp_png_handles_same_stem_without_collision() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_crop_collision_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let dir_a = base.join("folder_a");
        let dir_b = base.join("folder_b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let src_a = dir_a.join("photo.png");
        let src_b = dir_b.join("photo.png");
        image::RgbaImage::from_pixel(60, 60, image::Rgba([255, 0, 0, 255]))
            .save(&src_a)
            .unwrap();
        image::RgbaImage::from_pixel(60, 60, image::Rgba([0, 255, 0, 255]))
            .save(&src_b)
            .unwrap();

        let crop = CropBox {
            x: 10,
            y: 10,
            width: 20,
            height: 20,
            ref_width: None,
            ref_height: None,
        };
        let temp_dir = base.join("temp");
        let out_0 = crop_image_to_temp_png(&src_a, &crop, &temp_dir.join("item_0")).unwrap();
        let out_1 = crop_image_to_temp_png(&src_b, &crop, &temp_dir.join("item_1")).unwrap();
        assert_ne!(out_0, out_1);
        assert_eq!(out_0.file_name().and_then(|s| s.to_str()), Some("photo.png"));
        assert_eq!(out_1.file_name().and_then(|s| s.to_str()), Some("photo.png"));

        // Also verify calling twice with the exact same temp_dir preserves the stem via subfolder.
        let dup_dir = base.join("same_temp");
        let dup_0 = crop_image_to_temp_png(&src_a, &crop, &dup_dir).unwrap();
        let dup_1 = crop_image_to_temp_png(&src_b, &crop, &dup_dir).unwrap();
        assert_ne!(dup_0, dup_1);
        assert_eq!(dup_0.file_name().and_then(|s| s.to_str()), Some("photo.png"));
        assert_eq!(dup_1.file_name().and_then(|s| s.to_str()), Some("photo.png"));
        assert_eq!(
            image::open(&dup_0).unwrap().to_rgba8().get_pixel(0, 0),
            &image::Rgba([255, 0, 0, 255])
        );
        assert_eq!(
            image::open(&dup_1).unwrap().to_rgba8().get_pixel(0, 0),
            &image::Rgba([0, 255, 0, 255])
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn crop_image_region_scales_proportionally_for_ref_dimensions() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_crop_scale_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let ref_crop = CropBox {
            x: 1000,
            y: 600,
            width: 2000,
            height: 1500,
            ref_width: Some(4000),
            ref_height: Some(3000),
        };
        let scaled = clamp_crop_box(&ref_crop, 800, 600)
            .expect("proportional crop from 4000x3000 onto 800x600 must succeed");
        assert_eq!(scaled, (200, 120, 400, 300));

        let small_img_path = base.join("small.png");
        image::RgbaImage::from_pixel(800, 600, image::Rgba([30, 90, 180, 255]))
            .save(&small_img_path)
            .unwrap();
        let cropped_path = crop_image_to_temp_png(&small_img_path, &ref_crop, &base.join("out"))
            .expect("crop_image_to_temp_png should scale ref crop cleanly");
        let cropped = image::open(&cropped_path).unwrap();
        assert_eq!((cropped.width(), cropped.height()), (400, 300));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn load_image_preview_sync_resizes_large_images_and_keeps_original_dims() {
        use base64::Engine;

        let base = std::env::temp_dir().join(format!(
            "zenith_converter_preview_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let img_path = base.join("large.png");
        let img = image::RgbaImage::from_pixel(1600, 800, image::Rgba([10, 200, 120, 255]));
        img.save(&img_path).unwrap();

        let payload = load_image_preview_sync(&img_path).expect("preview payload should succeed");
        assert_eq!((payload.width, payload.height), (1600, 800));
        let b64 = payload
            .data_url
            .strip_prefix("data:image/png;base64,")
            .expect("png data url prefix");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("valid base64");
        let preview_img = image::load_from_memory(&bytes).expect("valid png bytes");
        assert_eq!((preview_img.width(), preview_img.height()), (1280, 640));

        // Ensure ConvertRequest remains backward compatible without `crop`.
        let legacy_json = r#"{"job_id":"j1","inputs":["a.png"],"to":"webp"}"#;
        let parsed: ConvertRequest =
            serde_json::from_str(legacy_json).expect("legacy ConvertRequest without crop");
        assert_eq!(parsed.crop, None);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn normalize_directory_hints_and_build_convert_args_preserve_folders_and_roots() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!(
            "zenith_dir_hints_test_{}_{}",
            std::process::id(),
            nanos
        ));
        let dotted_dir = base.join("v1.0");
        let image_named_dir = base.join("backup.png");
        let regular_file = base.join("photo.png");

        std::fs::create_dir_all(&dotted_dir).unwrap();
        std::fs::create_dir_all(&image_named_dir).unwrap();
        std::fs::write(&regular_file, b"not-a-dir").unwrap();

        let dotted_raw = dotted_dir.to_string_lossy().to_string();
        let dotted_with_slash = format!("{dotted_raw}\\");
        let image_dir_raw = image_named_dir.to_string_lossy().to_string();
        let file_raw = regular_file.to_string_lossy().to_string();

        let normalized = normalize_directory_hints_for_ui(vec![
            dotted_raw.clone(),
            dotted_with_slash.clone(),
            image_dir_raw.clone(),
            file_raw.clone(),
        ]);
        assert_eq!(
            normalized,
            vec![
                dotted_with_slash.clone(),
                dotted_with_slash,
                format!("{image_dir_raw}\\"),
                file_raw.clone(),
            ]
        );

        let _ = std::fs::remove_dir_all(&base);

        let paths = test_paths();
        let req = ConvertRequest {
            job_id: "job-dir-trim".to_string(),
            inputs: vec![
                r"C:\Users\Dev\v1.0\".to_string(),
                r"C:\Users\Dev\backup.png\".to_string(),
                r"C:\".to_string(),
            ],
            to: "iso".to_string(),
            preset: Some("to-iso".to_string()),
            output_dir: Some(r"D:\Out\".to_string()),
            quality: None,
            pages: None,
            split_every: None,
            split_parts: None,
            conflict: None,
            overwrite: None,
            keep_dates: None,
            zip: None,
            iso_filesystem: None,
            iso_label: None,
            crop: None,
        };
        assert_eq!(
            build_convert_args(&req, &paths),
            vec![
                "convert",
                r"C:\Users\Dev\v1.0",
                r"C:\Users\Dev\backup.png",
                r"C:\",
                "--preset",
                "to-iso",
                "-o",
                r"D:\Out",
                "--json",
            ]
        );
    }
}
