use serde::Serialize;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct MeetingState {
    pub active: bool,
    pub app_name: String,
    pub mic_active: bool,
    pub mic_muted: bool,
    pub cam_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClipboardPulseKind {
    ForeignText,
    Image,
    CodeOrLongUrl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClipboardPulsePayload {
    pub id: String,
    pub kind: ClipboardPulseKind,
    pub preview: String,
    pub text: Option<String>,
    pub image_path: Option<String>,
}

static MEETING_STATE: OnceLock<Mutex<MeetingState>> = OnceLock::new();

fn meeting_cache() -> &'static Mutex<MeetingState> {
    MEETING_STATE.get_or_init(|| Mutex::new(MeetingState::default()))
}

struct ComInitGuard {
    should_uninit: bool,
}

impl ComInitGuard {
    fn enter() -> Self {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self {
            should_uninit: hr.is_ok(),
        }
    }
}

impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

fn default_capture_device() -> Option<windows::Win32::Media::Audio::IMMDevice> {
    use windows::Win32::Media::Audio::{
        eCapture, eCommunications, eConsole, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok()?;
    unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications) }
        .or_else(|_| unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) })
        .ok()
}

pub fn query_default_mic_muted() -> Option<bool> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::System::Com::CLSCTX_ALL;

    let _com = ComInitGuard::enter();
    let device = default_capture_device()?;
    let vol: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None) }.ok()?;
    let muted = unsafe { vol.GetMute() }.ok()?;
    Some(muted.as_bool())
}

pub fn set_default_mic_muted(muted: bool) -> Result<bool, String> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::System::Com::CLSCTX_ALL;

    let _com = ComInitGuard::enter();
    let device = default_capture_device().ok_or_else(|| "No capture device found".to_string())?;
    let vol: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("Failed to activate audio endpoint: {e}"))?;
    unsafe { vol.SetMute(muted, std::ptr::null()) }
        .map_err(|e| format!("Failed to set microphone mute: {e}"))?;
    Ok(muted)
}

fn process_exe_name(pid: u32) -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 520];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    if !ok || len == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&full)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
}

fn active_capture_process_names() -> Vec<String> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{
        AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
    };
    use windows::Win32::System::Com::CLSCTX_ALL;

    let _com = ComInitGuard::enter();
    let Some(device) = default_capture_device() else {
        return Vec::new();
    };
    let Ok(manager): Result<IAudioSessionManager2, _> =
        (unsafe { device.Activate(CLSCTX_ALL, None) })
    else {
        return Vec::new();
    };
    let Ok(enumerator) = (unsafe { manager.GetSessionEnumerator() }) else {
        return Vec::new();
    };
    let count = unsafe { enumerator.GetCount() }.unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..count {
        let Ok(ctrl) = (unsafe { enumerator.GetSession(i) }) else {
            continue;
        };
        let Ok(state) = (unsafe { ctrl.GetState() }) else {
            continue;
        };
        if state != AudioSessionStateActive {
            continue;
        }
        let Ok(ctrl2): Result<IAudioSessionControl2, _> = ctrl.cast() else {
            continue;
        };
        if let Ok(pid) = unsafe { ctrl2.GetProcessId() } {
            if let Some(exe) = process_exe_name(pid) {
                if !out.contains(&exe) {
                    out.push(exe);
                }
            }
        }
    }
    out
}

fn read_reg_u64(hkey: windows::Win32::System::Registry::HKEY, name: &str) -> Option<u64> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegQueryValueExW, REG_QWORD, REG_VALUE_TYPE};

    let wide = HSTRING::from(name);
    let mut val_type = REG_VALUE_TYPE::default();
    let mut val: u64 = 0;
    let mut size = std::mem::size_of::<u64>() as u32;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            &wide,
            None,
            Some(&mut val_type),
            Some((&mut val as *mut u64).cast::<u8>()),
            Some(&mut size),
        )
    };
    if status.is_ok() && val_type == REG_QWORD && size == 8 {
        Some(val)
    } else {
        None
    }
}

fn scan_consent_subkeys(
    parent: windows::Win32::System::Registry::HKEY,
    out: &mut Vec<String>,
) {
    use windows::core::PWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, KEY_READ,
    };

    let mut idx = 0u32;
    loop {
        let mut name_buf = [0u16; 260];
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                parent,
                idx,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None,
            )
        };
        idx += 1;
        if status.is_err() {
            break;
        }
        let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let mut sub_key = HKEY::default();
        let wide_sub = windows::core::HSTRING::from(sub_name.as_str());
        if unsafe { RegOpenKeyExW(parent, &wide_sub, Some(0), KEY_READ, &mut sub_key) }.is_err() {
            continue;
        }
        let start = read_reg_u64(sub_key, "LastUsedTimeStart").unwrap_or(0);
        let stop = read_reg_u64(sub_key, "LastUsedTimeStop").unwrap_or(1);
        unsafe {
            let _ = RegCloseKey(sub_key);
        }
        if start > 0 && stop == 0 {
            out.push(sub_name.to_ascii_lowercase());
        }
    }
}

fn registry_active_capability_apps(capability: &str) -> Vec<String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };

    let base_path = format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{capability}"
    );
    let wide_base = HSTRING::from(base_path.as_str());
    let mut base_key = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &wide_base,
            Some(0),
            KEY_READ,
            &mut base_key,
        )
    }
    .is_err()
    {
        return Vec::new();
    }

    let mut out = Vec::new();
    scan_consent_subkeys(base_key, &mut out);

    let wide_np = HSTRING::from("NonPackaged");
    let mut np_key = HKEY::default();
    if unsafe { RegOpenKeyExW(base_key, &wide_np, Some(0), KEY_READ, &mut np_key) }.is_ok() {
        scan_consent_subkeys(np_key, &mut out);
        unsafe {
            let _ = RegCloseKey(np_key);
        }
    }
    unsafe {
        let _ = RegCloseKey(base_key);
    }
    out
}

fn visible_window_titles_and_exes() -> Vec<(String, String)> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            return BOOL(1);
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if copied <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]).to_ascii_lowercase();
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if let Some(exe) = process_exe_name(pid) {
            let vec_ptr = lparam.0 as *mut Vec<(String, String)>;
            if let Some(list) = unsafe { vec_ptr.as_mut() } {
                list.push((exe, title));
            }
        }
        BOOL(1)
    }

    let mut list: Vec<(String, String)> = Vec::new();
    let ptr = (&mut list as *mut Vec<(String, String)>) as isize;
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(ptr));
    }
    list
}

fn is_browser_exe(s: &str) -> bool {
    matches!(
        s,
        "chrome.exe"
            | "msedge.exe"
            | "firefox.exe"
            | "brave.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "arc.exe"
    ) || s.contains("chrome.exe")
        || s.contains("msedge.exe")
        || s.contains("firefox.exe")
        || s.contains("brave.exe")
        || s.contains("opera.exe")
        || s.contains("vivaldi.exe")
        || s.contains("arc.exe")
}

pub fn resolve_meeting_state(
    capture_exes: &[String],
    reg_mic_apps: &[String],
    reg_cam_apps: &[String],
    windows: &[(String, String)],
    mic_muted: bool,
) -> MeetingState {
    let any_mic_matches = |pred: &dyn Fn(&str) -> bool| -> bool {
        capture_exes.iter().any(|s| pred(s)) || reg_mic_apps.iter().any(|s| pred(s))
    };
    let any_cam_matches = |pred: &dyn Fn(&str) -> bool| -> bool {
        reg_cam_apps.iter().any(|s| pred(s))
    };

    let is_zoom = |s: &str| s.contains("zoom.exe") || s.contains("cpthost.exe");
    let is_teams = |s: &str| s.contains("ms-teams.exe") || s.contains("teams.exe");
    let is_discord = |s: &str| s.contains("discord.exe");

    if any_mic_matches(&is_zoom) || any_cam_matches(&is_zoom) {
        return MeetingState {
            active: true,
            app_name: "Zoom".to_string(),
            mic_active: any_mic_matches(&is_zoom),
            mic_muted,
            cam_active: any_cam_matches(&is_zoom),
        };
    }

    if any_mic_matches(&is_teams) || any_cam_matches(&is_teams) {
        return MeetingState {
            active: true,
            app_name: "Teams".to_string(),
            mic_active: any_mic_matches(&is_teams),
            mic_muted,
            cam_active: any_cam_matches(&is_teams),
        };
    }

    if any_mic_matches(&is_discord) || any_cam_matches(&is_discord) {
        return MeetingState {
            active: true,
            app_name: "Discord".to_string(),
            mic_active: any_mic_matches(&is_discord),
            mic_muted,
            cam_active: any_cam_matches(&is_discord),
        };
    }

    let browser_mic = any_mic_matches(&is_browser_exe);
    let browser_cam = any_cam_matches(&is_browser_exe);
    if browser_mic || browser_cam {
        for (exe, title) in windows {
            if !is_browser_exe(exe) {
                continue;
            }
            if title.contains("meet -")
                || title.contains("google meet")
                || title.contains("meet.google.com")
            {
                return MeetingState {
                    active: true,
                    app_name: "Meet".to_string(),
                    mic_active: browser_mic,
                    mic_muted,
                    cam_active: browser_cam,
                };
            }
            if title.contains("zoom meeting") || title.contains("zoom workplace") {
                return MeetingState {
                    active: true,
                    app_name: "Zoom".to_string(),
                    mic_active: browser_mic,
                    mic_muted,
                    cam_active: browser_cam,
                };
            }
            if title.contains("microsoft teams") {
                return MeetingState {
                    active: true,
                    app_name: "Teams".to_string(),
                    mic_active: browser_mic,
                    mic_muted,
                    cam_active: browser_cam,
                };
            }
        }
    }

    MeetingState::default()
}

fn poll_meeting_state() -> MeetingState {
    let capture_exes = active_capture_process_names();
    let reg_mic = registry_active_capability_apps("microphone");
    let reg_cam = registry_active_capability_apps("webcam");
    let windows = visible_window_titles_and_exes();
    let mic_muted = query_default_mic_muted().unwrap_or(false);
    resolve_meeting_state(&capture_exes, &reg_mic, &reg_cam, &windows, mic_muted)
}

pub fn setup_context_monitor(app: AppHandle) {
    std::thread::Builder::new()
        .name("zenith-context-monitor".into())
        .spawn(move || {
            while !crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                let next = poll_meeting_state();
                let changed = {
                    let mut guard = crate::utils::lock_recover(meeting_cache());
                    if *guard != next {
                        *guard = next.clone();
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    let _ = app.emit("context-meeting-state", &next);
                }
                std::thread::sleep(Duration::from_millis(1500));
            }
        })
        .ok();
}

pub fn is_likely_code(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 8 {
        return false;
    }
    let keywords = [
        "fn ",
        "function ",
        "const ",
        "let ",
        "import ",
        "export ",
        "class ",
        "def ",
        "pub ",
        "SELECT ",
        "select ",
        "</",
        "=>",
        "::",
    ];
    if keywords.iter().any(|kw| trimmed.contains(kw)) {
        return true;
    }
    let code_lines = trimmed
        .lines()
        .filter(|line| {
            let l = line.trim();
            l.ends_with(';') || l.ends_with('{') || l.ends_with('}') || l.contains(" = ")
        })
        .count();
    code_lines >= 2
}

fn is_arabic_letter(c: char) -> bool {
    matches!(
        c,
        '\u{0600}'..='\u{06FF}'
            | '\u{0750}'..='\u{077F}'
            | '\u{08A0}'..='\u{08FF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
    )
}

pub fn classify_clipboard_pulse(
    item: &crate::clipboard::ClipboardItem,
    ui_lang: &str,
) -> Option<ClipboardPulsePayload> {
    match item.kind {
        crate::clipboard::ClipboardItemKind::Image => {
            let path = item.image_path.as_ref()?;
            Some(ClipboardPulsePayload {
                id: item.id.clone(),
                kind: ClipboardPulseKind::Image,
                preview: item.preview.clone(),
                text: None,
                image_path: Some(path.clone()),
            })
        }
        crate::clipboard::ClipboardItemKind::Link => {
            if item.text.trim().len() >= 50 {
                Some(ClipboardPulsePayload {
                    id: item.id.clone(),
                    kind: ClipboardPulseKind::CodeOrLongUrl,
                    preview: item.preview.clone(),
                    text: Some(item.text.clone()),
                    image_path: None,
                })
            } else {
                None
            }
        }
        crate::clipboard::ClipboardItemKind::Text => {
            let trimmed = item.text.trim();
            if trimmed.chars().count() < 3 {
                return None;
            }
            if is_likely_code(trimmed) {
                return Some(ClipboardPulsePayload {
                    id: item.id.clone(),
                    kind: ClipboardPulseKind::CodeOrLongUrl,
                    preview: item.preview.clone(),
                    text: Some(item.text.clone()),
                    image_path: None,
                });
            }

            let mut arabic_count = 0usize;
            let mut latin_count = 0usize;
            let mut non_arabic_count = 0usize;
            let mut non_latin_count = 0usize;
            for c in trimmed.chars() {
                if !c.is_alphabetic() {
                    continue;
                }
                if is_arabic_letter(c) {
                    arabic_count += 1;
                    non_latin_count += 1;
                } else if c.is_ascii_alphabetic() {
                    latin_count += 1;
                    non_arabic_count += 1;
                } else {
                    non_arabic_count += 1;
                    non_latin_count += 1;
                }
            }

            let is_foreign = if ui_lang.eq_ignore_ascii_case("ar") {
                non_arabic_count >= 3 && non_arabic_count > arabic_count
            } else {
                non_latin_count >= 3 && non_latin_count > latin_count
            };

            if is_foreign {
                Some(ClipboardPulsePayload {
                    id: item.id.clone(),
                    kind: ClipboardPulseKind::ForeignText,
                    preview: item.preview.clone(),
                    text: Some(item.text.clone()),
                    image_path: None,
                })
            } else {
                None
            }
        }
    }
}

pub fn maybe_emit_clipboard_pulse(app: &AppHandle, item: &crate::clipboard::ClipboardItem) {
    let ui_lang = crate::utils::get_setting_str(app, "zenith-language")
        .unwrap_or_else(|| "en".to_string());
    if let Some(payload) = classify_clipboard_pulse(item, &ui_lang) {
        let _ = app.emit("context-clipboard-pulse", &payload);
    }
}

#[tauri::command]
pub fn context_get_meeting_state() -> MeetingState {
    crate::utils::lock_recover(meeting_cache()).clone()
}

#[tauri::command]
pub fn context_toggle_mic_mute(app: AppHandle) -> Result<bool, String> {
    let current = query_default_mic_muted().unwrap_or(false);
    let next = !current;
    set_default_mic_muted(next)?;
    let updated = {
        let mut guard = crate::utils::lock_recover(meeting_cache());
        guard.mic_muted = next;
        guard.clone()
    };
    let _ = app.emit("context-meeting-state", &updated);
    Ok(next)
}

#[tauri::command]
pub async fn context_ocr_image(app: AppHandle, path: String) -> Result<String, String> {
    let ui_lang = crate::utils::get_setting_str(&app, "zenith-language")
        .unwrap_or_else(|| "en".to_string());
    let prefer_arabic = ui_lang.eq_ignore_ascii_case("ar");
    tokio::task::spawn_blocking(move || {
        let img = image::open(&path).map_err(|e| format!("Failed to open image: {e}"))?;
        let rgba = img.to_rgba8();
        let lines = crate::translator::ocr::extract_raw_ocr_lines_from_rgba(&rgba, prefer_arabic)?;
        let text = lines
            .into_iter()
            .map(|l| l.text)
            .collect::<Vec<_>>()
            .join("\n");
        if text.trim().is_empty() {
            return Err("No text detected in image".to_string());
        }
        Ok(text)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn context_convert_image(app: AppHandle, path: String) -> Result<(), String> {
    if !Path::new(&path).exists() {
        return Err("Image file not found".to_string());
    }
    crate::converter::open_converter_donut_from_cli(&app, vec![path]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::{ClipboardItem, ClipboardItemKind};

    fn make_item(kind: ClipboardItemKind, text: &str, image_path: Option<&str>) -> ClipboardItem {
        ClipboardItem {
            id: "cb-1".to_string(),
            kind,
            text: text.to_string(),
            preview: text.chars().take(24).collect(),
            image_path: image_path.map(str::to_string),
            image_data_url: None,
            pinned: false,
            created_at: 1,
            hash: "h".to_string(),
        }
    }

    #[test]
    fn detects_code_snippets_vs_prose() {
        assert!(is_likely_code("pub fn hello() {\n    println!(\"hi\");\n}"));
        assert!(is_likely_code("const x = items.map(i => i.id);"));
        assert!(is_likely_code("SELECT * FROM users WHERE id = 1"));
        assert!(!is_likely_code("Hello, how are you doing today?"));
    }

    #[test]
    fn classifies_clipboard_pulses_correctly() {
        let en_item = make_item(
            ClipboardItemKind::Text,
            "Meeting notes for tomorrow morning",
            None,
        );
        assert_eq!(
            classify_clipboard_pulse(&en_item, "ar").map(|p| p.kind),
            Some(ClipboardPulseKind::ForeignText)
        );
        assert_eq!(classify_clipboard_pulse(&en_item, "en"), None);

        let ar_item = make_item(
            ClipboardItemKind::Text,
            "مرحباً بكم في الاجتماع",
            None,
        );
        assert_eq!(
            classify_clipboard_pulse(&ar_item, "en").map(|p| p.kind),
            Some(ClipboardPulseKind::ForeignText)
        );
        assert_eq!(classify_clipboard_pulse(&ar_item, "ar"), None);

        let long_url = make_item(
            ClipboardItemKind::Link,
            "https://github.com/AbdulllrahmanDev/Zenith/pull/123/files",
            None,
        );
        assert_eq!(
            classify_clipboard_pulse(&long_url, "ar").map(|p| p.kind),
            Some(ClipboardPulseKind::CodeOrLongUrl)
        );

        let short_url = make_item(ClipboardItemKind::Link, "https://example.com", None);
        assert_eq!(classify_clipboard_pulse(&short_url, "ar"), None);

        let img = make_item(ClipboardItemKind::Image, "", Some("C:\\tmp\\shot.png"));
        assert_eq!(
            classify_clipboard_pulse(&img, "ar").map(|p| p.kind),
            Some(ClipboardPulseKind::Image)
        );
    }

    #[test]
    fn resolves_meeting_state_for_apps_and_browsers() {
        let zoom = resolve_meeting_state(
            &["zoom.exe".to_string()],
            &[],
            &["zoom.exe".to_string()],
            &[],
            false,
        );
        assert!(zoom.active);
        assert_eq!(zoom.app_name, "Zoom");
        assert!(zoom.mic_active && zoom.cam_active);

        let discord_idle = resolve_meeting_state(&[], &[], &[], &[], false);
        assert!(!discord_idle.active);

        let meet = resolve_meeting_state(
            &["chrome.exe".to_string()],
            &[],
            &[],
            &[("chrome.exe".to_string(), "meet - abc-defg-hij".to_string())],
            true,
        );
        assert!(meet.active);
        assert_eq!(meet.app_name, "Meet");
        assert!(meet.mic_active && !meet.cam_active && meet.mic_muted);
    }
}
