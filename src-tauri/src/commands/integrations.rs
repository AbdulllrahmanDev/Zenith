use tauri::{AppHandle, Emitter, Manager};

#[allow(unused_imports)]
use super::{window::*, apps::*, overlay::*, audio::*, system::*};

#[tauri::command]
pub async fn get_tray_apps() -> Vec<crate::tray::TrayApp> {
    tauri::async_runtime::spawn_blocking(crate::tray::enumerate)
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn show_tray_context_menu(tray_id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || crate::tray::interact(&tray_id, true))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SystemAction {
    TaskManager,
    DiskManagement,
    DeviceManager,
    ComputerManagement,
    Settings,
    TaskbarSettings,
    InstalledApps,
    PowerOptions,
    NetworkConnections,
    TaskView,
}

#[tauri::command]
pub async fn open_system_action(action: SystemAction) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || unsafe {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let mut directory = [0u16; 32768];
        let length =
            windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut directory));
        if length == 0 || length as usize >= directory.len() {
            return Err("Windows system directory is unavailable.".into());
        }
        let system = String::from_utf16_lossy(&directory[..length as usize]);
        let (file, args) = match action {
            SystemAction::TaskManager => (format!("{system}\\Taskmgr.exe"), String::new()),
            SystemAction::DiskManagement => (
                format!("{system}\\mmc.exe"),
                format!("\"{system}\\diskmgmt.msc\""),
            ),
            SystemAction::DeviceManager => (
                format!("{system}\\mmc.exe"),
                format!("\"{system}\\devmgmt.msc\""),
            ),
            SystemAction::ComputerManagement => (
                format!("{system}\\mmc.exe"),
                format!("\"{system}\\compmgmt.msc\""),
            ),
            SystemAction::Settings => ("ms-settings:".into(), String::new()),
            SystemAction::TaskbarSettings => ("ms-settings:taskbar".into(), String::new()),
            SystemAction::InstalledApps => ("ms-settings:appsfeatures".into(), String::new()),
            SystemAction::PowerOptions => ("ms-settings:powersleep".into(), String::new()),
            SystemAction::NetworkConnections => ("ms-settings:network".into(), String::new()),
            // Task View's shell folder opens Task View like the taskbar's
            // button, without sending Win+Tab, which a held Ctrl or Shift
            // would turn into a different shortcut.
            SystemAction::TaskView => (
                "explorer.exe".into(),
                "shell:::{3080F90E-D7AD-11D9-BD98-0000947B0257}".into(),
            ),
        };
        let file: Vec<u16> = file.encode_utf16().chain(Some(0)).collect();
        let args: Vec<u16> = args.encode_utf16().chain(Some(0)).collect();
        let result = ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::PCWSTR(file.as_ptr()),
            windows::core::PCWSTR(args.as_ptr()),
            windows::core::PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if result.0 as usize <= 32 {
            Err("Windows could not open this system tool.".into())
        } else {
            Ok(())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn activate_tray_icon(tray_id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || crate::tray::interact(&tray_id, false))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn quit_tray_app(path: String, window_handles: Vec<isize>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || unsafe {
        use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        };
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

        if path.trim().is_empty() || path.to_lowercase().ends_with("\\explorer.exe") {
            return Err("Refusing to terminate system shell.".into());
        }

        let mut closed_any = false;
        for hwnd_val in window_handles {
            if hwnd_val != 0
                && PostMessageW(
                    Some(HWND(hwnd_val as *mut _)),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                )
                .is_ok()
            {
                closed_any = true;
            }
        }

        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
            .map_err(|e| format!("Failed to snapshot processes: {e}"))?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let my_pid = std::process::id();
        let mut terminated = false;

        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid != 0 && pid != my_pid {
                    if let Ok(handle) =
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, pid)
                    {
                        let mut buf = [0u16; 1024];
                        let mut len = buf.len() as u32;
                        if QueryFullProcessImageNameW(
                            handle,
                            PROCESS_NAME_WIN32,
                            windows::core::PWSTR(buf.as_mut_ptr()),
                            &mut len,
                        )
                        .is_ok()
                        {
                            let proc_path = String::from_utf16_lossy(&buf[..len as usize]);
                            if proc_path.eq_ignore_ascii_case(&path)
                                && TerminateProcess(handle, 0).is_ok()
                            {
                                terminated = true;
                            }
                        }
                        let _ = CloseHandle(handle);
                    }
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);

        if terminated || closed_any {
            Ok(())
        } else {
            Err("Process not found or access denied.".into())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn translator_get_local_status(
    app: AppHandle,
) -> crate::translator::local_runtime::LocalDownloadStatus {
    crate::translator::get_download_status(&app)
}

#[tauri::command]
pub fn translator_list_local_models(
    app: AppHandle,
) -> Vec<crate::translator::local_runtime::LocalModelCatalogEntry> {
    crate::translator::local_runtime::list_local_models(&app)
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
pub fn translator_delete_local_model(app: AppHandle) -> Result<(), String> {
    crate::translator::delete_model(&app)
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
pub fn translator_copy_text(text: String) -> bool {
    crate::translator::copy_text(&text)
}

/// Temporarily toggles `WS_EX_NOACTIVATE` and foreground focus on a notch window
/// so text inputs inside the notch can receive keyboard and IME input (e.g. Arabic)
/// without breaking non-activating hover behavior when not editing.
#[tauri::command]
pub fn set_notch_keyboard_focus(window: tauri::WebviewWindow, focused: bool) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
            GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        };
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
        if focused {
            let new_ex = (ex & !(WS_EX_NOACTIVATE.0 as usize)) | WS_EX_TOOLWINDOW.0 as usize;
            if new_ex != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            let _ = SetForegroundWindow(hwnd);
            let _ = window.set_focus();
        } else {
            let new_ex = ex | WS_EX_NOACTIVATE.0 as usize | WS_EX_TOOLWINDOW.0 as usize;
            if new_ex != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
}

#[tauri::command]
pub fn tasks_get_snapshot(app: AppHandle) -> crate::tasks::TasksSnapshot {
    crate::tasks::get_snapshot(&app)
}

#[tauri::command]
pub fn tasks_add_task(
    app: AppHandle,
    title: String,
    notes: String,
    source: Option<String>,
) -> Result<crate::tasks::TasksSnapshot, String> {
    crate::tasks::add_task(&app, title, notes, source)
}

#[tauri::command]
pub fn tasks_toggle_task(
    app: AppHandle,
    id: String,
) -> Result<crate::tasks::TasksSnapshot, String> {
    crate::tasks::toggle_task(&app, id)
}

#[tauri::command]
pub fn tasks_update_task(
    app: AppHandle,
    id: String,
    title: String,
    notes: String,
) -> Result<crate::tasks::TasksSnapshot, String> {
    crate::tasks::update_task(&app, id, title, notes)
}

#[tauri::command]
pub fn tasks_delete_task(
    app: AppHandle,
    id: String,
) -> Result<crate::tasks::TasksSnapshot, String> {
    crate::tasks::delete_task(&app, id)
}

#[tauri::command]
pub fn tasks_add_note(
    app: AppHandle,
    title: String,
    content: String,
    sync_to_notion: bool,
) -> Result<crate::tasks::TasksSnapshot, String> {
    crate::tasks::add_note(&app, title, content, sync_to_notion)
}

#[tauri::command]
pub fn tasks_update_note(
    app: AppHandle,
    id: String,
    title: String,
    content: String,
    trigger_sync: bool,
) -> Result<crate::tasks::TasksSnapshot, String> {
    crate::tasks::update_note(&app, id, title, content, trigger_sync)
}

#[tauri::command]
pub fn tasks_delete_note(
    app: AppHandle,
    id: String,
) -> Result<crate::tasks::TasksSnapshot, String> {
    crate::tasks::delete_note(&app, id)
}

#[tauri::command]
pub async fn tasks_sync_now(app: AppHandle) -> Result<crate::tasks::TasksSnapshot, String> {
    crate::tasks::sync_now(app).await
}

#[tauri::command]
pub fn tasks_google_get_status(app: AppHandle) -> crate::tasks::GoogleAuthStatus {
    crate::tasks::get_google_auth_status(&app)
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
pub fn tasks_google_disconnect(app: AppHandle) -> Result<crate::tasks::GoogleAuthStatus, String> {
    crate::tasks::google_disconnect(&app)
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
pub fn ai_chat_get_state(app: AppHandle) -> crate::ai_chat::AiChatSnapshot {
    crate::ai_chat::get_state(&app)
}

#[tauri::command]
pub fn ai_chat_new_conversation(app: AppHandle) -> Result<crate::ai_chat::AiChatSnapshot, String> {
    crate::ai_chat::new_conversation(&app)
}

#[tauri::command]
pub fn ai_chat_select_conversation(
    app: AppHandle,
    id: String,
) -> Result<crate::ai_chat::AiChatSnapshot, String> {
    crate::ai_chat::select_conversation(&app, id)
}

#[tauri::command]
pub fn ai_chat_delete_conversation(
    app: AppHandle,
    id: String,
) -> Result<crate::ai_chat::AiChatSnapshot, String> {
    crate::ai_chat::delete_conversation(&app, id)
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
pub fn ai_chat_cancel(app: AppHandle) -> crate::ai_chat::AiChatSnapshot {
    crate::ai_chat::cancel(&app)
}

#[tauri::command]
pub fn ai_chat_open_settings(app: AppHandle) {
    open_settings_window(app.clone());
    let _ = app.emit_to("settings", "open-settings-tab", "ai");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalizedUiStrings {
    pub settings_window_title: &'static str,
    pub open_settings: &'static str,
    pub restart_zenith: &'static str,
    pub quit_zenith: &'static str,
}

pub fn localized_strings(lang: Option<&str>) -> LocalizedUiStrings {
    match lang {
        Some("ar") => LocalizedUiStrings {
            settings_window_title: "الإعدادات",
            open_settings: "فتح الإعدادات",
            restart_zenith: "إعادة تشغيل Zenith",
            quit_zenith: "إغلاق Zenith",
        },
        _ => LocalizedUiStrings {
            settings_window_title: "Settings",
            open_settings: "Open Settings",
            restart_zenith: "Restart Zenith",
            quit_zenith: "Quit Zenith",
        },
    }
}

pub fn apply_language(app: &AppHandle, lang: Option<&str>) {
    let strings = localized_strings(lang);
    if let Some(handles) = crate::state::TRAY_MENU_HANDLES.get() {
        let _ = handles.settings.set_text(strings.open_settings);
        let _ = handles.restart.set_text(strings.restart_zenith);
        let _ = handles.quit.set_text(strings.quit_zenith);
    }
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.set_title(strings.settings_window_title);
    }
}

pub fn sync_language_from_cache(app: &AppHandle) {
    let lang = crate::utils::get_setting_str(app, "zenith-language");
    apply_language(app, lang.as_deref());
}

#[cfg(test)]
mod localization_tests {
    use super::localized_strings;

    #[test]
    fn defaults_to_english() {
        let s = localized_strings(None);
        assert_eq!(s.settings_window_title, "Settings");
        assert_eq!(s.open_settings, "Open Settings");
        assert_eq!(s.restart_zenith, "Restart Zenith");
        assert_eq!(s.quit_zenith, "Quit Zenith");

        assert_eq!(localized_strings(Some("en")).settings_window_title, "Settings");
        assert_eq!(localized_strings(Some("fr")).settings_window_title, "Settings");
    }

    #[test]
    fn supports_arabic() {
        let s = localized_strings(Some("ar"));
        assert_eq!(s.settings_window_title, "الإعدادات");
        assert_eq!(s.open_settings, "فتح الإعدادات");
        assert_eq!(s.restart_zenith, "إعادة تشغيل Zenith");
        assert_eq!(s.quit_zenith, "إغلاق Zenith");
    }
}
