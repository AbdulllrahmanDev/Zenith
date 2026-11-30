use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::net::TcpListener;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY, WM_QUIT,
};

use crate::utils::{lock_recover, CREATE_NO_WINDOW};
const MIN_VALID_MODEL_BYTES: u64 = 30 * 1024 * 1024;
const WHISPER_RUNTIME_ZIP_URL: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip";
const WHISPER_RUNTIME_APPROX_MB: f64 = 9.2;

const MODEL_BASE_FILENAME: &str = "ggml-base-q5_1.bin";
const MODEL_BASE_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q5_1.bin";
const MODEL_BASE_APPROX_MB: f64 = 57.0;

const MODEL_TURBO_FILENAME: &str = "ggml-large-v3-turbo-q5_0.bin";
const MODEL_TURBO_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin";
const MODEL_TURBO_APPROX_MB: f64 = 547.0;

const MODEL_SMALL_FILENAME: &str = "ggml-small-q5_1.bin";
const MODEL_SMALL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin";
const MODEL_SMALL_APPROX_MB: f64 = 181.0;

const MAX_RECORDING_MS: u64 = 120_000;
const STREAM_POLL_MS: u64 = 300;
const HK_VOICE_DICTATE: i32 = 101;
const HK_VOICE_PASTE: i32 = 102;
const HK_VOICE_SHELF: i32 = 103;
const HK_VOICE_NOTE: i32 = 104;
const HK_VOICE_TASK: i32 = 105;
const WM_APP_REBIND_VOICE: u32 = 0x8002;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceRuntimeStatus {
    pub model_id: String,
    pub model_downloaded: bool,
    pub runtime_ready: bool,
    pub ready: bool,
    pub downloading: bool,
    pub percent: u8,
    pub downloaded_mb: f64,
    pub total_mb: f64,
    pub phase: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceStatePayload {
    pub status: String, // "idle" | "starting" | "recording" | "transcribing" | "error"
    pub target: String, // "dictate" | "ai-chat"
    pub partial_text: String,
    pub final_text: String,
    pub level: f32,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

struct WhisperServerState {
    child: Child,
    port: u16,
    model_path: PathBuf,
}

struct CaptureSession {
    target: String,
    samples: Arc<Mutex<Vec<i16>>>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    started_at: Instant,
    stream_cancel: Arc<AtomicBool>,
    committed_idx: Arc<AtomicUsize>,
    has_pasted: Arc<AtomicBool>,
    chunk_lock: Arc<tokio::sync::Mutex<()>>,
}

static SERVER_PROC: OnceLock<Mutex<Option<WhisperServerState>>> = OnceLock::new();
static DOWNLOAD_STATE: OnceLock<Mutex<VoiceRuntimeStatus>> = OnceLock::new();
static CANCEL_DOWNLOAD: AtomicBool = AtomicBool::new(false);
static CAPTURE_SESSION: OnceLock<Mutex<Option<CaptureSession>>> = OnceLock::new();

static MONOTONIC_EPOCH: OnceLock<Instant> = OnceLock::new();
static LAST_ACTIVITY_SECS: AtomicU64 = AtomicU64::new(0);
static ACTIVE_REQUESTS: AtomicUsize = AtomicUsize::new(0);
static IDLE_WATCHER_STARTED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug)]
struct VoiceHotkeyConfig {
    enabled: bool,
    main_spec: String,
    multi_enabled: bool,
    paste_spec: String,
    shelf_spec: String,
    note_spec: String,
    task_spec: String,
}

static HK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static PENDING_HOTKEY: OnceLock<Mutex<Option<VoiceHotkeyConfig>>> = OnceLock::new();
static VOICE_APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();

const MOD_BIT_CTRL: u8 = 1;
const MOD_BIT_ALT: u8 = 2;
const MOD_BIT_SHIFT: u8 = 4;
const MOD_BIT_WIN: u8 = 8;

static MODIFIER_CHORDS: OnceLock<Mutex<Vec<(u8, &'static str)>>> = OnceLock::new();
static HAS_ANY_CHORD: AtomicBool = AtomicBool::new(false);
static ACTIVE_CHORD_MASK: AtomicU8 = AtomicU8::new(0);
static HELD_MODS: AtomicU8 = AtomicU8::new(0);
static CHORD_FIRED: AtomicBool = AtomicBool::new(false);
static VOICE_STARTING: AtomicBool = AtomicBool::new(false);
static VOICE_RECORDING_ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_START_MS: AtomicU64 = AtomicU64::new(0);
static TRIGGER_HOLD_MODE: AtomicBool = AtomicBool::new(false);
static HOLD_ACTIVE: AtomicBool = AtomicBool::new(false);
static HOLD_STOP_PENDING: AtomicBool = AtomicBool::new(false);
static HOLD_RELEASE_GEN: AtomicU64 = AtomicU64::new(0);
static SERVER_START_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static REGISTERED_HOTKEYS: OnceLock<Mutex<std::collections::HashMap<i32, (u32, u32)>>> =
    OnceLock::new();

fn server_start_lock() -> &'static tokio::sync::Mutex<()> {
    SERVER_START_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn registered_hotkeys_lock() -> &'static Mutex<std::collections::HashMap<i32, (u32, u32)>> {
    REGISTERED_HOTKEYS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

fn server_mutex() -> &'static Mutex<Option<WhisperServerState>> {
    SERVER_PROC.get_or_init(|| Mutex::new(None))
}

fn capture_mutex() -> &'static Mutex<Option<CaptureSession>> {
    CAPTURE_SESSION.get_or_init(|| Mutex::new(None))
}

fn pending_hotkey_lock() -> &'static Mutex<Option<VoiceHotkeyConfig>> {
    PENDING_HOTKEY.get_or_init(|| Mutex::new(None))
}

fn modifier_chords_lock() -> &'static Mutex<Vec<(u8, &'static str)>> {
    MODIFIER_CHORDS.get_or_init(|| Mutex::new(Vec::new()))
}

fn download_mutex() -> &'static Mutex<VoiceRuntimeStatus> {
    DOWNLOAD_STATE.get_or_init(|| {
        Mutex::new(VoiceRuntimeStatus {
            model_id: "turbo".to_string(),
            model_downloaded: false,
            runtime_ready: false,
            ready: false,
            downloading: false,
            percent: 0,
            downloaded_mb: 0.0,
            total_mb: MODEL_TURBO_APPROX_MB + WHISPER_RUNTIME_APPROX_MB,
            phase: "idle".to_string(),
            error: None,
        })
    })
}

fn monotonic_secs() -> u64 {
    MONOTONIC_EPOCH.get_or_init(Instant::now).elapsed().as_secs()
}

fn monotonic_ms() -> u64 {
    MONOTONIC_EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn touch_activity() {
    LAST_ACTIVITY_SECS.store(monotonic_secs(), Ordering::Release);
}

struct ActiveRequestGuard;

impl ActiveRequestGuard {
    fn enter() -> Self {
        ACTIVE_REQUESTS.fetch_add(1, Ordering::AcqRel);
        touch_activity();
        Self
    }
}

impl Drop for ActiveRequestGuard {
    fn drop(&mut self) {
        touch_activity();
        ACTIVE_REQUESTS.fetch_sub(1, Ordering::AcqRel);
    }
}

fn normalize_model_id(id: &str) -> &'static str {
    match id.trim() {
        "small" => "small",
        "turbo" => "turbo",
        _ => "base",
    }
}

fn model_spec(model_id: &str) -> (&'static str, &'static str, &'static str, f64) {
    match normalize_model_id(model_id) {
        "small" => (
            "small",
            MODEL_SMALL_FILENAME,
            MODEL_SMALL_URL,
            MODEL_SMALL_APPROX_MB,
        ),
        "turbo" => (
            "turbo",
            MODEL_TURBO_FILENAME,
            MODEL_TURBO_URL,
            MODEL_TURBO_APPROX_MB,
        ),
        _ => (
            "base",
            MODEL_BASE_FILENAME,
            MODEL_BASE_URL,
            MODEL_BASE_APPROX_MB,
        ),
    }
}

fn configured_model_id(app: &AppHandle) -> String {
    crate::utils::get_setting_str(app, "zenith-voice-model")
        .map(|s| normalize_model_id(&s).to_string())
        .unwrap_or_else(|| "base".to_string())
}

fn configured_voice_engine(app: &AppHandle) -> String {
    crate::utils::get_setting_str(app, "zenith-voice-engine")
        .map(|s| if s.trim() == "groq" { "groq" } else { "local" }.to_string())
        .unwrap_or_else(|| "local".to_string())
}

fn configured_output_mode(app: &AppHandle) -> String {
    match crate::utils::get_setting_str(app, "zenith-voice-output-mode")
        .as_deref()
        .map(str::trim)
    {
        Some("paste") => "paste".to_string(),
        Some("shelf") => "shelf".to_string(),
        Some("note") => "note".to_string(),
        Some("task") => "task".to_string(),
        _ => {
            let auto_paste = crate::utils::get_setting_str(app, "zenith-voice-auto-paste")
                .map(|v| v != "false")
                .unwrap_or(true);
            if auto_paste {
                "paste".to_string()
            } else {
                "shelf".to_string()
            }
        }
    }
}

fn resolve_destination(app: &AppHandle, target: &str) -> String {
    if target == "dictate" {
        configured_output_mode(app)
    } else {
        target.to_string()
    }
}

fn configured_language(app: &AppHandle) -> String {
    match crate::utils::get_setting_str(app, "zenith-voice-language")
        .as_deref()
        .map(str::trim)
    {
        Some("ar") => "ar".to_string(),
        Some("en") => "en".to_string(),
        Some("ar-en") => "ar-en".to_string(),
        _ => "auto".to_string(),
    }
}

fn voice_base_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("zenith"))
        .join("ai")
        .join("voice")
}

fn voice_runtime_dir(app: &AppHandle) -> PathBuf {
    voice_base_dir(app).join("runtime")
}

fn voice_models_dir(app: &AppHandle) -> PathBuf {
    voice_base_dir(app).join("models")
}

fn is_valid_model_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() >= MIN_VALID_MODEL_BYTES)
        .unwrap_or(false)
}

fn resolve_model_path(app: &AppHandle, model_id: &str) -> Option<PathBuf> {
    let (_, filename, _, _) = model_spec(model_id);
    let candidate = voice_models_dir(app).join(filename);
    if is_valid_model_file(&candidate) {
        Some(candidate)
    } else {
        None
    }
}

fn is_runtime_ready(app: &AppHandle) -> bool {
    let dir = voice_runtime_dir(app);
    dir.join("whisper-server.exe").is_file() && dir.join("whisper.dll").is_file()
}

fn emit_download_status(app: &AppHandle, mutator: impl FnOnce(&mut VoiceRuntimeStatus)) {
    let snapshot = {
        let mut guard = lock_recover(download_mutex());
        mutator(&mut guard);
        guard.clone()
    };
    let _ = app.emit("voice-download-progress", snapshot);
}

fn emit_voice_state(app: &AppHandle, payload: VoiceStatePayload) {
    let _ = app.emit("voice-state", payload);
}

#[tauri::command]
pub fn voice_get_status(app: AppHandle, model: Option<String>) -> VoiceRuntimeStatus {
    let model_id = model
        .as_deref()
        .map(|m| normalize_model_id(m).to_string())
        .unwrap_or_else(|| configured_model_id(&app));
    let (_, _, _, approx_mb) = model_spec(&model_id);
    let model_ok = resolve_model_path(&app, &model_id).is_some();
    let rt_ok = is_runtime_ready(&app);
    let mut guard = lock_recover(download_mutex());
    if !guard.downloading {
        guard.model_id = model_id;
        guard.model_downloaded = model_ok;
        guard.runtime_ready = rt_ok;
        guard.ready = model_ok && rt_ok;
        guard.total_mb = approx_mb + WHISPER_RUNTIME_APPROX_MB;
        guard.percent = if guard.ready { 100 } else { 0 };
        guard.phase = if guard.ready { "ready" } else { "idle" }.to_string();
    }
    guard.clone()
}

#[tauri::command]
pub fn voice_cancel_download() {
    CANCEL_DOWNLOAD.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub fn voice_delete_model(app: AppHandle, model: Option<String>) -> Result<(), String> {
    stop_whisper_server();
    let model_id = model
        .as_deref()
        .map(|m| normalize_model_id(m).to_string())
        .unwrap_or_else(|| configured_model_id(&app));
    let (_, filename, _, _) = model_spec(&model_id);
    let path = voice_models_dir(&app).join(filename);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("Failed to delete voice model: {e}"))?;
    }
    let part = voice_models_dir(&app).join(format!("{filename}.part"));
    if part.exists() {
        let _ = std::fs::remove_file(&part);
    }
    emit_download_status(&app, |s| {
        s.downloading = false;
        s.model_id = model_id.clone();
        s.model_downloaded = false;
        s.runtime_ready = is_runtime_ready(&app);
        s.ready = false;
        s.percent = 0;
        s.phase = "idle".to_string();
        s.error = None;
    });
    Ok(())
}

#[tauri::command]
pub async fn voice_download_runtime_and_model(
    app: AppHandle,
    model: Option<String>,
) -> Result<(), String> {
    {
        let guard = lock_recover(download_mutex());
        if guard.downloading {
            return Ok(());
        }
    }
    CANCEL_DOWNLOAD.store(false, Ordering::SeqCst);

    let model_id = model
        .as_deref()
        .map(|m| normalize_model_id(m).to_string())
        .unwrap_or_else(|| configured_model_id(&app));
    let (_, filename, model_url, model_approx_mb) = model_spec(&model_id);

    let runtime_dir = voice_runtime_dir(&app);
    let models_dir = voice_models_dir(&app);
    std::fs::create_dir_all(&runtime_dir).map_err(|e| format!("Dir create failed: {e}"))?;
    std::fs::create_dir_all(&models_dir).map_err(|e| format!("Dir create failed: {e}"))?;

    let need_runtime = !is_runtime_ready(&app);
    let need_model = resolve_model_path(&app, &model_id).is_none();

    let total_mb = (if need_runtime { WHISPER_RUNTIME_APPROX_MB } else { 0.0 })
        + (if need_model { model_approx_mb } else { 0.0 });

    emit_download_status(&app, |s| {
        s.model_id = model_id.clone();
        s.downloading = true;
        s.percent = 0;
        s.downloaded_mb = 0.0;
        s.total_mb = total_mb.max(1.0);
        s.phase = if need_runtime { "runtime" } else { "model" }.to_string();
        s.error = None;
    });

    struct DownloadResetGuard {
        app: AppHandle,
        finished: bool,
    }
    impl Drop for DownloadResetGuard {
        fn drop(&mut self) {
            if !self.finished {
                let cancelled = CANCEL_DOWNLOAD.load(Ordering::SeqCst);
                emit_download_status(&self.app, |s| {
                    if s.downloading {
                        s.downloading = false;
                        if cancelled {
                            s.phase = "idle".to_string();
                            s.error = None;
                        } else {
                            s.phase = "error".to_string();
                            if s.error.is_none() {
                                s.error = Some("Download aborted unexpectedly".to_string());
                            }
                        }
                    }
                });
            }
        }
    }
    let mut download_guard = DownloadResetGuard {
        app: app.clone(),
        finished: false,
    };

    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(45))
        .user_agent("Zenith-Voice/1.0")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut base_bytes = 0u64;
    let approx_total_bytes = (total_mb.max(1.0) * 1024.0 * 1024.0) as u64;

    if need_runtime {
        let zip_part = runtime_dir.join("whisper-runtime.zip.part");
        match stream_download_to_file(
            &app,
            &client,
            WHISPER_RUNTIME_ZIP_URL,
            &zip_part,
            "runtime",
            base_bytes,
            approx_total_bytes,
        )
        .await
        {
            Ok(bytes) => {
                base_bytes += bytes;
                emit_download_status(&app, |s| {
                    s.phase = "extract".to_string();
                });
                let zip_clone = zip_part.clone();
                let rt_clone = runtime_dir.clone();
                let extract_res = tokio::task::spawn_blocking(move || {
                    extract_whisper_zip(&zip_clone, &rt_clone)
                })
                .await
                .map_err(|e| format!("Extract join error: {e}"))?;
                let _ = std::fs::remove_file(&zip_part);
                if let Err(err) = extract_res {
                    download_guard.finished = true;
    emit_download_status(&app, |s| {
                        s.downloading = false;
                        s.phase = "error".to_string();
                        s.error = Some(err.clone());
                    });
                    return Err(err);
                }
            }
            Err(err) => {
                let cancelled = CANCEL_DOWNLOAD.load(Ordering::SeqCst);
                if cancelled {
                    let _ = std::fs::remove_file(&zip_part);
                }
                download_guard.finished = true;
    emit_download_status(&app, |s| {
                    s.downloading = false;
                    s.phase = if cancelled { "idle" } else { "error" }.to_string();
                    s.error = if cancelled { None } else { Some(err.clone()) };
                });
                return Err(err);
            }
        }
    }

    if need_model {
        let model_final = models_dir.join(filename);
        let model_part = models_dir.join(format!("{filename}.part"));
        match stream_download_to_file(
            &app,
            &client,
            model_url,
            &model_part,
            "model",
            base_bytes,
            approx_total_bytes,
        )
        .await
        {
            Ok(_) => {
                if model_final.exists() {
                    let _ = std::fs::remove_file(&model_final);
                }
                if let Err(e) = std::fs::rename(&model_part, &model_final) {
                    let _ = std::fs::remove_file(&model_part);
                    let msg = format!("Failed to finalize voice model file: {e}");
                    download_guard.finished = true;
    emit_download_status(&app, |s| {
                        s.downloading = false;
                        s.phase = "error".to_string();
                        s.error = Some(msg.clone());
                    });
                    return Err(msg);
                }
            }
            Err(err) => {
                let cancelled = CANCEL_DOWNLOAD.load(Ordering::SeqCst);
                if cancelled {
                    let _ = std::fs::remove_file(&model_part);
                }
                download_guard.finished = true;
    emit_download_status(&app, |s| {
                    s.downloading = false;
                    s.phase = if cancelled { "idle" } else { "error" }.to_string();
                    s.error = if cancelled { None } else { Some(err.clone()) };
                });
                return Err(err);
            }
        }
    }

    download_guard.finished = true;
    emit_download_status(&app, |s| {
        let m_ok = resolve_model_path(&app, &model_id).is_some();
        let r_ok = is_runtime_ready(&app);
        s.model_id = model_id;
        s.downloading = false;
        s.model_downloaded = m_ok;
        s.runtime_ready = r_ok;
        s.ready = m_ok && r_ok;
        s.percent = if s.ready { 100 } else { 0 };
        s.phase = if s.ready { "ready" } else { "idle" }.to_string();
        s.error = None;
    });

    Ok(())
}

async fn stream_download_to_file(
    app: &AppHandle,
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    phase: &str,
    base_bytes: u64,
    approx_total_bytes: u64,
) -> Result<u64, String> {
    const MAX_RETRIES: u32 = 6;
    let mut last_err = String::new();

    for attempt in 1..=MAX_RETRIES {
        if CANCEL_DOWNLOAD.load(Ordering::SeqCst) {
            return Err("تم إلغاء التنزيل".to_string());
        }

        let existing = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
        let mut req = client.get(url);
        if existing > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={existing}-"));
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("Download failed ({url}): {e}");
                if attempt < MAX_RETRIES {
                    tokio::time::sleep(Duration::from_secs((attempt * 2).min(8) as u64)).await;
                    continue;
                }
                return Err(last_err);
            }
        };

        let status = resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing > 0 {
            return Ok(existing);
        }
        if !status.is_success() {
            last_err = format!("HTTP {status} while downloading {url}");
            if (status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS)
                && attempt < MAX_RETRIES
            {
                tokio::time::sleep(Duration::from_secs((attempt * 2).min(8) as u64)).await;
                continue;
            }
            return Err(last_err);
        }

        let is_partial = status == reqwest::StatusCode::PARTIAL_CONTENT && existing > 0;
        let content_len = resp.content_length().unwrap_or(0);
        let total_est = if content_len > 0 {
            let file_total = if is_partial { existing + content_len } else { content_len };
            (base_bytes + file_total).max(approx_total_bytes)
        } else {
            approx_total_bytes.max(1)
        };

        let mut file = if is_partial {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dest)
                .map_err(|e| format!("File open error: {e}"))?
        } else {
            std::fs::File::create(dest).map_err(|e| format!("File create error: {e}"))?
        };

        let mut downloaded = if is_partial { existing } else { 0 };
        let mut stream = resp.bytes_stream();
        let mut last_emit = Instant::now();
        let mut stream_err: Option<String> = None;

        while let Some(chunk_res) = stream.next().await {
            if CANCEL_DOWNLOAD.load(Ordering::SeqCst) {
                return Err("تم إلغاء التنزيل".to_string());
            }
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(e) => {
                    stream_err = Some(format!("Stream read error: {e}"));
                    break;
                }
            };
            file.write_all(&chunk)
                .map_err(|e| format!("Disk write error: {e}"))?;
            downloaded += chunk.len() as u64;

            if last_emit.elapsed() >= Duration::from_millis(180) {
                let overall = base_bytes + downloaded;
                let pct = ((overall as f64 / total_est as f64) * 100.0).clamp(0.0, 99.0) as u8;
                let dl_mb = overall as f64 / (1024.0 * 1024.0);
                let tot_mb = total_est as f64 / (1024.0 * 1024.0);
                let ph = phase.to_string();
                emit_download_status(app, |s| {
                    s.phase = ph;
                    s.percent = pct;
                    s.downloaded_mb = dl_mb;
                    s.total_mb = tot_mb;
                });
                last_emit = Instant::now();
            }
        }

        file.flush().map_err(|e| format!("Flush error: {e}"))?;

        if let Some(err) = stream_err {
            last_err = err;
            if attempt < MAX_RETRIES {
                tokio::time::sleep(Duration::from_secs((attempt * 2).min(8) as u64)).await;
                continue;
            }
            return Err(last_err);
        }

        return Ok(downloaded);
    }

    Err(last_err)
}

fn extract_whisper_zip(zip_path: &Path, out_dir: &Path) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| format!("Open zip failed: {e}"))?;
    let mut archive = zip::ZipArchive::new(f).map_err(|e| format!("Invalid zip: {e}"))?;
    let mut extracted_server = false;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Zip entry error: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let Some(fname) = Path::new(entry.name())
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
        else {
            continue;
        };
        let lower = fname.to_ascii_lowercase();
        let needed = lower == "whisper-server.exe" || lower.ends_with(".dll");
        if !needed {
            continue;
        }
        if lower == "whisper-server.exe" {
            extracted_server = true;
        }
        let dst = out_dir.join(&fname);
        let mut out_file =
            std::fs::File::create(&dst).map_err(|e| format!("Write {fname} failed: {e}"))?;
        std::io::copy(&mut entry, &mut out_file)
            .map_err(|e| format!("Extract {fname} failed: {e}"))?;
    }
    if !extracted_server {
        return Err("whisper-server.exe not found in archive".to_string());
    }
    Ok(())
}

pub fn stop_whisper_server() {
    if let Ok(mut guard) = server_mutex().lock() {
        if let Some(mut st) = guard.take() {
            let _ = st.child.kill();
            let _ = st.child.wait();
        }
    }
}

fn start_idle_watcher_once(app: &AppHandle) {
    if IDLE_WATCHER_STARTED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let timeout_secs = crate::utils::get_setting_str(&app_handle, "zenith-local-ai-idle-timeout")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if timeout_secs == 0 {
                continue;
            }
            let active = ACTIVE_REQUESTS.load(Ordering::Acquire);
            let recording = capture_mutex()
                .lock()
                .map(|g| g.is_some())
                .unwrap_or(false);
            let idle_secs = monotonic_secs().saturating_sub(LAST_ACTIVITY_SECS.load(Ordering::Acquire));
            if active == 0 && !recording && idle_secs >= timeout_secs {
                let has_server = server_mutex()
                    .lock()
                    .map(|g| g.is_some())
                    .unwrap_or(false);
                if has_server && ACTIVE_REQUESTS.load(Ordering::Acquire) == 0 {
                    stop_whisper_server();
                }
            }
        }
    });
}

fn find_free_port() -> Result<u16, String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Port bind failed: {e}"))?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| format!("Port read failed: {e}"))
}

async fn ensure_whisper_server_running(app: &AppHandle) -> Result<u16, String> {
    start_idle_watcher_once(app);
    touch_activity();

    let _start_guard = server_start_lock().lock().await;

    if !is_runtime_ready(app) {
        return Err(
            "أدوات Whisper غير مثبتة بعد — افتح إعدادات الذكاء الاصطناعي واضغط «تحميل أداة الصوت والموديل»"
                .to_string(),
        );
    }
    let model_id = configured_model_id(app);
    let model_path = resolve_model_path(app, &model_id).ok_or_else(|| {
        "موديل الصوت المحلي غير محمّل بعد — افتح إعدادات الذكاء الاصطناعي واضغط «تحميل أداة الصوت والموديل»"
            .to_string()
    })?;

    if let Ok(mut guard) = server_mutex().lock() {
        if let Some(st) = guard.as_mut() {
            let alive = st.child.try_wait().ok().flatten().is_none();
            if alive && st.model_path == model_path {
                return Ok(st.port);
            }
            let _ = st.child.kill();
            let _ = st.child.wait();
            *guard = None;
        }
    }

    let port = find_free_port()?;
    let runtime_dir = voice_runtime_dir(app);
    let exe = runtime_dir.join("whisper-server.exe");
    let threads = std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1).clamp(1, 6))
        .unwrap_or(2);

    let child = Command::new(&exe)
        .current_dir(&runtime_dir)
        .args([
            "-m",
            &model_path.to_string_lossy(),
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "-t",
            &threads.to_string(),
            "-bo",
            "1",
            "-bs",
            "1",
            "-nt",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("تعذر تشغيل whisper-server: {e}"))?;

    if let Ok(mut guard) = server_mutex().lock() {
        *guard = Some(WhisperServerState {
            child,
            port,
            model_path,
        });
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let health_url = format!("http://127.0.0.1:{port}/");
    let start = Instant::now();

    while start.elapsed() < Duration::from_secs(35) {
        if let Ok(mut guard) = server_mutex().lock() {
            if let Some(st) = guard.as_mut() {
                if let Ok(Some(status)) = st.child.try_wait() {
                    *guard = None;
                    return Err(format!("توقف whisper-server بشكل غير متوقع ({status})"));
                }
            }
        }
        if let Ok(resp) = client.get(&health_url).send().await {
            if resp.status().is_success() {
                touch_activity();
                return Ok(port);
            }
        }
        tokio::time::sleep(Duration::from_millis(180)).await;
    }

    stop_whisper_server();
    Err("انتهت مهلة تشغيل whisper-server".to_string())
}

pub fn encode_wav_16k_mono(samples: &[i16]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&16000u32.to_le_bytes());
    out.extend_from_slice(&32000u32.to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

pub fn resample_to_16k_mono(input: &[f32], src_rate: u32, channels: u16) -> Vec<i16> {
    let ch = channels.max(1) as usize;
    let frames = input.len() / ch;
    if frames == 0 || src_rate == 0 {
        return Vec::new();
    }
    let mut mono = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut sum = 0.0f32;
        let base = f * ch;
        for c in 0..ch {
            sum += input[base + c];
        }
        mono.push(sum / ch as f32);
    }

    if src_rate == 16_000 {
        return mono
            .into_iter()
            .map(|v| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16)
            .collect();
    }

    let out_len = ((frames as f64) * 16_000.0 / (src_rate as f64)).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = (i as f64) * (src_rate as f64) / 16_000.0;
        let idx = (src_pos.floor() as usize).min(frames - 1);
        let next = (idx + 1).min(frames - 1);
        let frac = (src_pos - idx as f64) as f32;
        let sample = mono[idx] * (1.0 - frac) + mono[next] * frac;
        out.push((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16);
    }
    out
}

pub fn compute_rms_level(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples
        .iter()
        .map(|&s| {
            let f = s as f64 / 32768.0;
            f * f
        })
        .sum();
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    (rms * 10.0).clamp(0.0, 1.0)
}

pub fn should_flush_live_chunk(uncommitted: &[i16]) -> bool {
    const MIN_PAUSE_CHUNK_SAMPLES: usize = 14_400; // 0.9s @ 16kHz
    const SILENCE_TAIL_SAMPLES: usize = 8_800; // 0.55s @ 16kHz
    const MAX_CONTINUOUS_CHUNK_SAMPLES: usize = 56_000; // 3.5s @ 16kHz
    const SPEECH_RMS_THRESHOLD: f32 = 0.06;
    const SILENCE_RMS_THRESHOLD: f32 = 0.045;

    if uncommitted.len() < MIN_PAUSE_CHUNK_SAMPLES {
        return false;
    }
    if compute_rms_level(uncommitted) < SPEECH_RMS_THRESHOLD {
        return false;
    }
    if uncommitted.len() >= MAX_CONTINUOUS_CHUNK_SAMPLES {
        return true;
    }
    let tail_start = uncommitted.len().saturating_sub(SILENCE_TAIL_SAMPLES);
    compute_rms_level(&uncommitted[tail_start..]) < SILENCE_RMS_THRESHOLD
}

pub fn format_chunk_for_paste(text: &str, already_pasted: bool) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if already_pasted {
        format!(" {trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn whisper_lang_and_prompt(mode: &str) -> (Option<&'static str>, Option<&'static str>) {
    match mode {
        "ar" => (
            Some("ar"),
            Some("بسم الله الرحمن الرحيم، السلام عليكم، هذا نص عربي واضح وفصيح."),
        ),
        "en" => (Some("en"), Some("Hello, this is clear English speech.")),
        "ar-en" => (
            None,
            Some("السلام عليكم، هذا كلام مختلط بين العربية والإنجليزية. We mix English terms like API, settings, update, build, code, and Windows inside Arabic sentences, and Arabic words inside English. Only Arabic and English."),
        ),
        "ar-en-fallback" => (
            Some("ar"),
            Some("السلام عليكم، هذا كلام مختلط بين العربية والإنجليزية. We mix English terms like API, settings, update, build, code, and Windows inside Arabic sentences, and Arabic words inside English."),
        ),
        _ => (None, None),
    }
}

pub fn has_non_ar_en_script(text: &str) -> bool {
    text.chars().any(|c| {
        if !c.is_alphabetic() {
            return false;
        }
        let is_arabic = matches!(
            c,
            '\u{0600}'..='\u{06FF}'
                | '\u{0750}'..='\u{077F}'
                | '\u{08A0}'..='\u{08FF}'
                | '\u{FB50}'..='\u{FDFF}'
                | '\u{FE70}'..='\u{FEFF}'
        );
        let is_latin = matches!(c, 'A'..='Z' | 'a'..='z' | '\u{00C0}'..='\u{024F}');
        !is_arabic && !is_latin
    })
}

pub fn build_whisper_multipart(wav: &[u8], language: &str) -> (String, Vec<u8>) {
    let boundary = "----ZenithWhisperBoundary7MA4YWxkTrZu0gW";
    let mut body = Vec::with_capacity(wav.len() + 512);

    let mut push_field = |name: &str, val: &str| {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{val}\r\n")
                .as_bytes(),
        );
    };

    let (lang, prompt) = whisper_lang_and_prompt(language);
    push_field("temperature", "0.0");
    push_field("temperature_inc", "0.0");
    push_field("response_format", "json");
    push_field("language", lang.unwrap_or("auto"));
    if let Some(p) = prompt {
        push_field("prompt", p);
    }

    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    (format!("multipart/form-data; boundary={boundary}"), body)
}

pub fn parse_whisper_response(body: &str) -> String {
    let raw = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["text"].as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| body.to_string());

    let mut cleaned = raw.trim().to_string();
    for marker in ["[BLANK_AUDIO]", "[SILENCE]", "(music)", "(applause)", "[Music]"] {
        cleaned = cleaned.replace(marker, "");
    }
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn transcribe_wav(
    app: &AppHandle,
    port: u16,
    samples: &[i16],
    language: &str,
) -> Result<String, String> {
    if samples.len() < 4000 {
        return Ok(String::new());
    }
    let _guard = ActiveRequestGuard::enter();
    let wav = encode_wav_16k_mono(samples);
    let (content_type, body) = build_whisper_multipart(&wav, language);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .post(format!("http://127.0.0.1:{port}/inference"))
        .header(reqwest::header::CONTENT_TYPE, content_type)
        .body(body)
        .send()
        .await
        .map_err(|e| format!("فشل الاتصال بـ whisper-server: {e}"))?;

    if !resp.status().is_success() {
        let code = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("خطأ من Whisper ({code}): {text}"));
    }

    let text = resp.text().await.unwrap_or_default();
    let _ = app;
    Ok(parse_whisper_response(&text))
}

pub fn build_groq_whisper_multipart(wav: &[u8], language: &str) -> (String, Vec<u8>) {
    let boundary = "----ZenithGroqWhisperBoundary7MA4YWxkTrZu0gW";
    let mut body = Vec::with_capacity(wav.len() + 512);

    let mut push_field = |name: &str, val: &str| {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{val}\r\n")
                .as_bytes(),
        );
    };

    let (lang, prompt) = whisper_lang_and_prompt(language);
    push_field("model", "whisper-large-v3-turbo");
    push_field("response_format", "json");
    push_field("temperature", "0");
    if let Some(l) = lang {
        push_field("language", l);
    }
    if let Some(p) = prompt {
        push_field("prompt", p);
    }

    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn groq_api_key(app: &AppHandle) -> Result<String, String> {
    crate::utils::get_setting_str(app, "zenith-translator-groq-api-key")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "مفتاح Groq API غير مضاف — أضفه من إعدادات المزود السحابي (Groq) في الأعلى".to_string()
        })
}

async fn transcribe_via_groq(
    app: &AppHandle,
    samples: &[i16],
    language: &str,
) -> Result<String, String> {
    if samples.len() < 4000 {
        return Ok(String::new());
    }
    let api_key = groq_api_key(app)?;
    let wav = encode_wav_16k_mono(samples);
    let (content_type, body) = build_groq_whisper_multipart(&wav, language);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .post("https://api.groq.com/openai/v1/audio/transcriptions")
        .header(reqwest::header::AUTHORIZATION, format!("Bearer {api_key}"))
        .header(reqwest::header::CONTENT_TYPE, content_type)
        .body(body)
        .send()
        .await
        .map_err(|e| format!("فشل الاتصال بـ Groq Whisper: {e}"))?;

    if !resp.status().is_success() {
        let code = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("خطأ من Groq Whisper ({code}): {text}"));
    }

    let text = resp.text().await.unwrap_or_default();
    Ok(parse_whisper_response(&text))
}

async fn transcribe_audio(
    app: &AppHandle,
    local_port: Option<u16>,
    samples: &[i16],
    language: &str,
) -> Result<String, String> {
    let text = match local_port {
        Some(port) => transcribe_wav(app, port, samples, language).await?,
        None => transcribe_via_groq(app, samples, language).await?,
    };
    if language == "ar-en" && has_non_ar_en_script(&text) {
        let retry = match local_port {
            Some(port) => transcribe_wav(app, port, samples, "ar-en-fallback").await?,
            None => transcribe_via_groq(app, samples, "ar-en-fallback").await?,
        };
        if !retry.trim().is_empty() {
            return Ok(retry);
        }
    }
    Ok(text)
}

fn spawn_wasapi_capture(
    app: AppHandle,
    target: String,
    samples: Arc<Mutex<Vec<i16>>>,
    stop_flag: Arc<AtomicBool>,
    started_at: Instant,
    init_tx: std::sync::mpsc::SyncSender<Result<(), String>>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        use windows::Win32::Media::Audio::{
            eCapture, eConsole, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
            MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
        };
        use windows::Win32::System::Com::{
            CoCreateInstance, CoTaskMemFree, CLSCTX_ALL,
        };

        const WAVE_FORMAT_PCM: u16 = 1;
        const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
        const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
        const IEEE_FLOAT_SUBFORMAT: windows::core::GUID =
            windows::core::GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

        let mut init_tx = Some(init_tx);

        let res: Result<(), String> = (|| unsafe {
            let _com = crate::utils::ComGuard::new_mta();

            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("تعذر تهيئة جهاز الصوت: {e:?}"))?;

            let device: IMMDevice = enumerator
                .GetDefaultAudioEndpoint(eCapture, eConsole)
                .map_err(|_| "لا يوجد ميكروفون افتراضي متصل".to_string())?;

            let audio_client: IAudioClient = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("تعذر فتح الميكروفون: {e:?}"))?;

            let format_ptr: *mut WAVEFORMATEX = audio_client
                .GetMixFormat()
                .map_err(|e| format!("GetMixFormat failed: {e:?}"))?;

            let channels = (*format_ptr).nChannels;
            let sample_rate = (*format_ptr).nSamplesPerSec;
            let bits = (*format_ptr).wBitsPerSample;
            let tag = (*format_ptr).wFormatTag;

            let is_float = if tag == WAVE_FORMAT_IEEE_FLOAT {
                true
            } else if tag == WAVE_FORMAT_EXTENSIBLE {
                let ext = format_ptr as *const WAVEFORMATEXTENSIBLE;
                let sub = std::ptr::addr_of!((*ext).SubFormat).read_unaligned();
                sub == IEEE_FLOAT_SUBFORMAT
            } else if tag == WAVE_FORMAT_PCM {
                false
            } else {
                bits == 32
            };

            audio_client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    0,
                    10_000_000,
                    0,
                    format_ptr,
                    Some(std::ptr::null()),
                )
                .map_err(|e| {
                    CoTaskMemFree(Some(format_ptr as *const _));
                    format!("تعذر تهيئة تسجيل الميكروفون: {e:?}")
                })?;

            CoTaskMemFree(Some(format_ptr as *const _));

            let capture_client: IAudioCaptureClient = audio_client
                .GetService()
                .map_err(|e| format!("GetService failed: {e:?}"))?;

            audio_client
                .Start()
                .map_err(|e| format!("Audio Start failed: {e:?}"))?;

            if let Some(tx) = init_tx.take() {
                let _ = tx.send(Ok(()));
            }

            let mut last_level_emit = Instant::now();
            let mut recent_for_level: Vec<i16> = Vec::with_capacity(2048);

            while !stop_flag.load(Ordering::Acquire) {
                if started_at.elapsed().as_millis() as u64 >= MAX_RECORDING_MS {
                    stop_flag.store(true, Ordering::Release);
                    let ah_timeout = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = voice_stop_recording(ah_timeout).await;
                    });
                    break;
                }

                let mut packet_len = capture_client.GetNextPacketSize().unwrap_or(0);
                while packet_len > 0 {
                    let mut data_ptr: *mut u8 = std::ptr::null_mut();
                    let mut num_frames: u32 = 0;
                    let mut flags: u32 = 0;

                    if capture_client
                        .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                        .is_err()
                    {
                        break;
                    }

                    let silent = (flags & 2) != 0;
                    let total_samples = num_frames as usize * channels.max(1) as usize;

                    let float_buf: Vec<f32> = if silent || data_ptr.is_null() {
                        vec![0.0f32; total_samples]
                    } else if is_float && bits == 32 {
                        std::slice::from_raw_parts(data_ptr as *const f32, total_samples).to_vec()
                    } else if !is_float && bits == 32 {
                        std::slice::from_raw_parts(data_ptr as *const i32, total_samples)
                            .iter()
                            .map(|&s| (s as f32) / 2_147_483_648.0)
                            .collect()
                    } else if bits == 24 {
                        std::slice::from_raw_parts(data_ptr, total_samples * 3)
                            .as_chunks::<3>()
                            .0
                            .iter()
                            .map(|b| {
                                let raw =
                                    (b[0] as i32) | ((b[1] as i32) << 8) | ((b[2] as i8 as i32) << 16);
                                (raw as f32) / 8_388_608.0
                            })
                            .collect()
                    } else if bits == 16 {
                        std::slice::from_raw_parts(data_ptr as *const i16, total_samples)
                            .iter()
                            .map(|&s| s as f32 / 32768.0)
                            .collect()
                    } else {
                        vec![0.0f32; total_samples]
                    };

                    let _ = capture_client.ReleaseBuffer(num_frames);

                    let resampled = resample_to_16k_mono(&float_buf, sample_rate, channels);
                    if !resampled.is_empty() {
                        recent_for_level.extend_from_slice(&resampled);
                        if recent_for_level.len() > 1600 {
                            let excess = recent_for_level.len() - 1600;
                            recent_for_level.drain(0..excess);
                        }
                        if let Ok(mut guard) = samples.lock() {
                            guard.extend_from_slice(&resampled);
                        }
                    }

                    packet_len = capture_client.GetNextPacketSize().unwrap_or(0);
                }

                if last_level_emit.elapsed() >= Duration::from_millis(80) {
                    let level = compute_rms_level(&recent_for_level);
                    let _ = app.emit(
                        "voice-level",
                        serde_json::json!({
                            "target": target,
                            "level": level,
                            "elapsed_ms": started_at.elapsed().as_millis() as u64,
                        }),
                    );
                    last_level_emit = Instant::now();
                }

                std::thread::sleep(Duration::from_millis(16));
            }

            let _ = audio_client.Stop();
            Ok(())
        })();

        if let Err(err) = res {
            stop_flag.store(true, Ordering::Release);
            if let Some(tx) = init_tx.take() {
                let _ = tx.send(Err(err));
            } else {
                VOICE_RECORDING_ACTIVE.store(false, Ordering::Release);
                emit_voice_state(
                    &app,
                    VoiceStatePayload {
                        status: "error".to_string(),
                        target,
                        partial_text: String::new(),
                        final_text: String::new(),
                        level: 0.0,
                        elapsed_ms: 0,
                        error: Some(err),
                    },
                );
            }
        }
    })
}

#[tauri::command]
pub async fn voice_start_recording(
    app: AppHandle,
    target: Option<String>,
) -> Result<(), String> {
    let tgt = target.unwrap_or_else(|| "dictate".to_string());
    {
        let guard = lock_recover(capture_mutex());
        if guard.is_some() {
            return Ok(());
        }
    }
    if VOICE_STARTING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(());
    }
    LAST_START_MS.store(monotonic_ms(), Ordering::Release);

    let clear_start_flags = || {
        VOICE_STARTING.store(false, Ordering::Release);
        HOLD_ACTIVE.store(false, Ordering::Release);
        HOLD_STOP_PENDING.store(false, Ordering::Release);
        LAST_START_MS.store(monotonic_ms(), Ordering::Release);
    };

    let engine = configured_voice_engine(&app);
    if engine != "groq" {
        emit_voice_state(
            &app,
            VoiceStatePayload {
                status: "starting".to_string(),
                target: tgt.clone(),
                partial_text: String::new(),
                final_text: String::new(),
                level: 0.0,
                elapsed_ms: 0,
                error: None,
            },
        );
    }

    let local_port = if engine == "groq" {
        if let Err(err) = groq_api_key(&app) {
            clear_start_flags();
            emit_voice_state(
                &app,
                VoiceStatePayload {
                    status: "error".to_string(),
                    target: tgt,
                    partial_text: String::new(),
                    final_text: String::new(),
                    level: 0.0,
                    elapsed_ms: 0,
                    error: Some(err.clone()),
                },
            );
            return Err(err);
        }
        None
    } else {
        match ensure_whisper_server_running(&app).await {
            Ok(p) => Some(p),
            Err(err) => {
                clear_start_flags();
                emit_voice_state(
                    &app,
                    VoiceStatePayload {
                        status: "error".to_string(),
                        target: tgt,
                        partial_text: String::new(),
                        final_text: String::new(),
                        level: 0.0,
                        elapsed_ms: 0,
                        error: Some(err.clone()),
                    },
                );
                return Err(err);
            }
        }
    };

    let samples = Arc::new(Mutex::new(Vec::<i16>::with_capacity(16_000 * 30)));
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stream_cancel = Arc::new(AtomicBool::new(false));
    let committed_idx = Arc::new(AtomicUsize::new(0));
    let has_pasted = Arc::new(AtomicBool::new(false));
    let chunk_lock = Arc::new(tokio::sync::Mutex::new(()));
    let started_at = Instant::now();
    let (init_tx, init_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);

    let handle = spawn_wasapi_capture(
        app.clone(),
        tgt.clone(),
        samples.clone(),
        stop_flag.clone(),
        started_at,
        init_tx,
    );

    let init_res = tokio::task::spawn_blocking(move || init_rx.recv())
        .await
        .map_err(|e| format!("Audio init task error: {e}"))
        .and_then(|r| r.map_err(|_| "Audio capture exited before initializing".to_string()))
        .and_then(|inner| inner);

    if let Err(err) = init_res {
        stop_flag.store(true, Ordering::Release);
        let _ = tokio::task::spawn_blocking(move || {
            let _ = handle.join();
        })
        .await;
        clear_start_flags();
        emit_voice_state(
            &app,
            VoiceStatePayload {
                status: "error".to_string(),
                target: tgt,
                partial_text: String::new(),
                final_text: String::new(),
                level: 0.0,
                elapsed_ms: 0,
                error: Some(err.clone()),
            },
        );
        return Err(err);
    }

    {
        let mut guard = lock_recover(capture_mutex());
        *guard = Some(CaptureSession {
            target: tgt.clone(),
            samples: samples.clone(),
            stop_flag: stop_flag.clone(),
            handle: Some(handle),
            started_at,
            stream_cancel: stream_cancel.clone(),
            committed_idx: committed_idx.clone(),
            has_pasted: has_pasted.clone(),
            chunk_lock: chunk_lock.clone(),
        });
    }
    VOICE_RECORDING_ACTIVE.store(true, Ordering::Release);
    VOICE_STARTING.store(false, Ordering::Release);
    LAST_START_MS.store(monotonic_ms(), Ordering::Release);

    if HOLD_STOP_PENDING.swap(false, Ordering::AcqRel) {
        let app_stop = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = voice_stop_recording(app_stop).await;
        });
        return Ok(());
    }

    emit_voice_state(
        &app,
        VoiceStatePayload {
            status: "recording".to_string(),
            target: tgt.clone(),
            partial_text: String::new(),
            final_text: String::new(),
            level: 0.0,
            elapsed_ms: 0,
            error: None,
        },
    );

    // Periodic live transcription + auto-paste loop while recording.
    // Skip auto-pasting in `hold` dictate mode or non-paste destinations so
    // SendInput never releases Win/Alt while held and non-paste targets save cleanly.
    let app_stream = app.clone();
    let lang = configured_language(&app);
    let dest = resolve_destination(&app, &tgt);
    let enable_live_stream =
        tgt == "ai-chat" || (dest == "paste" && !TRIGGER_HOLD_MODE.load(Ordering::Relaxed));
    if enable_live_stream {
        tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(STREAM_POLL_MS)).await;
            if stream_cancel.load(Ordering::Acquire) || stop_flag.load(Ordering::Acquire) {
                break;
            }

            let _chunk_guard = chunk_lock.lock().await;
            if stream_cancel.load(Ordering::Acquire) || stop_flag.load(Ordering::Acquire) {
                break;
            }

            let chunk = {
                let Ok(guard) = samples.lock() else {
                    break;
                };
                let start = committed_idx.load(Ordering::Acquire).min(guard.len());
                let slice = &guard[start..];
                if !should_flush_live_chunk(slice) {
                    // Trim long dead silence so memory/latency stays bounded
                    if slice.len() > 16_000 * 4 && compute_rms_level(slice) < 0.05 {
                        committed_idx.store(guard.len().saturating_sub(8_000), Ordering::Release);
                    }
                    continue;
                }
                let end = guard.len();
                committed_idx.store(end, Ordering::Release);
                slice.to_vec()
            };

            let slow_done = Arc::new(AtomicBool::new(false));
            let slow_done_bg = slow_done.clone();
            let cancel_bg = stream_cancel.clone();
            let app_bg = app_stream.clone();
            let tgt_bg = tgt.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(400)).await;
                if !slow_done_bg.load(Ordering::Acquire) && !cancel_bg.load(Ordering::Acquire) {
                    emit_voice_state(
                        &app_bg,
                        VoiceStatePayload {
                            status: "transcribing".to_string(),
                            target: tgt_bg,
                            partial_text: String::new(),
                            final_text: String::new(),
                            level: 0.0,
                            elapsed_ms: started_at.elapsed().as_millis() as u64,
                            error: None,
                        },
                    );
                }
            });

            let res = transcribe_audio(&app_stream, local_port, &chunk, &lang).await;
            slow_done.store(true, Ordering::Release);

            if !stream_cancel.load(Ordering::Acquire) {
                match res {
                    Ok(text) => {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            if dest == "paste" && tgt != "ai-chat" {
                                let prev_pasted = has_pasted.swap(true, Ordering::AcqRel);
                                let to_paste = format_chunk_for_paste(trimmed, prev_pasted);
                                let _ = tokio::task::spawn_blocking(move || {
                                    crate::translator::automation::replace_selection_in_place(
                                        &to_paste,
                                    );
                                })
                                .await;
                            } else if tgt == "ai-chat" {
                                emit_voice_state(
                                    &app_stream,
                                    VoiceStatePayload {
                                        status: "recording".to_string(),
                                        target: tgt.clone(),
                                        partial_text: String::new(),
                                        final_text: trimmed.to_string(),
                                        level: 0.0,
                                        elapsed_ms: started_at.elapsed().as_millis() as u64,
                                        error: None,
                                    },
                                );
                            }
                        }
                        if !stop_flag.load(Ordering::Acquire) {
                            emit_voice_state(
                                &app_stream,
                                VoiceStatePayload {
                                    status: "recording".to_string(),
                                    target: tgt.clone(),
                                    partial_text: String::new(),
                                    final_text: String::new(),
                                    level: 0.0,
                                    elapsed_ms: started_at.elapsed().as_millis() as u64,
                                    error: None,
                                },
                            );
                        }
                    }
                    Err(err) => {
                        emit_voice_state(
                            &app_stream,
                            VoiceStatePayload {
                                status: "error".to_string(),
                                target: tgt.clone(),
                                partial_text: String::new(),
                                final_text: String::new(),
                                level: 0.0,
                                elapsed_ms: started_at.elapsed().as_millis() as u64,
                                error: Some(err),
                            },
                        );
                    }
                }
            }
        }
        });
    }

    Ok(())
}

#[tauri::command]
pub async fn voice_stop_recording(app: AppHandle) -> Result<String, String> {
    VOICE_RECORDING_ACTIVE.store(false, Ordering::Release);
    let session = {
        let mut guard = lock_recover(capture_mutex());
        guard.take()
    };
    let Some(mut sess) = session else {
        return Ok(String::new());
    };

    sess.stream_cancel.store(true, Ordering::Release);
    sess.stop_flag.store(true, Ordering::Release);
    if let Some(h) = sess.handle.take() {
        let _ = tokio::task::spawn_blocking(move || {
            let _ = h.join();
        })
        .await;
    }

    // Wait for any in-flight live chunk before processing remaining tail
    let _chunk_guard = sess.chunk_lock.lock().await;
    let elapsed_ms = sess.started_at.elapsed().as_millis() as u64;
    let remaining = {
        let guard = sess.samples.lock().map(|g| g.clone()).unwrap_or_default();
        let start = sess.committed_idx.load(Ordering::Acquire).min(guard.len());
        guard[start..].to_vec()
    };

    let mut final_text = String::new();
    if remaining.len() >= 4_000 && compute_rms_level(&remaining) >= 0.05 {
        emit_voice_state(
            &app,
            VoiceStatePayload {
                status: "transcribing".to_string(),
                target: sess.target.clone(),
                partial_text: String::new(),
                final_text: String::new(),
                level: 0.0,
                elapsed_ms,
                error: None,
            },
        );

        let local_port = if configured_voice_engine(&app) == "groq" {
            None
        } else {
            match ensure_whisper_server_running(&app).await {
                Ok(p) => Some(p),
                Err(err) => {
                    emit_voice_state(
                        &app,
                        VoiceStatePayload {
                            status: "error".to_string(),
                            target: sess.target.clone(),
                            partial_text: String::new(),
                            final_text: String::new(),
                            level: 0.0,
                            elapsed_ms,
                            error: Some(err.clone()),
                        },
                    );
                    return Err(err);
                }
            }
        };
        let lang = configured_language(&app);
        final_text = match transcribe_audio(&app, local_port, &remaining, &lang).await {
            Ok(t) => t,
            Err(err) => {
                emit_voice_state(
                    &app,
                    VoiceStatePayload {
                        status: "error".to_string(),
                        target: sess.target.clone(),
                        partial_text: String::new(),
                        final_text: String::new(),
                        level: 0.0,
                        elapsed_ms,
                        error: Some(err.clone()),
                    },
                );
                return Err(err);
            }
        };

        let dest = resolve_destination(&app, &sess.target);
        let trimmed = final_text.trim();

        if !trimmed.is_empty() && dest != "ai-chat" {
            match dest.as_str() {
                "paste" => {
                    let prev_pasted = sess.has_pasted.swap(true, Ordering::AcqRel);
                    let text_to_paste = format_chunk_for_paste(trimmed, prev_pasted);
                    let _ = tokio::task::spawn_blocking(move || {
                        crate::translator::automation::replace_selection_in_place(&text_to_paste);
                    })
                    .await;
                }
                "shelf" => {
                    let clip_text = trimmed.to_string();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = crate::translator::automation::write_clipboard_unicode(&clip_text);
                    })
                    .await;
                }
                "note" => {
                    let title: String = trimmed.chars().take(48).collect();
                    let content = trimmed.to_string();
                    let _ = crate::tasks::add_note(&app, title, content, false);
                }
                "task" => {
                    let _ = crate::tasks::add_task(
                        &app,
                        trimmed.to_string(),
                        String::new(),
                        None,
                    );
                }
                _ => {}
            }
        }
    }

    let emitted_target = resolve_destination(&app, &sess.target);
    let had_output = sess.has_pasted.load(Ordering::Acquire) || !final_text.trim().is_empty();
    emit_voice_state(
        &app,
        VoiceStatePayload {
            status: if had_output {
                "done".to_string()
            } else {
                "idle".to_string()
            },
            target: emitted_target,
            partial_text: String::new(),
            final_text: final_text.clone(),
            level: 0.0,
            elapsed_ms,
            error: None,
        },
    );

    Ok(final_text)
}

#[tauri::command]
pub async fn voice_test_engine(app: AppHandle) -> Result<String, String> {
    let engine = configured_voice_engine(&app);
    let started = Instant::now();
    let lang = configured_language(&app);
    let sample_clip = vec![0i16; 16_000];
    if engine == "groq" {
        let _ = transcribe_via_groq(&app, &sample_clip, &lang).await?;
        let ms = started.elapsed().as_millis();
        Ok(format!("Groq Whisper (large-v3-turbo) ready — {ms} ms"))
    } else {
        let model_id = configured_model_id(&app);
        let port = ensure_whisper_server_running(&app).await?;
        let _ = transcribe_wav(&app, port, &sample_clip, &lang).await?;
        let ms = started.elapsed().as_millis();
        Ok(format!("Whisper ({model_id}) ready — {ms} ms"))
    }
}

#[tauri::command]
pub async fn voice_cancel_recording(app: AppHandle) -> Result<(), String> {
    VOICE_RECORDING_ACTIVE.store(false, Ordering::Release);
    let session = {
        let mut guard = lock_recover(capture_mutex());
        guard.take()
    };
    if let Some(mut sess) = session {
        sess.stream_cancel.store(true, Ordering::Release);
        sess.stop_flag.store(true, Ordering::Release);
        if let Some(h) = sess.handle.take() {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = h.join();
            })
            .await;
        }
        emit_voice_state(
            &app,
            VoiceStatePayload {
                status: "idle".to_string(),
                target: sess.target,
                partial_text: String::new(),
                final_text: String::new(),
                level: 0.0,
                elapsed_ms: 0,
                error: None,
            },
        );
    }
    Ok(())
}

#[tauri::command]
pub async fn voice_toggle_recording(
    app: AppHandle,
    target: Option<String>,
) -> Result<(), String> {
    let is_recording = capture_mutex()
        .lock()
        .map(|g| g.is_some())
        .unwrap_or(false);
    if is_recording {
        let _ = voice_stop_recording(app).await?;
        Ok(())
    } else {
        voice_start_recording(app, target).await
    }
}

fn read_hotkey_config(app: &AppHandle) -> VoiceHotkeyConfig {
    let enabled = crate::utils::get_setting_str(app, "zenith-voice-enabled")
        .map(|v| v != "false")
        .unwrap_or(true);
    let main_spec = crate::utils::get_setting_str(app, "zenith-voice-hotkey")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Win+Alt".to_string());
    let multi_enabled = crate::utils::get_setting_str(app, "zenith-voice-multi-hotkeys")
        .map(|v| v.trim() == "true")
        .unwrap_or(false);
    let read_opt = |key: &str| {
        crate::utils::get_setting_str(app, key)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let hold_mode = crate::utils::get_setting_str(app, "zenith-voice-trigger-mode")
        .map(|v| v.trim() == "hold")
        .unwrap_or(false);
    TRIGGER_HOLD_MODE.store(hold_mode, Ordering::Relaxed);
    VoiceHotkeyConfig {
        enabled,
        main_spec,
        multi_enabled,
        paste_spec: read_opt("zenith-voice-hotkey-paste"),
        shelf_spec: read_opt("zenith-voice-hotkey-shelf"),
        note_spec: read_opt("zenith-voice-hotkey-note"),
        task_spec: read_opt("zenith-voice-hotkey-task"),
    }
}

pub fn parse_modifier_chord(spec: &str) -> Option<u8> {
    let mut mask = 0u8;
    let mut count = 0u8;
    for raw in spec.split('+') {
        let part = raw.trim().to_ascii_lowercase();
        if part.is_empty() {
            continue;
        }
        let bit = match part.as_str() {
            "ctrl" | "control" => MOD_BIT_CTRL,
            "alt" => MOD_BIT_ALT,
            "shift" => MOD_BIT_SHIFT,
            "win" | "super" | "meta" => MOD_BIT_WIN,
            _ => return None,
        };
        if (mask & bit) == 0 {
            mask |= bit;
            count += 1;
        }
    }
    if count >= 2 {
        Some(mask)
    } else {
        None
    }
}

fn modifier_bit_for_vk(vk: u16) -> u8 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU,
        VK_RSHIFT, VK_RWIN, VK_SHIFT,
    };
    if vk == VK_CONTROL.0 || vk == VK_LCONTROL.0 || vk == VK_RCONTROL.0 {
        MOD_BIT_CTRL
    } else if vk == VK_MENU.0 || vk == VK_LMENU.0 || vk == VK_RMENU.0 {
        MOD_BIT_ALT
    } else if vk == VK_SHIFT.0 || vk == VK_LSHIFT.0 || vk == VK_RSHIFT.0 {
        MOD_BIT_SHIFT
    } else if vk == VK_LWIN.0 || vk == VK_RWIN.0 {
        MOD_BIT_WIN
    } else {
        0
    }
}

fn physical_modifier_mask() -> u8 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
        VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
    };
    let down = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| -> bool {
        (unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000) != 0
    };
    let mut m = 0u8;
    if down(VK_CONTROL) || down(VK_LCONTROL) || down(VK_RCONTROL) {
        m |= MOD_BIT_CTRL;
    }
    if down(VK_MENU) || down(VK_LMENU) || down(VK_RMENU) {
        m |= MOD_BIT_ALT;
    }
    if down(VK_SHIFT) || down(VK_LSHIFT) || down(VK_RSHIFT) {
        m |= MOD_BIT_SHIFT;
    }
    if down(VK_LWIN) || down(VK_RWIN) {
        m |= MOD_BIT_WIN;
    }
    m
}

pub fn wants_keyboard_hook() -> bool {
    HAS_ANY_CHORD.load(Ordering::Relaxed)
}

pub fn handle_low_level_key(vk: u16, is_down: bool, is_up: bool) -> bool {
    if !HAS_ANY_CHORD.load(Ordering::Relaxed) {
        return false;
    }
    let bit = modifier_bit_for_vk(vk);
    if bit == 0 {
        return false;
    }
    let chords: Vec<(u8, &'static str)> = modifier_chords_lock()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    if chords.is_empty() {
        return false;
    }
    let all_chord_bits = chords.iter().fold(0u8, |acc, (m, _)| acc | *m);
    if (bit & all_chord_bits) == 0 {
        return false;
    }

    let hold_mode = TRIGGER_HOLD_MODE.load(Ordering::Relaxed);
    let held_after = if is_down {
        if hold_mode && HOLD_ACTIVE.load(Ordering::Acquire) {
            HOLD_RELEASE_GEN.fetch_add(1, Ordering::AcqRel);
            HELD_MODS.fetch_or(bit, Ordering::Relaxed) | bit
        } else {
            let combined = physical_modifier_mask() | bit;
            HELD_MODS.store(combined, Ordering::Relaxed);
            combined
        }
    } else if is_up {
        HELD_MODS.fetch_and(!bit, Ordering::Relaxed) & !bit
    } else {
        return false;
    };

    if is_up {
        let active_mask = ACTIVE_CHORD_MASK.load(Ordering::Relaxed);
        if active_mask != 0 && (held_after & active_mask) != active_mask {
            CHORD_FIRED.store(false, Ordering::Relaxed);
            ACTIVE_CHORD_MASK.store(0, Ordering::Relaxed);
            if hold_mode && HOLD_ACTIVE.load(Ordering::Acquire) {
                let gen = HOLD_RELEASE_GEN.fetch_add(1, Ordering::AcqRel) + 1;
                if let Some(app) = VOICE_APP_HANDLE.get() {
                    let ah = app.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        if HOLD_RELEASE_GEN.load(Ordering::Acquire) == gen
                            && HOLD_ACTIVE.swap(false, Ordering::AcqRel)
                        {
                            if VOICE_STARTING.load(Ordering::Acquire) {
                                HOLD_STOP_PENDING.store(true, Ordering::Release);
                            } else {
                                let _ = voice_stop_recording(ah).await;
                            }
                        }
                    });
                }
            }
        }
        return false;
    }

    // Prefer the most specific chord (highest number of bits) matching held_after.
    let matched = chords
        .iter()
        .filter(|(m, _)| (held_after & *m) == *m)
        .max_by_key(|(m, _)| m.count_ones())
        .copied();

    if let Some((target_mask, target_name)) = matched {
        if hold_mode && HOLD_ACTIVE.load(Ordering::Acquire) {
            HOLD_RELEASE_GEN.fetch_add(1, Ordering::AcqRel);
            return (target_mask & MOD_BIT_WIN) != 0;
        }
        if !CHORD_FIRED.swap(true, Ordering::Relaxed) {
            ACTIVE_CHORD_MASK.store(target_mask, Ordering::Relaxed);
            if let Some(app) = VOICE_APP_HANDLE.get() {
                let ah = app.clone();
                if hold_mode {
                    HOLD_RELEASE_GEN.fetch_add(1, Ordering::AcqRel);
                    HOLD_ACTIVE.store(true, Ordering::Release);
                    HOLD_STOP_PENDING.store(false, Ordering::Release);
                    tauri::async_runtime::spawn(async move {
                        let _ = voice_start_recording(ah, Some(target_name.to_string())).await;
                    });
                } else {
                    let is_active = VOICE_STARTING.load(Ordering::Acquire)
                        || VOICE_RECORDING_ACTIVE.load(Ordering::Acquire);
                    if is_active
                        && monotonic_ms().saturating_sub(LAST_START_MS.load(Ordering::Acquire)) < 450
                    {
                        return (target_mask & MOD_BIT_WIN) != 0;
                    }
                    tauri::async_runtime::spawn(async move {
                        let _ = voice_toggle_recording(ah, Some(target_name.to_string())).await;
                    });
                }
            }
            return (target_mask & MOD_BIT_WIN) != 0;
        }
    }
    false
}

fn unregister_all_voice_hotkeys() {
    if let Ok(mut guard) = registered_hotkeys_lock().lock() {
        guard.clear();
    }
    for id in [
        HK_VOICE_DICTATE,
        HK_VOICE_PASTE,
        HK_VOICE_SHELF,
        HK_VOICE_NOTE,
        HK_VOICE_TASK,
    ] {
        unsafe {
            let _ = UnregisterHotKey(None, id);
        }
    }
}

fn apply_hotkey_registration(cfg: &VoiceHotkeyConfig) {
    unregister_all_voice_hotkeys();
    if let Ok(mut guard) = modifier_chords_lock().lock() {
        guard.clear();
    }
    HAS_ANY_CHORD.store(false, Ordering::Relaxed);
    ACTIVE_CHORD_MASK.store(0, Ordering::Relaxed);
    CHORD_FIRED.store(false, Ordering::Relaxed);
    if !cfg.enabled {
        return;
    }

    let mut entries: Vec<(i32, &'static str, &str)> =
        vec![(HK_VOICE_DICTATE, "dictate", cfg.main_spec.as_str())];
    if cfg.multi_enabled {
        if !cfg.paste_spec.is_empty() {
            entries.push((HK_VOICE_PASTE, "paste", cfg.paste_spec.as_str()));
        }
        if !cfg.shelf_spec.is_empty() {
            entries.push((HK_VOICE_SHELF, "shelf", cfg.shelf_spec.as_str()));
        }
        if !cfg.note_spec.is_empty() {
            entries.push((HK_VOICE_NOTE, "note", cfg.note_spec.as_str()));
        }
        if !cfg.task_spec.is_empty() {
            entries.push((HK_VOICE_TASK, "task", cfg.task_spec.as_str()));
        }
    }

    for (hk_id, target_name, spec) in entries {
        if let Some((mods, vk)) = crate::translator::hotkeys::parse_hotkey(spec) {
            unsafe {
                if RegisterHotKey(None, hk_id, HOT_KEY_MODIFIERS(mods), vk).is_ok() {
                    if let Ok(mut guard) = registered_hotkeys_lock().lock() {
                        guard.insert(hk_id, (mods, vk));
                    }
                }
            }
        } else if let Some(mask) = parse_modifier_chord(spec) {
            if let Ok(mut guard) = modifier_chords_lock().lock() {
                if !guard.iter().any(|(m, _)| *m == mask) {
                    guard.push((mask, target_name));
                    HAS_ANY_CHORD.store(true, Ordering::Relaxed);
                }
            }
        }
    }
}

pub fn sync_hotkey_from_settings(app: &AppHandle) {
    let cfg = read_hotkey_config(app);
    if let Ok(mut guard) = pending_hotkey_lock().lock() {
        *guard = Some(cfg);
    }
    let tid = HK_THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_APP_REBIND_VOICE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn init(app: AppHandle) {
    let _ = VOICE_APP_HANDLE.set(app.clone());
    let cfg = read_hotkey_config(&app);
    std::thread::spawn(move || unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let tid = GetCurrentThreadId();
        HK_THREAD_ID.store(tid, Ordering::SeqCst);
        apply_hotkey_registration(&cfg);

        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_HOTKEY {
                let hk_id = msg.wParam.0 as i32;
                let target = match hk_id {
                    HK_VOICE_DICTATE => Some("dictate"),
                    HK_VOICE_PASTE => Some("paste"),
                    HK_VOICE_SHELF => Some("shelf"),
                    HK_VOICE_NOTE => Some("note"),
                    HK_VOICE_TASK => Some("task"),
                    _ => None,
                };
                if let Some(tgt) = target {
                    let ah = app.clone();
                    if TRIGGER_HOLD_MODE.load(Ordering::Relaxed) {
                        if !HOLD_ACTIVE.swap(true, Ordering::AcqRel) {
                            HOLD_STOP_PENDING.store(false, Ordering::Release);
                            let hk_vk = registered_hotkeys_lock()
                                .lock()
                                .ok()
                                .and_then(|g| g.get(&hk_id).copied());
                            let ah_start = ah.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = voice_start_recording(ah_start, Some(tgt.to_string())).await;
                            });
                            if let Some((_mods, vk)) = hk_vk {
                                tauri::async_runtime::spawn(async move {
                                    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                                    loop {
                                        tokio::time::sleep(Duration::from_millis(25)).await;
                                        if !HOLD_ACTIVE.load(Ordering::Acquire) {
                                            break;
                                        }
                                        let vk_down =
                                            (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0;
                                        if !vk_down {
                                            if HOLD_ACTIVE.swap(false, Ordering::AcqRel) {
                                                if VOICE_STARTING.load(Ordering::Acquire) {
                                                    HOLD_STOP_PENDING.store(true, Ordering::Release);
                                                } else {
                                                    let _ = voice_stop_recording(ah).await;
                                                }
                                            }
                                            break;
                                        }
                                    }
                                });
                            }
                        }
                    } else {
                        tauri::async_runtime::spawn(async move {
                            let _ = voice_toggle_recording(ah, Some(tgt.to_string())).await;
                        });
                    }
                }
            } else if msg.message == WM_APP_REBIND_VOICE {
                if let Ok(mut guard) = pending_hotkey_lock().lock() {
                    if let Some(new_cfg) = guard.take() {
                        apply_hotkey_registration(&new_cfg);
                    }
                }
            }
        }

        unregister_all_voice_hotkeys();
        HK_THREAD_ID.store(0, Ordering::SeqCst);
    });
}

pub fn shutdown() {
    CANCEL_DOWNLOAD.store(true, Ordering::SeqCst);
    VOICE_RECORDING_ACTIVE.store(false, Ordering::Release);
    let session = capture_mutex().lock().ok().and_then(|mut g| g.take());
    if let Some(mut sess) = session {
        sess.stream_cancel.store(true, Ordering::Release);
        sess.stop_flag.store(true, Ordering::Release);
        if let Some(h) = sess.handle.take() {
            let _ = h.join();
        }
    }
    stop_whisper_server();
    let tid = HK_THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_groq_whisper_multipart, build_whisper_multipart, compute_rms_level,
        encode_wav_16k_mono, format_chunk_for_paste, has_non_ar_en_script, parse_modifier_chord,
        parse_whisper_response, resample_to_16k_mono, should_flush_live_chunk, MOD_BIT_ALT,
        MOD_BIT_WIN,
    };

    #[test]
    fn groq_multipart_handles_all_language_modes() {
        let (_ct, auto_body) = build_groq_whisper_multipart(b"RIFF", "auto");
        let auto_str = String::from_utf8_lossy(&auto_body);
        assert!(auto_str.contains("whisper-large-v3-turbo"));
        assert!(!auto_str.contains("name=\"language\""));
        assert!(!auto_str.contains("name=\"prompt\""));

        let (_ct, ar_body) = build_groq_whisper_multipart(b"RIFF", "ar");
        let ar_str = String::from_utf8_lossy(&ar_body);
        assert!(ar_str.contains("name=\"language\"\r\n\r\nar"));
        assert!(ar_str.contains("name=\"prompt\""));

        let (_ct, en_body) = build_groq_whisper_multipart(b"RIFF", "en");
        let en_str = String::from_utf8_lossy(&en_body);
        assert!(en_str.contains("name=\"language\"\r\n\r\nen"));
        assert!(en_str.contains("name=\"prompt\""));

        let (_ct, mix_body) = build_groq_whisper_multipart(b"RIFF", "ar-en");
        let mix_str = String::from_utf8_lossy(&mix_body);
        assert!(!mix_str.contains("name=\"language\""));
        assert!(mix_str.contains("name=\"prompt\""));
        assert!(mix_str.contains("Only Arabic and English"));
    }

    #[test]
    fn detects_non_arabic_english_scripts() {
        assert!(!has_non_ar_en_script("مرحبا بك في API الجديد 2026!"));
        assert!(!has_non_ar_en_script("Hello world, build 1.4.5"));
        assert!(has_non_ar_en_script("مرحبا привет"));
        assert!(has_non_ar_en_script("你好 world"));
        assert!(has_non_ar_en_script("안녕하세요"));
        assert!(has_non_ar_en_script("नमस्ते"));
    }

    #[test]
    fn live_chunking_and_paste_formatting() {
        // Pure silence never flushes
        assert!(!should_flush_live_chunk(&vec![0i16; 16_000]));
        // Speech followed by 0.6s silence tail flushes
        let mut speech_then_pause = vec![4000i16; 12_000];
        speech_then_pause.extend(vec![0i16; 9_600]);
        assert!(should_flush_live_chunk(&speech_then_pause));
        // Continuous speech >= 3.5s flushes periodically
        assert!(should_flush_live_chunk(&vec![4000i16; 56_000]));

        assert_eq!(format_chunk_for_paste(" hello ", false), "hello");
        assert_eq!(format_chunk_for_paste("world", true), " world");
        assert_eq!(format_chunk_for_paste("   ", true), "");
    }

    #[test]
    fn modifier_chord_parses_win_alt_only() {
        assert_eq!(parse_modifier_chord("Win+Alt"), Some(MOD_BIT_WIN | MOD_BIT_ALT));
        assert_eq!(parse_modifier_chord("alt + win"), Some(MOD_BIT_WIN | MOD_BIT_ALT));
        assert_eq!(parse_modifier_chord("Alt+Shift+V"), None);
        assert_eq!(parse_modifier_chord("Win"), None);
    }

    #[test]
    fn wav_header_is_valid_16k_mono_pcm() {
        let samples = vec![0i16, 1000, -1000, i16::MAX];
        let wav = encode_wav_16k_mono(&samples);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
        assert_eq!(wav.len(), 44 + samples.len() * 2);
    }

    #[test]
    fn resamples_stereo_48k_to_mono_16k() {
        // 48000 Hz stereo for 0.1s = 4800 frames = 9600 samples
        let input = vec![0.5f32; 4800 * 2];
        let out = resample_to_16k_mono(&input, 48_000, 2);
        assert_eq!(out.len(), 1600);
        assert!((out[0] - 16384).abs() <= 2);
    }

    #[test]
    fn rms_level_is_bounded() {
        assert_eq!(compute_rms_level(&[]), 0.0);
        assert_eq!(compute_rms_level(&[0, 0, 0]), 0.0);
        let loud = compute_rms_level(&[i16::MAX; 100]);
        assert!((loud - 1.0).abs() < 1e-4);
    }

    #[test]
    fn multipart_and_response_parser_work() {
        let (ct, body) = build_whisper_multipart(b"RIFFdata", "ar");
        assert!(ct.starts_with("multipart/form-data; boundary="));
        let body_str = String::from_utf8_lossy(&body);
        assert!(body_str.contains("name=\"language\"\r\n\r\nar"));
        assert!(body_str.contains("filename=\"audio.wav\""));

        let parsed = parse_whisper_response(r#"{"text": " مرحبا [BLANK_AUDIO] world  "}"#);
        assert_eq!(parsed, "مرحبا world");
    }
}
