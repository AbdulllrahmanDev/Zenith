use reqwest::Client;
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::AppHandle;

use crate::automations::{
    approve_run_internal, emit_snapshot, execute_task, load_store, mutate_store, now_ms,
    reject_run_internal, AutomationRun, TelegramConfig,
};
use crate::translator::config::TranslatorConfig;
use crate::translator::engine::{run_chat_completion, ChatTurnMessage};

static TG_STARTED: AtomicBool = AtomicBool::new(false);
static TG_CONNECTED: AtomicBool = AtomicBool::new(false);
static TG_LAST_ERROR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static TG_HISTORY: OnceLock<Mutex<Vec<ChatTurnMessage>>> = OnceLock::new();

fn last_error_mutex() -> &'static Mutex<Option<String>> {
    TG_LAST_ERROR.get_or_init(|| Mutex::new(None))
}

fn history_mutex() -> &'static Mutex<Vec<ChatTurnMessage>> {
    TG_HISTORY.get_or_init(|| Mutex::new(Vec::new()))
}

fn set_status(connected: bool, err: Option<String>) {
    TG_CONNECTED.store(connected, Ordering::Relaxed);
    if let Ok(mut g) = last_error_mutex().lock() {
        *g = err;
    }
}

pub fn status_snapshot() -> (bool, Option<String>) {
    let connected = TG_CONNECTED.load(Ordering::Relaxed);
    let err = last_error_mutex()
        .lock()
        .ok()
        .and_then(|g| g.clone());
    (connected, err)
}

fn http_client(timeout_secs: u64) -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("Zenith/1.5")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
}

#[derive(Debug, Deserialize)]
struct TgUpdatesResponse {
    ok: bool,
    #[serde(default)]
    result: Vec<TgUpdate>,
}

#[derive(Debug, Deserialize)]
struct RelayPollResponse {
    #[serde(default)]
    updates: Vec<TgUpdate>,
}

#[derive(Debug, Deserialize)]
struct TgUpdate {
    update_id: i64,
    message: Option<TgMessage>,
    callback_query: Option<TgCallbackQuery>,
}

#[derive(Debug, Deserialize)]
struct TgMessage {
    chat: TgChat,
    from: Option<TgUser>,
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TgChat {
    id: i64,
}

#[derive(Debug, Deserialize)]
struct TgUser {
    username: Option<String>,
    first_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TgCallbackQuery {
    id: String,
    from: TgUser,
    message: Option<TgCallbackMessage>,
    data: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TgCallbackMessage {
    chat: TgChat,
}

pub fn start_telegram_worker(app: AppHandle) {
    if TG_STARTED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    tauri::async_runtime::spawn(async move {
        loop {
            if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                break;
            }
            let store = load_store(&app);
            let tg = store.telegram.clone();
            if !tg.enabled {
                set_status(false, None);
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }

            let res = if tg.mode == "relay" {
                poll_relay(&app, &tg).await
            } else {
                poll_custom_bot(&app, &tg).await
            };

            match res {
                Ok(updates) => {
                    set_status(true, None);
                    for u in updates {
                        handle_update(&app, u).await;
                    }
                }
                Err(err) => {
                    set_status(false, Some(err));
                    tokio::time::sleep(Duration::from_secs(4)).await;
                }
            }
        }
    });
}

async fn poll_custom_bot(app: &AppHandle, tg: &TelegramConfig) -> Result<Vec<TgUpdate>, String> {
    let token = tg.bot_token.trim();
    if token.is_empty() {
        return Err("Telegram Bot Token is empty".to_string());
    }
    let client = http_client(35)?;
    let offset = tg.last_update_id + 1;
    let url = format!("https://api.telegram.org/bot{token}/getUpdates?timeout=25&offset={offset}");
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Telegram poll failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Telegram API HTTP {}", resp.status().as_u16()));
    }
    let parsed: TgUpdatesResponse = resp
        .json()
        .await
        .map_err(|e| format!("Invalid Telegram response: {e}"))?;
    if !parsed.ok {
        return Err("Telegram getUpdates returned ok=false".to_string());
    }
    if let Some(last) = parsed.result.last() {
        let max_id = last.update_id;
        let _ = mutate_store(app, |s| {
            if max_id > s.telegram.last_update_id {
                s.telegram.last_update_id = max_id;
            }
        });
    }
    Ok(parsed.result)
}

async fn poll_relay(_app: &AppHandle, tg: &TelegramConfig) -> Result<Vec<TgUpdate>, String> {
    let relay = tg.relay_url.trim().trim_end_matches('/');
    if relay.is_empty() {
        return Err("Telegram Relay URL is empty".to_string());
    }
    let client = http_client(35)?;
    let url = format!("{relay}/device/poll?device_id={}", tg.device_id);
    let resp = client
        .get(&url)
        .header("Authorization", format!("Bearer {}", tg.device_secret))
        .send()
        .await
        .map_err(|e| format!("Relay poll failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Relay HTTP {}", resp.status().as_u16()));
    }
    let parsed: RelayPollResponse = resp
        .json()
        .await
        .map_err(|e| format!("Invalid relay response: {e}"))?;
    Ok(parsed.updates)
}

async fn send_tg_payload(
    tg: &TelegramConfig,
    method: &str,
    body: serde_json::Value,
) -> Result<(), String> {
    let client = http_client(15)?;
    if tg.mode == "relay" {
        let relay = tg.relay_url.trim().trim_end_matches('/');
        if relay.is_empty() {
            return Err("Relay URL is empty".to_string());
        }
        let resp = client
            .post(format!("{relay}/device/send"))
            .header("Authorization", format!("Bearer {}", tg.device_secret))
            .json(&serde_json::json!({
                "device_id": tg.device_id,
                "method": method,
                "payload": body,
            }))
            .send()
            .await
            .map_err(|e| format!("Relay send failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Relay send HTTP {}", resp.status().as_u16()));
        }
        return Ok(());
    }

    let token = tg.bot_token.trim();
    if token.is_empty() {
        return Err("Bot Token is empty".to_string());
    }
    let resp = client
        .post(format!("https://api.telegram.org/bot{token}/{method}"))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Telegram send failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Telegram HTTP {}", resp.status().as_u16()));
    }
    Ok(())
}

pub async fn send_plain_message(app: &AppHandle, text: &str) -> Result<(), String> {
    let store = load_store(app);
    let Some(chat_id) = store.telegram.linked_chat_id else {
        return Err("Telegram is not linked yet".to_string());
    };
    let mut remaining = text;
    while !remaining.is_empty() {
        let split_at = remaining
            .char_indices()
            .nth(3900)
            .map(|(idx, _)| idx)
            .unwrap_or(remaining.len());
        let chunk = &remaining[..split_at];
        remaining = &remaining[split_at..];
        send_tg_payload(
            &store.telegram,
            "sendMessage",
            serde_json::json!({
                "chat_id": chat_id,
                "text": chunk,
            }),
        )
        .await?;
    }
    Ok(())
}

pub async fn send_approval_to_telegram(app: &AppHandle, run: &AutomationRun) {
    let store = load_store(app);
    if !store.telegram.enabled || !store.telegram.send_approvals {
        return;
    }
    let Some(chat_id) = store.telegram.linked_chat_id else {
        return;
    };
    let mut text = format!("⚡ Zenith Approval Required: {}\n", run.task_name);
    if let Some(ref to) = run.email_to {
        text.push_str(&format!("To: {to}\n"));
    }
    if let Some(ref subj) = run.email_subject {
        text.push_str(&format!("Subject: {subj}\n"));
    }
    let preview_body = run
        .email_body
        .as_deref()
        .unwrap_or(run.ai_output.as_str())
        .chars()
        .take(1200)
        .collect::<String>();
    text.push_str(&format!("\n{preview_body}"));

    let _ = send_tg_payload(
        &store.telegram,
        "sendMessage",
        serde_json::json!({
            "chat_id": chat_id,
            "text": text,
            "reply_markup": {
                "inline_keyboard": [[
                    { "text": "✅ Approve & Send", "callback_data": format!("approve:{}", run.id) },
                    { "text": "❌ Reject", "callback_data": format!("reject:{}", run.id) }
                ]]
            }
        }),
    )
    .await;
}

async fn handle_update(app: &AppHandle, update: TgUpdate) {
    if let Some(cb) = update.callback_query {
        handle_callback_query(app, cb).await;
        return;
    }
    let Some(msg) = update.message else {
        return;
    };
    let Some(raw_text) = msg.text else {
        return;
    };
    let text = raw_text.trim();
    if text.is_empty() {
        return;
    }
    let chat_id = msg.chat.id;
    let store = load_store(app);

    // Handle /start <CODE> pairing
    if let Some(code_arg) = text.strip_prefix("/start").map(str::trim) {
        if !code_arg.is_empty() {
            let valid = store
                .telegram
                .pairing_code
                .as_deref()
                .map(|c| c.eq_ignore_ascii_case(code_arg))
                .unwrap_or(false)
                && store
                    .telegram
                    .pairing_expires_at
                    .map(|exp| now_ms() <= exp)
                    .unwrap_or(false);
            if valid {
                let uname = msg
                    .from
                    .as_ref()
                    .and_then(|u| u.username.clone().or_else(|| u.first_name.clone()));
                if let Ok((_, updated)) = mutate_store(app, |s| {
                    s.telegram.linked_chat_id = Some(chat_id);
                    s.telegram.linked_username = uname.clone();
                    s.telegram.pairing_code = None;
                    s.telegram.pairing_expires_at = None;
                }) {
                    emit_snapshot(app, &updated);
                    let _ = send_tg_payload(
                        &updated.telegram,
                        "sendMessage",
                        serde_json::json!({
                            "chat_id": chat_id,
                            "text": "✅ Linked to your Zenith Desktop! You can now chat with your AI, run automations (/tasks, /run), and approve drafts."
                        }),
                    )
                    .await;
                }
                return;
            }
        }
    }

    // Security check: only respond to the linked chat_id
    if store.telegram.linked_chat_id != Some(chat_id) {
        return;
    }

    if text == "/clear" {
        if let Ok(mut h) = history_mutex().lock() {
            h.clear();
        }
        let _ = send_plain_message(app, "🧹 Conversation memory cleared.").await;
        return;
    }

    if text == "/status" {
        let pending = store
            .runs
            .iter()
            .filter(|r| r.status == "pending_approval")
            .count();
        let active_model = crate::translator::config::active_local_model(app).name;
        let msg = format!(
            "🟢 Zenith Desktop Online\nAI Provider: {}\nLocal Model: {}\nTasks: {}\nPending Approvals: {}",
            store.telegram.ai_provider,
            active_model,
            store.tasks.len(),
            pending
        );
        let _ = send_plain_message(app, &msg).await;
        return;
    }

    if text == "/tasks" {
        if store.tasks.is_empty() {
            let _ = send_plain_message(app, "No automations configured yet.").await;
            return;
        }
        let mut out = String::from("⚡ Zenith Automations:\n");
        for (idx, t) in store.tasks.iter().enumerate() {
            let state = if t.enabled { "✅" } else { "⏸" };
            out.push_str(&format!(
                "{}. {} {} [{}]\n",
                idx + 1,
                state,
                t.name,
                t.schedule.kind
            ));
        }
        out.push_str("\nUse /run <number or name> to trigger one.");
        let _ = send_plain_message(app, &out).await;
        return;
    }

    if let Some(arg) = text.strip_prefix("/run").map(str::trim) {
        let target = if let Ok(idx) = arg.parse::<usize>() {
            store.tasks.get(idx.saturating_sub(1)).cloned()
        } else {
            store
                .tasks
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(arg))
                .cloned()
        };
        if let Some(task) = target {
            let _ = send_plain_message(app, &format!("⏳ Running '{}'...", task.name)).await;
            let ah = app.clone();
            tauri::async_runtime::spawn(async move {
                match execute_task(ah.clone(), task.id, "telegram".to_string()).await {
                    Ok(run) => {
                        if run.status != "pending_approval" {
                            let reply = format!(
                                "✅ '{}' finished ({})\n\n{}",
                                run.task_name,
                                run.status,
                                run.ai_output.chars().take(1500).collect::<String>()
                            );
                            let _ = send_plain_message(&ah, &reply).await;
                        }
                    }
                    Err(e) => {
                        let _ = send_plain_message(&ah, &format!("❌ Error: {e}")).await;
                    }
                }
            });
        } else {
            let _ = send_plain_message(app, "Task not found. Send /tasks to list them.").await;
        }
        return;
    }

    // Free-form AI chat
    let mut turns = history_mutex()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    turns.push(ChatTurnMessage {
        role: "user".to_string(),
        text: text.to_string(),
        images: Vec::new(),
    });
    if turns.len() > 16 {
        let start = turns.len() - 16;
        turns = turns.split_off(start);
    }

    let base_cfg = TranslatorConfig::from_app(app);
    let provider_override = if store.telegram.ai_provider == "inherit"
        || store.telegram.ai_provider.trim().is_empty()
    {
        None
    } else {
        Some(store.telegram.ai_provider.as_str())
    };
    let sys_prompt = if store.telegram.system_prompt.trim().is_empty() {
        "You are Zenith, the user's personal desktop AI assistant connected via Telegram. Reply concisely in the user's language (Arabic or English)."
            .to_string()
    } else {
        store.telegram.system_prompt.clone()
    };

    match run_chat_completion(app, &base_cfg, provider_override, &sys_prompt, &turns, 1536).await {
        Ok((reply, _)) => {
            if let Ok(mut h) = history_mutex().lock() {
                h.push(ChatTurnMessage {
                    role: "user".to_string(),
                    text: text.to_string(),
                    images: Vec::new(),
                });
                h.push(ChatTurnMessage {
                    role: "assistant".to_string(),
                    text: reply.clone(),
                    images: Vec::new(),
                });
                if h.len() > 16 {
                    let excess = h.len() - 16;
                    h.drain(0..excess);
                }
            }
            let _ = send_plain_message(app, &reply).await;
        }
        Err(err) => {
            let _ = send_plain_message(app, &format!("❌ AI Error: {err}")).await;
        }
    }
}

async fn handle_callback_query(app: &AppHandle, cb: TgCallbackQuery) {
    let store = load_store(app);
    let chat_id = cb
        .message
        .as_ref()
        .map(|m| m.chat.id)
        .unwrap_or(0);
    if store.telegram.linked_chat_id != Some(chat_id) {
        return;
    }
    let data = cb.data.as_deref().unwrap_or("");
    let ack_text = if let Some(run_id) = data.strip_prefix("approve:") {
        match approve_run_internal(app.clone(), run_id.to_string(), None, None, None).await {
            Ok(_) => "✅ Approved and sent to n8n!",
            Err(_) => "⚠️ Could not approve run",
        }
    } else if let Some(run_id) = data.strip_prefix("reject:") {
        match reject_run_internal(app, run_id) {
            Ok(_) => "❌ Draft rejected.",
            Err(_) => "⚠️ Could not reject run",
        }
    } else {
        "OK"
    };

    let _ = send_tg_payload(
        &store.telegram,
        "answerCallbackQuery",
        serde_json::json!({
            "callback_query_id": cb.id,
            "text": ack_text,
        }),
    )
    .await;
    let _ = send_plain_message(app, &format!("{ack_text} (by {})", cb.from.first_name.as_deref().unwrap_or("User"))).await;
}
