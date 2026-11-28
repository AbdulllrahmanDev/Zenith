use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use tokio::sync::watch;

#[allow(unused_imports)]
use super::{cli::*, drop_target::*, engines::*, overlay::*, state::*, watch::*};

pub(super) const MAX_STDERR_TAIL_LINES: usize = 20;
pub(super) const MAX_STDERR_LINE_BYTES: usize = 64 * 1024;
pub(super) const MAX_STDOUT_BYTES: usize = 16 * 1024 * 1024;
pub(super) const FILEE_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/KnifeLemon/Filee/releases/latest";
pub(super) const GITHUB_USER_AGENT: &str = "Zenith-Converter/1.0";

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
    #[allow(dead_code)]
    Cancelled,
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

pub(super) struct ActiveJobState {
    pub(super) pid: Option<u32>,
    pub(super) cancelled: bool,
    pub(super) cancel_tx: watch::Sender<bool>,
}

pub(super) static ACTIVE_CONVERTER_JOBS: OnceLock<Mutex<HashMap<String, ActiveJobState>>> = OnceLock::new();
pub(super) static CORE_INSTALLING: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_ENGINE_OPS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
type CliVersionCacheEntry = (PathBuf, u64, Option<std::time::SystemTime>, String);
pub(super) static CACHED_CLI_VERSION: OnceLock<Mutex<Option<CliVersionCacheEntry>>> = OnceLock::new();
pub(super) static CONVERTER_SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
pub(super) static WATCH_GENERATION_SEQ: AtomicU64 = AtomicU64::new(1);
pub(super) static WATCH_HISTORY_SEQ: AtomicU64 = AtomicU64::new(1);
pub(super) static WATCH_RECONCILE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

pub(super) struct ActiveWatchEntry {
    pub(super) generation: u64,
    pub(super) effective_args: Vec<String>,
    pub(super) pid: Option<u32>,
    pub(super) cancel_tx: watch::Sender<bool>,
    pub(super) running: bool,
    pub(super) converted_count: u64,
    pub(super) last_error: Option<String>,
}

#[derive(Default)]
pub(super) struct WatchManagerState {
    pub(super) ordered_ids: Vec<String>,
    pub(super) entries: HashMap<String, ActiveWatchEntry>,
}

pub(super) static WATCH_MANAGER: OnceLock<Mutex<WatchManagerState>> = OnceLock::new();

pub(super) fn watch_manager() -> &'static Mutex<WatchManagerState> {
    WATCH_MANAGER.get_or_init(|| Mutex::new(WatchManagerState::default()))
}

pub(super) fn watch_reconcile_lock() -> &'static tokio::sync::Mutex<()> {
    WATCH_RECONCILE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub(super) fn active_jobs_map() -> &'static Mutex<HashMap<String, ActiveJobState>> {
    ACTIVE_CONVERTER_JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn active_engine_ops_set() -> &'static Mutex<HashSet<String>> {
    ACTIVE_ENGINE_OPS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(super) fn cli_version_cache() -> &'static Mutex<Option<CliVersionCacheEntry>> {
    CACHED_CLI_VERSION.get_or_init(|| Mutex::new(None))
}

pub(super) struct CoreInstallingGuard;

impl Drop for CoreInstallingGuard {
    fn drop(&mut self) {
        CORE_INSTALLING.store(false, Ordering::SeqCst);
    }
}

pub(super) struct ActiveEngineOpGuard {
    pub(super) id: String,
}

impl Drop for ActiveEngineOpGuard {
    fn drop(&mut self) {
        if let Ok(mut ops) = active_engine_ops_set().lock() {
            ops.remove(&self.id);
        }
    }
}

pub(super) struct ActiveJobGuard {
    pub(super) job_id: String,
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        if let Ok(mut jobs) = active_jobs_map().lock() {
            jobs.remove(&self.job_id);
        }
    }
}

