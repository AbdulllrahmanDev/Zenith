mod browser_drop;
mod engines;
mod explorer_menu;
mod jobs;
mod ole_drop;
mod state;
mod watches;

pub use browser_drop::*;
pub use engines::*;
pub use explorer_menu::*;
pub use jobs::*;
pub use ole_drop::*;
pub use state::*;
pub use watches::*;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager};

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub(crate) const MAX_STDERR_TAIL_LINES: usize = 20;
pub(crate) const MAX_STDERR_LINE_BYTES: usize = 64 * 1024;
pub(crate) const MAX_STDOUT_BYTES: usize = 16 * 1024 * 1024;

pub(crate) static CONVERTER_SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConverterPaths {
    pub root: PathBuf,
    pub bin_dir: PathBuf,
    pub cli_exe: PathBuf,
    pub engines_dir: PathBuf,
    pub state_file: PathBuf,
    pub downloads_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CropBox {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub ref_width: Option<u32>,
    #[serde(default)]
    pub ref_height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImagePreviewPayload {
    pub data_url: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConvertRequest {
    pub job_id: String,
    pub inputs: Vec<String>,
    pub to: String,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default)]
    pub quality: Option<u8>,
    #[serde(default)]
    pub pages: Option<String>,
    #[serde(default)]
    pub split_every: Option<u32>,
    #[serde(default)]
    pub split_parts: Option<u32>,
    #[serde(default)]
    pub conflict: Option<String>,
    #[serde(default)]
    pub overwrite: Option<bool>,
    #[serde(default)]
    pub keep_dates: Option<bool>,
    #[serde(default)]
    pub zip: Option<bool>,
    #[serde(default)]
    pub iso_filesystem: Option<String>,
    #[serde(default)]
    pub iso_label: Option<String>,
    #[serde(default)]
    pub crop: Option<CropBox>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolbarProfileState {
    pub id: String,
    pub category: String,
    pub label: String,
    #[serde(default)]
    pub primary_ids: Vec<String>,
    #[serde(default)]
    pub secondary_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConverterPresetConfig {
    pub id: String,
    pub name: String,
    pub target_format: String,
    #[serde(default)]
    pub quality: Option<u8>,
    #[serde(default)]
    pub pages: Option<String>,
    #[serde(default)]
    pub split_every: Option<u32>,
    #[serde(default)]
    pub split_parts: Option<u32>,
    #[serde(default)]
    pub conflict: Option<String>,
    #[serde(default)]
    pub keep_dates: Option<bool>,
    #[serde(default)]
    pub zip: Option<bool>,
    #[serde(default)]
    pub iso_filesystem: Option<String>,
    #[serde(default)]
    pub iso_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecentConversion {
    pub id: String,
    pub source_path: String,
    pub source_name: String,
    pub source_ext: String,
    pub output_path: String,
    pub output_format: String,
    pub timestamp_ms: u64,
    #[serde(default)]
    pub thumbnail_data_url: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct WatchRule {
    pub id: String,
    pub folder: String,
    pub target_format: String,
    #[serde(default)]
    pub preset_id: Option<String>,
    pub output_folder: String,
    pub recursive: bool,
    pub move_originals: bool,
    pub keep_dates: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WatchRuleStatus {
    pub id: String,
    pub running: bool,
    pub converted_count: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum WatchStdoutEvent {
    Started {
        folder: String,
        target: String,
        output_folder: String,
    },
    FileDone(ConvertedFileItem),
    Stopped,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ConverterState {
    #[serde(default)]
    pub profiles: Vec<ToolbarProfileState>,
    #[serde(default)]
    pub presets: Vec<ConverterPresetConfig>,
    #[serde(default)]
    pub recent: Vec<RecentConversion>,
    #[serde(default)]
    pub watch_rules: Vec<WatchRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConvertedFileItem {
    pub source: String,
    pub state: String,
    #[serde(default)]
    pub outputs: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_key: Option<String>,
    #[serde(default)]
    pub missing_engine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CliEvent {
    Progress {
        source: String,
        fraction: f64,
    },
    FileDone {
        source: String,
        outputs: Vec<String>,
        state: String,
        error: Option<String>,
        error_key: Option<String>,
        missing_engine: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CliOutcome {
    Completed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConvertJobResult {
    pub job_id: String,
    pub files: Vec<ConvertedFileItem>,
    pub missing_engine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConverterProgressEvent {
    pub job_id: String,
    pub kind: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fraction: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing_engine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConverterRuntimeStatus {
    pub core_installed: bool,
    pub version: Option<String>,
    pub cli_path: String,
    pub installing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CoreInstallProgressEvent {
    pub stage: String,
    pub fraction: f64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EnginePackInfo {
    pub id: String,
    pub status: String,
    pub version: Option<String>,
    pub downloadable: bool,
    pub download_size: u64,
    pub installed_size: u64,
    pub converters: Vec<String>,
    pub outdated: bool,
    pub from_system: bool,
    pub folder: Option<String>,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EngineInstallProgressEvent {
    pub id: String,
    pub stage: String,
    pub component: String,
    pub fraction: f64,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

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

pub fn shutdown_converter() {
    CONVERTER_SHUTTING_DOWN.store(true, Ordering::SeqCst);
    let mut pids_to_kill = watches::drain_active_watch_pids_for_shutdown();
    pids_to_kill.extend(jobs::drain_active_job_pids_for_shutdown());
    for pid in pids_to_kill {
        jobs::terminate_process_tree(pid);
    }
}
