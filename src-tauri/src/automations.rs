use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

use crate::translator::config::TranslatorConfig;
use crate::translator::engine::{run_chat_completion, ChatTurnMessage};

const MAX_RUNS: usize = 50;

static STORE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static WORKER_STARTED: AtomicBool = AtomicBool::new(false);
static CALLBACK_RUNNING: AtomicBool = AtomicBool::new(false);
static LOCAL_N8N_PROC: OnceLock<Mutex<Option<std::process::Child>>> = OnceLock::new();

fn store_mutex() -> &'static Mutex<()> {
    STORE_LOCK.get_or_init(|| Mutex::new(()))
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn next_id(prefix: &str) -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{}_{n}", now_ms())
}

fn generate_random_hex(seed: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(seed.as_bytes());
    hasher.update(now_ms().to_le_bytes());
    let pid = std::process::id();
    hasher.update(pid.to_le_bytes());
    let digest = hasher.finalize();
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn generate_pairing_code() -> String {
    let hex = generate_random_hex("pair");
    let chars: String = hex.chars().take(6).collect::<String>().to_uppercase();
    format!("ZN-{chars}")
}

fn http_client(timeout_secs: u64) -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("Zenith/1.5")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct N8nConnectionConfig {
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub default_webhook_url: String,
    #[serde(default)]
    pub webhook_auth_header: String,
    #[serde(default)]
    pub webhook_auth_value: String,
    #[serde(default = "default_true")]
    pub callback_enabled: bool,
    #[serde(default = "default_callback_port")]
    pub callback_port: u16,
    #[serde(default)]
    pub callback_secret: String,
}

fn default_true() -> bool {
    true
}

fn default_callback_port() -> u16 {
    18456
}

impl Default for N8nConnectionConfig {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:5678".to_string(),
            api_key: String::new(),
            default_webhook_url: String::new(),
            webhook_auth_header: String::new(),
            webhook_auth_value: String::new(),
            callback_enabled: true,
            callback_port: 18456,
            callback_secret: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramConfig {
    #[serde(default)]
    pub enabled: bool,
    /// "relay" | "custom"
    #[serde(default = "default_tg_mode")]
    pub mode: String,
    #[serde(default)]
    pub relay_url: String,
    #[serde(default)]
    pub relay_bot_username: String,
    #[serde(default)]
    pub bot_token: String,
    #[serde(default = "default_inherit")]
    pub ai_provider: String,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default = "default_true")]
    pub send_approvals: bool,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub device_secret: String,
    #[serde(default)]
    pub linked_chat_id: Option<i64>,
    #[serde(default)]
    pub linked_username: Option<String>,
    #[serde(default)]
    pub pairing_code: Option<String>,
    #[serde(default)]
    pub pairing_expires_at: Option<i64>,
    #[serde(default)]
    pub last_update_id: i64,
}

fn default_tg_mode() -> String {
    "custom".to_string()
}

fn default_inherit() -> String {
    "inherit".to_string()
}

impl Default for TelegramConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "custom".to_string(),
            relay_url: String::new(),
            relay_bot_username: String::new(),
            bot_token: String::new(),
            ai_provider: "inherit".to_string(),
            system_prompt: String::new(),
            send_approvals: true,
            device_id: String::new(),
            device_secret: String::new(),
            linked_chat_id: None,
            linked_username: None,
            pairing_code: None,
            pairing_expires_at: None,
            last_update_id: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationSchedule {
    /// "manual" | "interval" | "daily" | "weekly" | "once"
    #[serde(default = "default_manual")]
    pub kind: String,
    #[serde(default = "default_interval")]
    pub interval_minutes: u32,
    #[serde(default = "default_time_hhmm")]
    pub time_hhmm: String,
    #[serde(default)]
    pub weekdays: Vec<u8>,
    #[serde(default)]
    pub once_date: Option<String>,
}

fn default_manual() -> String {
    "manual".to_string()
}
fn default_interval() -> u32 {
    60
}
fn default_time_hhmm() -> String {
    "09:00".to_string()
}

impl Default for AutomationSchedule {
    fn default() -> Self {
        Self {
            kind: "manual".to_string(),
            interval_minutes: 60,
            time_hhmm: "09:00".to_string(),
            weekdays: vec![1, 2, 3, 4, 5],
            once_date: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationTask {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub prompt: String,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default = "default_inherit")]
    pub ai_provider: String,
    /// "text" | "email_json" | "json"
    #[serde(default = "default_text_fmt")]
    pub output_format: String,
    #[serde(default)]
    pub webhook_url: String,
    #[serde(default = "default_post")]
    pub webhook_method: String,
    #[serde(default)]
    pub default_recipient: String,
    #[serde(default)]
    pub extra_payload_json: String,
    #[serde(default)]
    pub schedule: AutomationSchedule,
    /// "auto" | "approve"
    #[serde(default = "default_approve")]
    pub approval_mode: String,
    #[serde(default = "default_true")]
    pub notify_in_notch: bool,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub last_run_at: Option<i64>,
    #[serde(default)]
    pub last_run_status: Option<String>,
    #[serde(default)]
    pub last_run_summary: Option<String>,
    #[serde(default)]
    pub last_fired_minute_key: Option<String>,
}

fn default_text_fmt() -> String {
    "text".to_string()
}
fn default_post() -> String {
    "POST".to_string()
}
fn default_approve() -> String {
    "approve".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationRun {
    pub id: String,
    pub task_id: String,
    pub task_name: String,
    /// "schedule" | "manual" | "ai_chat" | "telegram" | "n8n_callback"
    pub trigger: String,
    /// "running" | "pending_approval" | "success" | "error" | "rejected"
    pub status: String,
    pub created_at: i64,
    #[serde(default)]
    pub finished_at: Option<i64>,
    #[serde(default)]
    pub ai_output: String,
    #[serde(default)]
    pub email_to: Option<String>,
    #[serde(default)]
    pub email_subject: Option<String>,
    #[serde(default)]
    pub email_body: Option<String>,
    #[serde(default)]
    pub webhook_url: Option<String>,
    #[serde(default)]
    pub webhook_status: Option<u16>,
    #[serde(default)]
    pub webhook_response: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AutomationsStore {
    #[serde(default)]
    pub n8n: N8nConnectionConfig,
    #[serde(default)]
    pub telegram: TelegramConfig,
    #[serde(default)]
    pub tasks: Vec<AutomationTask>,
    #[serde(default)]
    pub runs: Vec<AutomationRun>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationsSnapshot {
    pub n8n: N8nConnectionConfig,
    pub telegram: TelegramConfig,
    pub tasks: Vec<AutomationTask>,
    pub runs: Vec<AutomationRun>,
    pub callback_running: bool,
    pub callback_url: String,
    pub telegram_connected: bool,
    pub telegram_last_error: Option<String>,
    pub pending_approvals_count: usize,
    pub local_n8n_running: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutomationNotchAlert {
    pub run_id: String,
    pub task_name: String,
    pub status: String,
    pub summary: String,
    pub requires_approval: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalWallTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    /// 0 = Sunday .. 6 = Saturday (matches Win32 SYSTEMTIME::wDayOfWeek)
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
}

impl LocalWallTime {
    pub fn now() -> Self {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        let st = unsafe { GetLocalTime() };
        Self {
            year: st.wYear,
            month: st.wMonth,
            day: st.wDay,
            weekday: st.wDayOfWeek as u8,
            hour: st.wHour as u8,
            minute: st.wMinute as u8,
        }
    }

    pub fn minute_key(&self) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute
        )
    }

    pub fn date_key(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

fn parse_hhmm(s: &str) -> Option<(u8, u8)> {
    let mut parts = s.trim().split(':');
    let h = parts.next()?.parse::<u8>().ok()?;
    let m = parts.next()?.parse::<u8>().ok()?;
    if h < 24 && m < 60 {
        Some((h, m))
    } else {
        None
    }
}

pub fn is_task_due(task: &AutomationTask, now: LocalWallTime, now_ms_val: i64) -> bool {
    if !task.enabled {
        return false;
    }
    let mkey = now.minute_key();
    if task.last_fired_minute_key.as_deref() == Some(mkey.as_str()) {
        return false;
    }
    match task.schedule.kind.as_str() {
        "manual" => false,
        "interval" => {
            let mins = task.schedule.interval_minutes.max(1) as i64;
            match task.last_run_at {
                None => true,
                Some(last) => now_ms_val.saturating_sub(last) >= mins * 60_000,
            }
        }
        "daily" => {
            if let Some((h, m)) = parse_hhmm(&task.schedule.time_hhmm) {
                now.hour == h && now.minute == m
            } else {
                false
            }
        }
        "weekly" => {
            if !task.schedule.weekdays.contains(&now.weekday) {
                return false;
            }
            if let Some((h, m)) = parse_hhmm(&task.schedule.time_hhmm) {
                now.hour == h && now.minute == m
            } else {
                false
            }
        }
        "once" => {
            let Some(ref target_date) = task.schedule.once_date else {
                return false;
            };
            if target_date.trim() != now.date_key() {
                return false;
            }
            if let Some((h, m)) = parse_hhmm(&task.schedule.time_hhmm) {
                now.hour == h && now.minute == m
            } else {
                false
            }
        }
        _ => false,
    }
}

pub fn extract_email_fields(
    raw: &str,
    default_recipient: &str,
) -> (Option<String>, Option<String>, Option<String>) {
    let trimmed = raw.trim();
    let candidate = if trimmed.starts_with("```") {
        trimmed
            .lines()
            .skip(1)
            .take_while(|l| !l.trim_start().starts_with("```"))
            .collect::<Vec<_>>()
            .join("\n")
    } else if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if end > start {
            trimmed[start..=end].to_string()
        } else {
            trimmed.to_string()
        }
    } else {
        trimmed.to_string()
    };

    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&candidate) {
        let to = val
            .get("to")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let d = default_recipient.trim();
                if d.is_empty() { None } else { Some(d.to_string()) }
            });
        let subject = val
            .get("subject")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let body = val
            .get("body")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if subject.is_some() || body.is_some() {
            return (to, subject, body);
        }
    }

    let to = {
        let d = default_recipient.trim();
        if d.is_empty() { None } else { Some(d.to_string()) }
    };
    (to, None, Some(trimmed.to_string()))
}

pub fn build_n8n_starter_template(callback_url: &str, callback_secret: &str) -> String {
    let tpl = serde_json::json!({
        "name": "Zenith AI -> Email & Callback Starter",
        "nodes": [
            {
                "parameters": {
                    "httpMethod": "POST",
                    "path": "zenith-automation",
                    "responseMode": "onReceived",
                    "options": {}
                },
                "id": "zenith-webhook-trigger",
                "name": "Zenith Webhook",
                "type": "n8n-nodes-base.webhook",
                "typeVersion": 2,
                "position": [240, 300]
            },
            {
                "parameters": {
                    "fromEmail": "me@example.com",
                    "toEmail": "={{ $json.body.email.to }}",
                    "subject": "={{ $json.body.email.subject || $json.body.task_name }}",
                    "text": "={{ $json.body.email.body || $json.body.ai_output }}"
                },
                "id": "zenith-send-email",
                "name": "Send Email (Configure SMTP/Gmail)",
                "type": "n8n-nodes-base.emailSend",
                "typeVersion": 2.1,
                "position": [500, 300]
            },
            {
                "parameters": {
                    "method": "POST",
                    "url": callback_url,
                    "sendHeaders": true,
                    "headerParameters": {
                        "parameters": [
                            {
                                "name": "X-Zenith-Token",
                                "value": callback_secret
                            }
                        ]
                    },
                    "sendBody": true,
                    "specifyBody": "json",
                    "jsonBody": "={{ { \"title\": \"n8n Completed\", \"message\": \"Workflow finished for \" + ($('Zenith Webhook').item.json.body.task_name || 'task'), \"status\": \"success\" } }}"
                },
                "id": "zenith-callback",
                "name": "Notify Zenith Notch",
                "type": "n8n-nodes-base.httpRequest",
                "typeVersion": 4.2,
                "position": [760, 300]
            }
        ],
        "connections": {
            "Zenith Webhook": {
                "main": [[{ "node": "Send Email (Configure SMTP/Gmail)", "type": "main", "index": 0 }]]
            },
            "Send Email (Configure SMTP/Gmail)": {
                "main": [[{ "node": "Notify Zenith Notch", "type": "main", "index": 0 }]]
            }
        },
        "active": false
    });
    serde_json::to_string_pretty(&tpl).unwrap_or_else(|_| "{}".to_string())
}

fn store_path(app: &AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("zenith"));
    dir.join("automations.json")
}

pub fn load_store(app: &AppHandle) -> AutomationsStore {
    let _g = store_mutex().lock().unwrap_or_else(|e| e.into_inner());
    let path = store_path(app);
    let mut store: AutomationsStore = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    let mut changed = false;
    if store.n8n.callback_secret.trim().is_empty() {
        store.n8n.callback_secret = generate_random_hex("cb");
        changed = true;
    }
    if store.telegram.device_id.trim().is_empty() {
        store.telegram.device_id = format!("dev_{}", generate_random_hex("dev"));
        changed = true;
    }
    if store.telegram.device_secret.trim().is_empty() {
        store.telegram.device_secret = generate_random_hex("sec");
        changed = true;
    }
    if changed {
        let _ = write_store_unlocked(&path, &store);
    }
    store
}

fn write_store_unlocked(path: &PathBuf, store: &AutomationsStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Cannot create config dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| format!("Failed to serialize automations store: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to write automations store: {e}"))
}

pub fn mutate_store<R>(
    app: &AppHandle,
    f: impl FnOnce(&mut AutomationsStore) -> R,
) -> Result<(R, AutomationsStore), String> {
    let _g = store_mutex().lock().unwrap_or_else(|e| e.into_inner());
    let path = store_path(app);
    let mut store: AutomationsStore = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if store.n8n.callback_secret.trim().is_empty() {
        store.n8n.callback_secret = generate_random_hex("cb");
    }
    if store.telegram.device_id.trim().is_empty() {
        store.telegram.device_id = format!("dev_{}", generate_random_hex("dev"));
    }
    if store.telegram.device_secret.trim().is_empty() {
        store.telegram.device_secret = generate_random_hex("sec");
    }
    let res = f(&mut store);
    if store.runs.len() > MAX_RUNS {
        store.runs.truncate(MAX_RUNS);
    }
    write_store_unlocked(&path, &store)?;
    Ok((res, store))
}

pub fn build_snapshot(store: &AutomationsStore) -> AutomationsSnapshot {
    let callback_url = format!(
        "http://127.0.0.1:{}/webhook/zenith",
        store.n8n.callback_port
    );
    let pending_approvals_count = store
        .runs
        .iter()
        .filter(|r| r.status == "pending_approval")
        .count();
    let (telegram_connected, telegram_last_error) = crate::telegram_bot::status_snapshot();
    AutomationsSnapshot {
        n8n: store.n8n.clone(),
        telegram: store.telegram.clone(),
        tasks: store.tasks.clone(),
        runs: store.runs.clone(),
        callback_running: CALLBACK_RUNNING.load(Ordering::Relaxed),
        callback_url,
        telegram_connected,
        telegram_last_error,
        pending_approvals_count,
        local_n8n_running: is_local_n8n_running(),
    }
}

pub fn is_local_n8n_running() -> bool {
    let lock = LOCAL_N8N_PROC.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if let Some(child) = guard.as_mut() {
            if child.try_wait().ok().flatten().is_none() {
                return true;
            }
            *guard = None;
        }
    }
    if let Ok(addr) = "127.0.0.1:5678".parse() {
        return std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(80)).is_ok();
    }
    false
}

pub fn shutdown_local_n8n() {
    use std::os::windows::process::CommandExt;
    let lock = LOCAL_N8N_PROC.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if let Some(mut child) = guard.take() {
            let pid = child.id();
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .creation_flags(crate::utils::CREATE_NO_WINDOW)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            let _ = child.kill();
        }
    }
}

pub fn emit_snapshot(app: &AppHandle, store: &AutomationsStore) {
    let snap = build_snapshot(store);
    let _ = app.emit("automations-updated", snap);
}

fn emit_notch_alert(app: &AppHandle, run: &AutomationRun) {
    let summary = run
        .email_subject
        .as_deref()
        .or_else(|| {
            let s = run.ai_output.trim();
            if s.is_empty() { None } else { Some(s) }
        })
        .or(run.error.as_deref())
        .unwrap_or("Automation completed")
        .chars()
        .take(160)
        .collect::<String>();
    let _ = app.emit(
        "automation-notch-alert",
        AutomationNotchAlert {
            run_id: run.id.clone(),
            task_name: run.task_name.clone(),
            status: run.status.clone(),
            summary,
            requires_approval: run.status == "pending_approval",
        },
    );
}

async fn dispatch_webhook(
    n8n: &N8nConnectionConfig,
    url: &str,
    method: &str,
    payload: serde_json::Value,
) -> Result<(u16, String), String> {
    let target = url.trim();
    if target.is_empty() {
        return Err("Webhook URL is empty".to_string());
    }
    let client = http_client(30)?;
    let mut req = match method.trim().to_uppercase().as_str() {
        "GET" => client.get(target),
        "PUT" => client.put(target).json(&payload),
        _ => client.post(target).json(&payload),
    };
    if !n8n.webhook_auth_header.trim().is_empty() && !n8n.webhook_auth_value.trim().is_empty() {
        req = req.header(n8n.webhook_auth_header.trim(), n8n.webhook_auth_value.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Webhook request failed: {e}"))?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    let clipped: String = body.chars().take(600).collect();
    if status >= 400 {
        Err(format!("HTTP {status}: {clipped}"))
    } else {
        Ok((status, clipped))
    }
}

pub async fn execute_task(app: AppHandle, task_id: String, trigger: String) -> Result<AutomationRun, String> {
    let store = load_store(&app);
    let task = store
        .tasks
        .iter()
        .find(|t| t.id == task_id)
        .cloned()
        .ok_or_else(|| "Automation task not found".to_string())?;

    let run_id = next_id("run");
    let created_at = now_ms();
    let effective_webhook = if !task.webhook_url.trim().is_empty() {
        task.webhook_url.trim().to_string()
    } else {
        store.n8n.default_webhook_url.trim().to_string()
    };

    let initial_run = AutomationRun {
        id: run_id.clone(),
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        trigger: trigger.clone(),
        status: "running".to_string(),
        created_at,
        finished_at: None,
        ai_output: String::new(),
        email_to: None,
        email_subject: None,
        email_body: None,
        webhook_url: if effective_webhook.is_empty() {
            None
        } else {
            Some(effective_webhook.clone())
        },
        webhook_status: None,
        webhook_response: None,
        error: None,
    };

    if let Ok((_, s)) = mutate_store(&app, |s| {
        s.runs.insert(0, initial_run.clone());
    }) {
        emit_snapshot(&app, &s);
    }

    let base_cfg = TranslatorConfig::from_app(&app);
    let provider_override = if task.ai_provider == "inherit" || task.ai_provider.trim().is_empty() {
        None
    } else {
        Some(task.ai_provider.as_str())
    };

    let mut sys_prompt = if !task.system_prompt.trim().is_empty() {
        task.system_prompt.trim().to_string()
    } else {
        "You are Zenith's background AI automation assistant. Be concise, accurate, and follow the requested output format strictly.".to_string()
    };
    if task.output_format == "email_json" {
        sys_prompt.push_str(
            "\nReturn ONLY valid JSON with keys: \"to\" (string), \"subject\" (string), \"body\" (string). Do not wrap in markdown.",
        );
    }

    let turns = vec![ChatTurnMessage {
        role: "user".to_string(),
        text: task.prompt.clone(),
        images: Vec::new(),
    }];

    let ai_res = run_chat_completion(&app, &base_cfg, provider_override, &sys_prompt, &turns, 1536).await;

    let mut final_run = initial_run;
    match ai_res {
        Err(err) => {
            final_run.status = "error".to_string();
            final_run.finished_at = Some(now_ms());
            final_run.error = Some(err.clone());
        }
        Ok((ai_text, _provider_used)) => {
            final_run.ai_output = ai_text.clone();
            if task.output_format == "email_json" {
                let (to, subject, body) = extract_email_fields(&ai_text, &task.default_recipient);
                final_run.email_to = to;
                final_run.email_subject = subject;
                final_run.email_body = body;
            }

            if task.approval_mode == "approve" {
                final_run.status = "pending_approval".to_string();
            } else if !effective_webhook.is_empty() {
                let payload = build_webhook_payload(&task, &final_run);
                match dispatch_webhook(&store.n8n, &effective_webhook, &task.webhook_method, payload).await {
                    Ok((code, body)) => {
                        final_run.status = "success".to_string();
                        final_run.webhook_status = Some(code);
                        final_run.webhook_response = Some(body);
                    }
                    Err(err) => {
                        final_run.status = "error".to_string();
                        final_run.error = Some(err);
                    }
                }
                final_run.finished_at = Some(now_ms());
            } else {
                final_run.status = "success".to_string();
                final_run.finished_at = Some(now_ms());
            }
        }
    }

    let summary_text = final_run
        .email_subject
        .clone()
        .or_else(|| final_run.error.clone())
        .unwrap_or_else(|| final_run.ai_output.chars().take(100).collect());

    let (_, updated_store) = mutate_store(&app, |s| {
        if let Some(r) = s.runs.iter_mut().find(|r| r.id == run_id) {
            *r = final_run.clone();
        }
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == task.id) {
            t.last_run_at = Some(created_at);
            t.last_run_status = Some(final_run.status.clone());
            t.last_run_summary = Some(summary_text);
        }
    })?;

    emit_snapshot(&app, &updated_store);
    if task.notify_in_notch || final_run.status == "pending_approval" {
        emit_notch_alert(&app, &final_run);
    }

    if final_run.status == "pending_approval" && updated_store.telegram.send_approvals {
        let app_tg = app.clone();
        let run_tg = final_run.clone();
        tauri::async_runtime::spawn(async move {
            crate::telegram_bot::send_approval_to_telegram(&app_tg, &run_tg).await;
        });
    }

    Ok(final_run)
}

fn build_webhook_payload(task: &AutomationTask, run: &AutomationRun) -> serde_json::Value {
    let extra = serde_json::from_str::<serde_json::Value>(&task.extra_payload_json)
        .unwrap_or_else(|_| serde_json::json!({}));
    serde_json::json!({
        "source": "zenith",
        "task_id": task.id,
        "task_name": task.name,
        "run_id": run.id,
        "trigger": run.trigger,
        "ai_output": run.ai_output,
        "email": {
            "to": run.email_to,
            "subject": run.email_subject,
            "body": run.email_body,
        },
        "extra": extra
    })
}

pub async fn approve_run_internal(
    app: AppHandle,
    run_id: String,
    edited_to: Option<String>,
    edited_subject: Option<String>,
    edited_body: Option<String>,
) -> Result<AutomationRun, String> {
    let store = load_store(&app);
    let mut run = store
        .runs
        .iter()
        .find(|r| r.id == run_id)
        .cloned()
        .ok_or_else(|| "Run not found".to_string())?;
    if run.status != "pending_approval" {
        return Err("Run is not pending approval".to_string());
    }
    if let Some(v) = edited_to {
        run.email_to = Some(v);
    }
    if let Some(v) = edited_subject {
        run.email_subject = Some(v);
    }
    if let Some(v) = edited_body {
        run.email_body = Some(v.clone());
        if run.ai_output.is_empty() {
            run.ai_output = v;
        }
    }

    let task = store.tasks.iter().find(|t| t.id == run.task_id).cloned();
    let webhook_url = run
        .webhook_url
        .clone()
        .or_else(|| {
            let d = store.n8n.default_webhook_url.trim();
            if d.is_empty() { None } else { Some(d.to_string()) }
        })
        .unwrap_or_default();

    if !webhook_url.is_empty() {
        let dummy_task = task.unwrap_or_else(|| AutomationTask {
            id: run.task_id.clone(),
            name: run.task_name.clone(),
            description: String::new(),
            enabled: true,
            prompt: String::new(),
            system_prompt: String::new(),
            ai_provider: "inherit".to_string(),
            output_format: "email_json".to_string(),
            webhook_url: webhook_url.clone(),
            webhook_method: "POST".to_string(),
            default_recipient: String::new(),
            extra_payload_json: String::new(),
            schedule: AutomationSchedule::default(),
            approval_mode: "approve".to_string(),
            notify_in_notch: true,
            created_at: run.created_at,
            updated_at: run.created_at,
            last_run_at: None,
            last_run_status: None,
            last_run_summary: None,
            last_fired_minute_key: None,
        });
        let payload = build_webhook_payload(&dummy_task, &run);
        match dispatch_webhook(&store.n8n, &webhook_url, &dummy_task.webhook_method, payload).await {
            Ok((code, body)) => {
                run.status = "success".to_string();
                run.webhook_status = Some(code);
                run.webhook_response = Some(body);
            }
            Err(err) => {
                run.status = "error".to_string();
                run.error = Some(err);
            }
        }
    } else {
        run.status = "success".to_string();
    }
    run.finished_at = Some(now_ms());

    let (_, updated_store) = mutate_store(&app, |s| {
        if let Some(r) = s.runs.iter_mut().find(|r| r.id == run_id) {
            *r = run.clone();
        }
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == run.task_id) {
            t.last_run_status = Some(run.status.clone());
        }
    })?;
    emit_snapshot(&app, &updated_store);
    Ok(run)
}

pub fn reject_run_internal(app: &AppHandle, run_id: &str) -> Result<AutomationRun, String> {
    let (res, updated_store) = mutate_store(app, |s| {
        let Some(r) = s.runs.iter_mut().find(|r| r.id == run_id) else {
            return Err("Run not found".to_string());
        };
        r.status = "rejected".to_string();
        r.finished_at = Some(now_ms());
        let cloned = r.clone();
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == cloned.task_id) {
            t.last_run_status = Some("rejected".to_string());
        }
        Ok(cloned)
    })?;
    let run = res?;
    emit_snapshot(app, &updated_store);
    Ok(run)
}

pub fn start_automations_worker(app: AppHandle) {
    if WORKER_STARTED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    // 1. Scheduler loop
    let app_sched = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                break;
            }
            let now = LocalWallTime::now();
            let now_ms_val = now_ms();
            let store = load_store(&app_sched);
            let due_ids: Vec<String> = store
                .tasks
                .iter()
                .filter(|t| is_task_due(t, now, now_ms_val))
                .map(|t| t.id.clone())
                .collect();
            if due_ids.is_empty() {
                continue;
            }
            let mkey = now.minute_key();
            if let Ok((_, s)) = mutate_store(&app_sched, |s| {
                for t in s.tasks.iter_mut() {
                    if due_ids.contains(&t.id) {
                        t.last_fired_minute_key = Some(mkey.clone());
                        if t.schedule.kind == "once" {
                            t.enabled = false;
                        }
                    }
                }
            }) {
                emit_snapshot(&app_sched, &s);
            }
            for id in due_ids {
                let ah = app_sched.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = execute_task(ah, id, "schedule".to_string()).await;
                });
            }
        }
    });

    // 2. Local callback HTTP listener for n8n -> Zenith
    std::thread::spawn(move || {
        let store = load_store(&app);
        if !store.n8n.callback_enabled {
            return;
        }
        let addr = format!("127.0.0.1:{}", store.n8n.callback_port);
        let Ok(listener) = TcpListener::bind(&addr) else {
            return;
        };
        let _ = listener.set_nonblocking(true);
        CALLBACK_RUNNING.store(true, Ordering::Relaxed);

        while !crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    let mut buf = [0u8; 16384];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    if n > 0 {
                        let req_str = String::from_utf8_lossy(&buf[..n]);
                        let (status_line, resp_body) = handle_callback_http(&app, &req_str);
                        let resp = format!(
                            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            resp_body.len(),
                            resp_body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(120));
                }
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        }
        CALLBACK_RUNNING.store(false, Ordering::Relaxed);
    });
}

fn handle_callback_http(app: &AppHandle, req: &str) -> (&'static str, String) {
    let mut lines = req.lines();
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    if !path.starts_with("/webhook/zenith") {
        return ("404 Not Found", r#"{"ok":false,"error":"not_found"}"#.to_string());
    }
    if method == "GET" {
        return (
            "200 OK",
            r#"{"ok":true,"service":"zenith-webhook","status":"listening","hint":"Send POST with X-Zenith-Token header and JSON body"}"#.to_string(),
        );
    }
    if method != "POST" {
        return ("405 Method Not Allowed", r#"{"ok":false,"error":"method_not_allowed"}"#.to_string());
    }

    let store = load_store(app);
    let mut header_token = String::new();
    for line in req.lines().skip(1) {
        if line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("x-zenith-token") {
                header_token = v.trim().to_string();
            }
        }
    }
    let query_token = path
        .split_once('?')
        .and_then(|(_, q)| {
            q.split('&')
                .find_map(|kv| kv.strip_prefix("token="))
        })
        .unwrap_or("");

    if header_token != store.n8n.callback_secret && query_token != store.n8n.callback_secret {
        return ("401 Unauthorized", r#"{"ok":false,"error":"unauthorized"}"#.to_string());
    }

    let body_str = req.split("\r\n\r\n").nth(1).or_else(|| req.split("\n\n").nth(1)).unwrap_or("{}");
    let json_val = serde_json::from_str::<serde_json::Value>(body_str)
        .unwrap_or_else(|_| serde_json::json!({ "message": body_str }));

    let title = json_val
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("n8n Callback")
        .to_string();
    let message = json_val
        .get("message")
        .and_then(|v| v.as_str())
        .unwrap_or("Received callback from n8n")
        .to_string();
    let status = json_val
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("success")
        .to_string();

    let run = AutomationRun {
        id: next_id("run"),
        task_id: "n8n_callback".to_string(),
        task_name: title,
        trigger: "n8n_callback".to_string(),
        status,
        created_at: now_ms(),
        finished_at: Some(now_ms()),
        ai_output: message,
        email_to: None,
        email_subject: None,
        email_body: None,
        webhook_url: None,
        webhook_status: Some(200),
        webhook_response: None,
        error: None,
    };
    if let Ok((_, s)) = mutate_store(app, |s| {
        s.runs.insert(0, run.clone());
    }) {
        emit_snapshot(app, &s);
        emit_notch_alert(app, &run);
    }
    ("200 OK", r#"{"ok":true}"#.to_string())
}

// ── Tauri Commands ────────────────────────────────────────────────────────────

#[tauri::command]
pub fn automations_get_snapshot(app: AppHandle) -> AutomationsSnapshot {
    let store = load_store(&app);
    build_snapshot(&store)
}

#[tauri::command]
pub fn automations_save_n8n_config(
    app: AppHandle,
    config: N8nConnectionConfig,
) -> Result<AutomationsSnapshot, String> {
    let (_, store) = mutate_store(&app, |s| {
        let existing_secret = s.n8n.callback_secret.clone();
        s.n8n = config;
        if s.n8n.callback_secret.trim().is_empty() {
            s.n8n.callback_secret = existing_secret;
        }
    })?;
    emit_snapshot(&app, &store);
    Ok(build_snapshot(&store))
}

#[tauri::command]
pub fn automations_save_telegram_config(
    app: AppHandle,
    config: TelegramConfig,
) -> Result<AutomationsSnapshot, String> {
    let (_, store) = mutate_store(&app, |s| {
        let dev_id = s.telegram.device_id.clone();
        let dev_sec = s.telegram.device_secret.clone();
        let linked_chat = s.telegram.linked_chat_id;
        let linked_user = s.telegram.linked_username.clone();
        let last_uid = s.telegram.last_update_id;
        s.telegram = config;
        if s.telegram.device_id.trim().is_empty() {
            s.telegram.device_id = dev_id;
        }
        if s.telegram.device_secret.trim().is_empty() {
            s.telegram.device_secret = dev_sec;
        }
        if s.telegram.linked_chat_id.is_none() {
            s.telegram.linked_chat_id = linked_chat;
        }
        if s.telegram.linked_username.is_none() {
            s.telegram.linked_username = linked_user;
        }
        if s.telegram.last_update_id == 0 {
            s.telegram.last_update_id = last_uid;
        }
    })?;
    emit_snapshot(&app, &store);
    Ok(build_snapshot(&store))
}

#[derive(Debug, Deserialize)]
pub struct UpsertAutomationTaskInput {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub prompt: String,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default = "default_inherit")]
    pub ai_provider: String,
    #[serde(default = "default_text_fmt")]
    pub output_format: String,
    #[serde(default)]
    pub webhook_url: String,
    #[serde(default = "default_post")]
    pub webhook_method: String,
    #[serde(default)]
    pub default_recipient: String,
    #[serde(default)]
    pub extra_payload_json: String,
    #[serde(default)]
    pub schedule: AutomationSchedule,
    #[serde(default = "default_approve")]
    pub approval_mode: String,
    #[serde(default = "default_true")]
    pub notify_in_notch: bool,
}

#[tauri::command]
pub fn automations_upsert_task(
    app: AppHandle,
    input: UpsertAutomationTaskInput,
) -> Result<AutomationsSnapshot, String> {
    if input.name.trim().is_empty() {
        return Err("Task name is required".to_string());
    }
    if input.prompt.trim().is_empty() {
        return Err("AI prompt is required".to_string());
    }
    let now = now_ms();
    let (_, store) = mutate_store(&app, |s| {
        if let Some(ref id) = input.id {
            if let Some(existing) = s.tasks.iter_mut().find(|t| &t.id == id) {
                existing.name = input.name.trim().to_string();
                existing.description = input.description;
                existing.enabled = input.enabled;
                existing.prompt = input.prompt;
                existing.system_prompt = input.system_prompt;
                existing.ai_provider = input.ai_provider;
                existing.output_format = input.output_format;
                existing.webhook_url = input.webhook_url;
                existing.webhook_method = input.webhook_method;
                existing.default_recipient = input.default_recipient;
                existing.extra_payload_json = input.extra_payload_json;
                existing.schedule = input.schedule;
                existing.approval_mode = input.approval_mode;
                existing.notify_in_notch = input.notify_in_notch;
                existing.updated_at = now;
                return;
            }
        }
        s.tasks.push(AutomationTask {
            id: next_id("task"),
            name: input.name.trim().to_string(),
            description: input.description,
            enabled: input.enabled,
            prompt: input.prompt,
            system_prompt: input.system_prompt,
            ai_provider: input.ai_provider,
            output_format: input.output_format,
            webhook_url: input.webhook_url,
            webhook_method: input.webhook_method,
            default_recipient: input.default_recipient,
            extra_payload_json: input.extra_payload_json,
            schedule: input.schedule,
            approval_mode: input.approval_mode,
            notify_in_notch: input.notify_in_notch,
            created_at: now,
            updated_at: now,
            last_run_at: None,
            last_run_status: None,
            last_run_summary: None,
            last_fired_minute_key: None,
        });
    })?;
    emit_snapshot(&app, &store);
    Ok(build_snapshot(&store))
}

#[tauri::command]
pub fn automations_delete_task(app: AppHandle, task_id: String) -> Result<AutomationsSnapshot, String> {
    let (_, store) = mutate_store(&app, |s| {
        s.tasks.retain(|t| t.id != task_id);
    })?;
    emit_snapshot(&app, &store);
    Ok(build_snapshot(&store))
}

#[tauri::command]
pub fn automations_toggle_task(
    app: AppHandle,
    task_id: String,
    enabled: bool,
) -> Result<AutomationsSnapshot, String> {
    let (_, store) = mutate_store(&app, |s| {
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == task_id) {
            t.enabled = enabled;
            t.updated_at = now_ms();
        }
    })?;
    emit_snapshot(&app, &store);
    Ok(build_snapshot(&store))
}

#[tauri::command]
pub async fn automations_run_now(app: AppHandle, task_id: String) -> Result<AutomationRun, String> {
    execute_task(app, task_id, "manual".to_string()).await
}

#[tauri::command]
pub async fn automations_approve_run(
    app: AppHandle,
    run_id: String,
    edited_to: Option<String>,
    edited_subject: Option<String>,
    edited_body: Option<String>,
) -> Result<AutomationRun, String> {
    approve_run_internal(app, run_id, edited_to, edited_subject, edited_body).await
}

#[tauri::command]
pub fn automations_reject_run(app: AppHandle, run_id: String) -> Result<AutomationRun, String> {
    reject_run_internal(&app, &run_id)
}

#[tauri::command]
pub fn automations_clear_runs(app: AppHandle) -> Result<AutomationsSnapshot, String> {
    let (_, store) = mutate_store(&app, |s| {
        s.runs.retain(|r| r.status == "pending_approval");
    })?;
    emit_snapshot(&app, &store);
    Ok(build_snapshot(&store))
}

#[tauri::command]
pub async fn automations_test_n8n(app: AppHandle) -> Result<String, String> {
    let store = load_store(&app);
    let base = store.n8n.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("n8n Base URL is empty".to_string());
    }
    let client = http_client(12)?;
    if !store.n8n.api_key.trim().is_empty() {
        let url = format!("{base}/api/v1/workflows?limit=20");
        let resp = client
            .get(&url)
            .header("X-N8N-API-KEY", store.n8n.api_key.trim())
            .send()
            .await
            .map_err(|e| format!("Failed to reach n8n: {e}"))?;
        let status = resp.status();
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("n8n API returned HTTP {}", status.as_u16()));
        }
        let count = body
            .get("data")
            .and_then(|d| d.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        Ok(format!("Connected to n8n API ({count} workflows found)"))
    } else {
        let url = format!("{base}/healthz");
        let resp = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Failed to reach n8n: {e}"))?;
        if resp.status().is_success() {
            Ok("n8n instance is reachable (/healthz OK)".to_string())
        } else {
            Err(format!("n8n returned HTTP {}", resp.status().as_u16()))
        }
    }
}

#[tauri::command]
pub async fn automations_test_webhook(app: AppHandle, webhook_url: String) -> Result<String, String> {
    let store = load_store(&app);
    let target = if webhook_url.trim().is_empty() {
        store.n8n.default_webhook_url.clone()
    } else {
        webhook_url
    };
    let payload = serde_json::json!({
        "source": "zenith",
        "test": true,
        "message": "Zenith webhook connection test"
    });
    let (status, _) = dispatch_webhook(&store.n8n, &target, "POST", payload).await?;
    Ok(format!("Webhook responded with HTTP {status}"))
}

#[tauri::command]
pub fn automations_get_n8n_template(app: AppHandle) -> String {
    let store = load_store(&app);
    let cb_url = format!("http://127.0.0.1:{}/webhook/zenith", store.n8n.callback_port);
    build_n8n_starter_template(&cb_url, &store.n8n.callback_secret)
}

#[tauri::command]
pub fn automations_regenerate_callback_secret(app: AppHandle) -> Result<AutomationsSnapshot, String> {
    let (_, store) = mutate_store(&app, |s| {
        s.n8n.callback_secret = generate_random_hex("cb_regen");
    })?;
    emit_snapshot(&app, &store);
    Ok(build_snapshot(&store))
}

#[tauri::command]
pub fn automations_open_settings(app: AppHandle) {
    crate::commands::open_settings_window(app.clone());
    let _ = app.emit_to("settings", "open-settings-tab", "automations");
}

#[tauri::command]
pub fn automations_start_local_n8n(app: AppHandle) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    if is_local_n8n_running() {
        return Ok("n8n is already running on http://127.0.0.1:5678".to_string());
    }
    let child = std::process::Command::new("cmd")
        .args([
            "/C",
            "if exist \"%APPDATA%\\npm\\n8n.cmd\" (n8n start) else (npx -y n8n)",
        ])
        .creation_flags(crate::utils::CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to start local n8n: {e}"))?;

    let lock = LOCAL_N8N_PROC.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some(child);
    }
    let store = load_store(&app);
    emit_snapshot(&app, &store);
    Ok("Starting local n8n on http://127.0.0.1:5678 (first run may take ~20s)...".to_string())
}

#[tauri::command]
pub fn automations_stop_local_n8n(app: AppHandle) -> Result<String, String> {
    shutdown_local_n8n();
    let store = load_store(&app);
    emit_snapshot(&app, &store);
    Ok("Local n8n stopped".to_string())
}

#[derive(Debug, Serialize)]
pub struct TelegramPairingInfo {
    pub code: String,
    pub bot_url: Option<String>,
    pub expires_at: i64,
}

#[tauri::command]
pub async fn telegram_start_pairing(app: AppHandle) -> Result<TelegramPairingInfo, String> {
    let code = generate_pairing_code();
    let expires_at = now_ms() + 10 * 60 * 1000;
    let store = load_store(&app);

    let bot_url = if store.telegram.mode == "relay" {
        let relay = store.telegram.relay_url.trim().trim_end_matches('/');
        if relay.is_empty() {
            return Err("Relay URL is required in Official Zenith Bot mode".to_string());
        }
        let client = http_client(12)?;
        let resp = client
            .post(format!("{relay}/pair/start"))
            .json(&serde_json::json!({
                "code": code,
                "device_id": store.telegram.device_id,
                "device_secret": store.telegram.device_secret,
            }))
            .send()
            .await
            .map_err(|e| format!("Failed to reach Telegram relay: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Relay returned HTTP {}", resp.status().as_u16()));
        }
        let uname = store.telegram.relay_bot_username.trim().trim_start_matches('@');
        if uname.is_empty() {
            None
        } else {
            Some(format!("https://t.me/{uname}?start={code}"))
        }
    } else {
        let token = store.telegram.bot_token.trim();
        if token.is_empty() {
            return Err("Bot Token is required in Custom Bot mode".to_string());
        }
        let client = http_client(10)?;
        let resp = client
            .get(format!("https://api.telegram.org/bot{token}/getMe"))
            .send()
            .await
            .map_err(|e| format!("Failed to reach Telegram API: {e}"))?;
        let val: serde_json::Value = resp.json().await.unwrap_or_default();
        let uname = val
            .get("result")
            .and_then(|r| r.get("username"))
            .and_then(|u| u.as_str())
            .unwrap_or("");
        if uname.is_empty() {
            None
        } else {
            Some(format!("https://t.me/{uname}?start={code}"))
        }
    };

    let (_, updated) = mutate_store(&app, |s| {
        s.telegram.pairing_code = Some(code.clone());
        s.telegram.pairing_expires_at = Some(expires_at);
    })?;
    emit_snapshot(&app, &updated);

    Ok(TelegramPairingInfo {
        code,
        bot_url,
        expires_at,
    })
}

#[tauri::command]
pub fn telegram_unlink(app: AppHandle) -> Result<AutomationsSnapshot, String> {
    let (_, store) = mutate_store(&app, |s| {
        s.telegram.linked_chat_id = None;
        s.telegram.linked_username = None;
        s.telegram.pairing_code = None;
        s.telegram.pairing_expires_at = None;
    })?;
    emit_snapshot(&app, &store);
    Ok(build_snapshot(&store))
}

#[tauri::command]
pub async fn telegram_send_test(app: AppHandle) -> Result<String, String> {
    crate::telegram_bot::send_plain_message(
        &app,
        "✅ Zenith Desktop is connected and ready!",
    )
    .await?;
    Ok("Test message sent to Telegram".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_task(kind: &str) -> AutomationTask {
        AutomationTask {
            id: "t1".into(),
            name: "Test".into(),
            description: String::new(),
            enabled: true,
            prompt: "hi".into(),
            system_prompt: String::new(),
            ai_provider: "inherit".into(),
            output_format: "text".into(),
            webhook_url: String::new(),
            webhook_method: "POST".into(),
            default_recipient: String::new(),
            extra_payload_json: String::new(),
            schedule: AutomationSchedule {
                kind: kind.into(),
                interval_minutes: 30,
                time_hhmm: "09:15".into(),
                weekdays: vec![1, 3],
                once_date: Some("2026-12-06".into()),
            },
            approval_mode: "auto".into(),
            notify_in_notch: true,
            created_at: 0,
            updated_at: 0,
            last_run_at: None,
            last_run_status: None,
            last_run_summary: None,
            last_fired_minute_key: None,
        }
    }

    #[test]
    fn daily_and_weekly_due_checks_work() {
        let now = LocalWallTime {
            year: 2026,
            month: 12,
            day: 6,
            weekday: 1,
            hour: 9,
            minute: 15,
        };
        let mut daily = sample_task("daily");
        assert!(is_task_due(&daily, now, 100_000));
        daily.last_fired_minute_key = Some(now.minute_key());
        assert!(!is_task_due(&daily, now, 100_000));

        let mut weekly = sample_task("weekly");
        assert!(is_task_due(&weekly, now, 100_000));
        weekly.schedule.weekdays = vec![2, 4];
        assert!(!is_task_due(&weekly, now, 100_000));
    }

    #[test]
    fn extracts_email_json_with_code_fences() {
        let raw = "```json\n{\"to\":\"a@b.com\",\"subject\":\"Report\",\"body\":\"Hello\"}\n```";
        let (to, subj, body) = extract_email_fields(raw, "fallback@b.com");
        assert_eq!(to.as_deref(), Some("a@b.com"));
        assert_eq!(subj.as_deref(), Some("Report"));
        assert_eq!(body.as_deref(), Some("Hello"));
    }

    #[test]
    fn builds_valid_n8n_template_json() {
        let tpl = build_n8n_starter_template("http://127.0.0.1:18456/webhook/zenith", "sec123");
        let parsed: serde_json::Value = serde_json::from_str(&tpl).unwrap();
        assert_eq!(parsed["nodes"].as_array().unwrap().len(), 3);
    }
}
