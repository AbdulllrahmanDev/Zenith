use tauri::{AppHandle, Emitter, Manager};

use super::open_settings_window;

#[tauri::command]
pub fn setup_shelf_drop(app: AppHandle) {
    let first = app.clone();
    let _ = app.run_on_main_thread(move || crate::shelf::setup(&first));
    // WebView2 can create or recreate its render child after first paint;
    // re-register once it has settled so the drop target tracks the live window.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(tokio::time::Duration::from_millis(1500)).await;
        let late = app.clone();
        let _ = app.run_on_main_thread(move || crate::shelf::setup(&late));
    });
}

/// Preview for a shelf item: a picture, the opening text, or neither (the
/// frontend then shows an icon for the file type). See shelf_preview.rs.
#[tauri::command]
pub async fn shelf_thumbnail(path: String) -> crate::shelf_preview::ShelfPreview {
    tauri::async_runtime::spawn_blocking(move || crate::shelf_preview::preview(&path))
        .await
        .unwrap_or(crate::shelf_preview::ShelfPreview {
            thumb: None,
            text: None,
            folder: false,
        })
}

/// Opens a shelf file in its default app. Uses the opener plugin's Rust API
/// directly: its JS `open_path` command additionally requires a path scope,
/// which an empty capability would deny for every file.
#[tauri::command]
pub async fn shelf_open(path: String) -> Result<(), String> {
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| e.to_string())
}

/// Drops shelf entries whose files no longer exist (moved, deleted, drive
/// unplugged). Called once at startup so the shelf does not accumulate dead
/// references across sessions.
#[tauri::command]
pub async fn shelf_prune(paths: Vec<String>) -> Vec<String> {
    paths
        .into_iter()
        .filter(|p| std::path::Path::new(p).exists())
        .collect()
}

/// Generic document icon used as the native drag preview for shelf items that
/// have no thumbnail. Returned as a PNG data URI.
#[tauri::command]
pub fn shelf_drag_icon() -> Option<String> {
    use base64::Engine;

    let page = image::Rgba([246, 246, 246, 255]);
    let fold = image::Rgba([198, 198, 198, 255]);
    let line = image::Rgba([152, 152, 152, 255]);
    let mut img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));

    for y in 6..58u32 {
        for x in 14..50u32 {
            let in_fold = x >= 38 && y <= 18 && (x - 38) + (y - 6) >= 12;
            img.put_pixel(x, y, if in_fold { fold } else { page });
        }
    }
    for (i, y) in [22u32, 30, 38, 46].into_iter().enumerate() {
        let end = if i == 3 { 36 } else { 42 };
        for x in 20..end {
            img.put_pixel(x, y, line);
        }
    }

    let mut png_bytes: Vec<u8> = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut png_bytes),
        image::ImageFormat::Png,
    )
    .ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{}", b64))
}

#[tauri::command]
pub fn translator_get_local_status(
    app: AppHandle,
) -> crate::translator::local_runtime::LocalDownloadStatus {
    crate::translator::get_download_status(&app)
}

#[tauri::command]
pub async fn translator_start_download(app: AppHandle) -> Result<(), String> {
    crate::translator::start_model_and_runtime_download(app).await
}

#[tauri::command]
pub fn translator_cancel_download() {
    crate::translator::local_runtime::cancel_download();
}

#[tauri::command]
pub async fn translator_test_connection(app: AppHandle) -> Result<String, String> {
    crate::translator::test_connection(&app).await
}

#[tauri::command]
pub fn translator_set_hotkeys_paused(paused: bool) {
    crate::translator::hotkeys::set_paused(paused);
}

#[tauri::command]
pub fn translator_submit_region(app: AppHandle, x: i32, y: i32, w: i32, h: i32) {
    crate::translator::submit_region_selection(app, x, y, w, h);
}

#[tauri::command]
pub fn translator_cancel_region(app: AppHandle) {
    crate::translator::cancel_region_selection(&app);
}

#[tauri::command]
pub fn translator_close_overlay(app: AppHandle) {
    crate::translator::close_overlay(&app);
}

#[tauri::command]
pub fn translator_close_card(app: AppHandle) {
    crate::translator::clear_window_state("translator-card");
    if let Some(win) = app.get_webview_window("translator-card") {
        let _ = win.hide();
    }
}

#[tauri::command]
pub fn translator_get_initial_state(window: String) -> Option<serde_json::Value> {
    crate::translator::get_initial_state(&window)
}

#[tauri::command]
pub fn translator_save_card_position(app: AppHandle, x: i32, y: i32) {
    crate::translator::save_card_position(&app, x, y);
}

#[tauri::command]
pub async fn translator_copy_text(text: String) -> bool {
    tauri::async_runtime::spawn_blocking(move || crate::translator::copy_text(&text))
        .await
        .unwrap_or(false)
}

#[tauri::command]
pub async fn tasks_get_snapshot(app: AppHandle) -> crate::tasks::TasksSnapshot {
    tauri::async_runtime::spawn_blocking(move || crate::tasks::get_snapshot(&app))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn tasks_add_task(
    app: AppHandle,
    title: String,
    notes: String,
    source: Option<String>,
) -> Result<crate::tasks::TasksSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || crate::tasks::add_task(&app, title, notes, source))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tasks_toggle_task(
    app: AppHandle,
    id: String,
) -> Result<crate::tasks::TasksSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || crate::tasks::toggle_task(&app, id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tasks_update_task(
    app: AppHandle,
    id: String,
    title: String,
    notes: String,
) -> Result<crate::tasks::TasksSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || crate::tasks::update_task(&app, id, title, notes))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tasks_delete_task(
    app: AppHandle,
    id: String,
) -> Result<crate::tasks::TasksSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || crate::tasks::delete_task(&app, id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tasks_add_note(
    app: AppHandle,
    title: String,
    content: String,
    sync_to_notion: bool,
) -> Result<crate::tasks::TasksSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::tasks::add_note(&app, title, content, sync_to_notion)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tasks_update_note(
    app: AppHandle,
    id: String,
    title: String,
    content: String,
    trigger_sync: bool,
) -> Result<crate::tasks::TasksSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::tasks::update_note(&app, id, title, content, trigger_sync)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tasks_delete_note(
    app: AppHandle,
    id: String,
) -> Result<crate::tasks::TasksSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || crate::tasks::delete_note(&app, id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tasks_sync_now(app: AppHandle) -> Result<crate::tasks::TasksSnapshot, String> {
    crate::tasks::sync_now(app).await
}

#[tauri::command]
pub async fn tasks_google_get_status(app: AppHandle) -> crate::tasks::GoogleAuthStatus {
    tauri::async_runtime::spawn_blocking(move || crate::tasks::get_google_auth_status(&app))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn tasks_google_start_auth(
    app: AppHandle,
    client_id: String,
    client_secret: String,
) -> Result<crate::tasks::GoogleAuthStatus, String> {
    crate::tasks::google_start_auth(app, client_id, client_secret).await
}

#[tauri::command]
pub async fn tasks_google_disconnect(
    app: AppHandle,
) -> Result<crate::tasks::GoogleAuthStatus, String> {
    tauri::async_runtime::spawn_blocking(move || crate::tasks::google_disconnect(&app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tasks_test_notion(
    token: String,
    tasks_db: String,
    notes_id: String,
) -> Result<crate::tasks::NotionTestResult, String> {
    crate::tasks::test_notion(token, tasks_db, notes_id).await
}

#[tauri::command]
pub fn tasks_open_settings(app: AppHandle) {
    open_settings_window(app.clone());
    let _ = app.emit_to("settings", "open-settings-tab", "tasks");
}

#[tauri::command]
pub async fn ai_chat_get_state(app: AppHandle) -> crate::ai_chat::AiChatSnapshot {
    tauri::async_runtime::spawn_blocking(move || crate::ai_chat::get_state(&app))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn ai_chat_new_conversation(
    app: AppHandle,
) -> Result<crate::ai_chat::AiChatSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || crate::ai_chat::new_conversation(&app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ai_chat_select_conversation(
    app: AppHandle,
    id: String,
) -> Result<crate::ai_chat::AiChatSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || crate::ai_chat::select_conversation(&app, id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ai_chat_delete_conversation(
    app: AppHandle,
    id: String,
) -> Result<crate::ai_chat::AiChatSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || crate::ai_chat::delete_conversation(&app, id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ai_chat_prepare_attachments(
    paths: Vec<String>,
) -> Vec<crate::ai_chat::ChatAttachment> {
    crate::ai_chat::prepare_attachments(paths).await
}

#[tauri::command]
pub async fn ai_chat_send_message(
    app: AppHandle,
    conversation_id: Option<String>,
    text: String,
    attachments: Vec<crate::ai_chat::ChatAttachment>,
    provider_override: Option<String>,
) -> Result<crate::ai_chat::AiChatSnapshot, String> {
    crate::ai_chat::send_message(app, conversation_id, text, attachments, provider_override).await
}

#[tauri::command]
pub async fn ai_chat_cancel(app: AppHandle) -> crate::ai_chat::AiChatSnapshot {
    tauri::async_runtime::spawn_blocking(move || crate::ai_chat::cancel(&app))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub fn ai_chat_open_settings(app: AppHandle) {
    open_settings_window(app.clone());
    let _ = app.emit_to("settings", "open-settings-tab", "ai");
}
