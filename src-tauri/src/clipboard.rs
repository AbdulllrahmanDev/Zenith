use base64::{engine::general_purpose, Engine as _};
use image::{ImageBuffer, Rgba};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::ptr::copy_nonoverlapping;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

const CF_UNICODETEXT_ID: u32 = 13;
const CF_DIB_ID: u32 = 8;
const MAX_UNPINNED_ITEMS: usize = 40;
const MAX_TEXT_CHARS: usize = 16_000;
const MAX_THUMB_EDGE: u32 = 240;

static CLIPBOARD_LOCK: OnceLock<Mutex<Vec<ClipboardItem>>> = OnceLock::new();
static IGNORE_NEXT_SEQ: AtomicU32 = AtomicU32::new(0);

fn clipboard_cache() -> &'static Mutex<Vec<ClipboardItem>> {
    CLIPBOARD_LOCK.get_or_init(|| Mutex::new(Vec::new()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipboardItemKind {
    Text,
    Link,
    Image,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClipboardItem {
    pub id: String,
    pub kind: ClipboardItemKind,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub image_path: Option<String>,
    #[serde(default)]
    pub image_data_url: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    pub created_at: u64,
    pub hash: String,
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn clipboard_dir(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?.join("clipboard");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

fn history_file(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?;
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("clipboard_history.json"))
}

fn load_history_from_disk(app: &AppHandle) -> Vec<ClipboardItem> {
    let Some(path) = history_file(app) else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<ClipboardItem>>(&raw).unwrap_or_default()
}

fn save_history_to_disk(app: &AppHandle, items: &[ClipboardItem]) {
    let Some(path) = history_file(app) else {
        return;
    };
    let Ok(json) = serde_json::to_string(items) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn classify_text_kind(text: &str) -> ClipboardItemKind {
    let trimmed = text.trim();
    if !trimmed.contains(char::is_whitespace)
        && (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
        && trimmed.len() <= 2048
    {
        ClipboardItemKind::Link
    } else {
        ClipboardItemKind::Text
    }
}

pub fn make_preview(text: &str) -> String {
    let single_line = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if single_line.chars().count() <= 140 {
        single_line
    } else {
        let mut s: String = single_line.chars().take(139).collect();
        s.push('…');
        s
    }
}

/// Heuristic filter that skips probable passwords, API tokens, and private keys
/// while allowing normal URLs, file paths, emails, and multi-word prose.
pub fn is_likely_password_or_secret(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }

    if trimmed.contains("-----BEGIN ") && trimmed.contains("PRIVATE KEY-----") {
        return true;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("file://")
    {
        return false;
    }

    // Windows / Unix file paths are safe.
    if (trimmed.len() >= 3 && trimmed.as_bytes()[1] == b':' && (trimmed.as_bytes()[2] == b'\\' || trimmed.as_bytes()[2] == b'/'))
        || trimmed.starts_with("\\\\")
    {
        return false;
    }

    // Common API key / token prefixes.
    const SECRET_PREFIXES: &[&str] = &[
        "sk-",
        "sk_live_",
        "sk_test_",
        "pk_live_",
        "gsk_",
        "AIza",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "AKIA",
        "ASIA",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "Bearer ",
    ];
    if !trimmed.contains(char::is_whitespace)
        && SECRET_PREFIXES.iter().any(|p| trimmed.starts_with(p))
        && trimmed.len() >= 16
    {
        return true;
    }

    // JWT token (three base64url segments starting with eyJ).
    if !trimmed.contains(char::is_whitespace)
        && trimmed.starts_with("eyJ")
        && trimmed.matches('.').count() == 2
        && trimmed.len() >= 32
    {
        return true;
    }

    // Single-token password heuristic (no spaces/newlines).
    if !trimmed.contains(char::is_whitespace) && (8..=64).contains(&trimmed.len()) {
        // Allow simple emails like name@domain.com
        if trimmed.contains('@')
            && trimmed.contains('.')
            && !trimmed.chars().any(|c| matches!(c, '!' | '#' | '$' | '%' | '^' | '&' | '*' | '?' | '~'))
        {
            return false;
        }
        let has_lower = trimmed.chars().any(|c| c.is_ascii_lowercase());
        let has_upper = trimmed.chars().any(|c| c.is_ascii_uppercase());
        let has_digit = trimmed.chars().any(|c| c.is_ascii_digit());
        let has_symbol = trimmed
            .chars()
            .any(|c| c.is_ascii_punctuation());
        let classes = [has_lower, has_upper, has_digit, has_symbol]
            .into_iter()
            .filter(|&b| b)
            .count();

        if (classes >= 3 && has_digit && has_symbol) || (trimmed.len() >= 12 && classes >= 3) {
            return true;
        }
    }

    false
}

pub fn sort_and_prune(items: &mut Vec<ClipboardItem>, max_unpinned: usize) -> Vec<String> {
    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.created_at.cmp(&a.created_at))
    });

    let mut unpinned_seen = 0usize;
    let mut evicted_paths = Vec::new();
    items.retain(|item| {
        if item.pinned {
            return true;
        }
        unpinned_seen += 1;
        if unpinned_seen <= max_unpinned {
            true
        } else {
            if let Some(p) = &item.image_path {
                evicted_paths.push(p.clone());
            }
            false
        }
    });
    evicted_paths
}

pub fn upsert_item(
    items: &mut Vec<ClipboardItem>,
    mut new_item: ClipboardItem,
    max_unpinned: usize,
) -> Vec<String> {
    let mut redundant_images = Vec::new();
    if let Some(pos) = items
        .iter()
        .position(|existing| existing.kind == new_item.kind && existing.hash == new_item.hash)
    {
        let existing = items.remove(pos);
        new_item.pinned = existing.pinned;
        if new_item.image_path.is_some() && existing.image_path != new_item.image_path {
            if let Some(old_path) = existing.image_path {
                redundant_images.push(old_path);
            }
        }
    }
    items.insert(0, new_item);
    let mut evicted = sort_and_prune(items, max_unpinned);
    evicted.extend(redundant_images);
    evicted
}

fn remove_image_files(paths: Vec<String>) {
    for p in paths {
        let _ = std::fs::remove_file(p);
    }
}

unsafe fn clipboard_has_privacy_marker() -> bool {
    let fmt_exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
    if fmt_exclude != 0 && IsClipboardFormatAvailable(fmt_exclude).is_ok() {
        return true;
    }
    let fmt_ignore = RegisterClipboardFormatW(w!("Clipboard Viewer Ignore"));
    if fmt_ignore != 0 && IsClipboardFormatAvailable(fmt_ignore).is_ok() {
        return true;
    }
    let fmt_can_history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
    if fmt_can_history != 0 && IsClipboardFormatAvailable(fmt_can_history).is_ok() {
        if let Ok(handle) = GetClipboardData(fmt_can_history) {
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal);
            if !ptr.is_null() {
                let allowed = *(ptr as *const u32);
                let _ = GlobalUnlock(hglobal);
                if allowed == 0 {
                    return true;
                }
            }
        }
    }
    false
}

unsafe fn read_clipboard_unicode_text() -> Option<String> {
    if IsClipboardFormatAvailable(CF_UNICODETEXT_ID).is_err() {
        return None;
    }
    let handle = GetClipboardData(CF_UNICODETEXT_ID).ok()?;
    let hglobal = HGLOBAL(handle.0);
    let ptr = GlobalLock(hglobal) as *const u16;
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    while len < MAX_TEXT_CHARS * 2 && *ptr.add(len) != 0 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    let text = String::from_utf16_lossy(slice);
    let _ = GlobalUnlock(hglobal);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else if text.chars().count() > MAX_TEXT_CHARS {
        Some(text.chars().take(MAX_TEXT_CHARS).collect())
    } else {
        Some(text)
    }
}

unsafe fn read_clipboard_dib_rgba() -> Option<ImageBuffer<Rgba<u8>, Vec<u8>>> {
    if IsClipboardFormatAvailable(CF_DIB_ID).is_err() {
        return None;
    }
    let handle = GetClipboardData(CF_DIB_ID).ok()?;
    let hglobal = HGLOBAL(handle.0);
    let ptr = GlobalLock(hglobal) as *const u8;
    if ptr.is_null() {
        return None;
    }

    let size = windows::Win32::System::Memory::GlobalSize(hglobal);
    let result = if size >= 40 {
        let bytes = std::slice::from_raw_parts(ptr, size);
        decode_dib_to_rgba(bytes)
    } else {
        None
    };
    let _ = GlobalUnlock(hglobal);
    result
}

fn decode_dib_to_rgba(bytes: &[u8]) -> Option<ImageBuffer<Rgba<u8>, Vec<u8>>> {
    if bytes.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes(bytes[0..4].try_into().ok()?) as usize;
    if header_size < 40 || bytes.len() < header_size {
        return None;
    }
    let width = i32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let height_raw = i32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let planes = u16::from_le_bytes(bytes[12..14].try_into().ok()?);
    let bpp = u16::from_le_bytes(bytes[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(bytes[16..20].try_into().ok()?);

    if planes != 1 || width <= 0 || height_raw == 0 || (bpp != 24 && bpp != 32) {
        return None;
    }
    // Support BI_RGB (0) and standard BGRA BI_BITFIELDS (3) for 32bpp
    if compression != 0 && !(compression == 3 && bpp == 32) {
        return None;
    }
    let width_u = width as u32;
    let height_u = height_raw.unsigned_abs();
    if width_u > 8192 || height_u > 8192 {
        return None;
    }
    let top_down = height_raw < 0;
    let color_mask_offset = if compression == 3 && header_size == 40 {
        12
    } else {
        0
    };
    let pixel_offset = header_size + color_mask_offset;
    let row_stride = (width_u as usize * bpp as usize).div_ceil(32) * 4;
    let needed = pixel_offset.checked_add(row_stride.checked_mul(height_u as usize)?)?;
    if bytes.len() < needed {
        return None;
    }

    let mut out = vec![0u8; (width_u as usize) * (height_u as usize) * 4];
    let bytes_per_px = (bpp / 8) as usize;
    for y in 0..height_u as usize {
        let src_row = if top_down { y } else { height_u as usize - 1 - y };
        let row_start = pixel_offset + src_row * row_stride;
        for x in 0..width_u as usize {
            let p = row_start + x * bytes_per_px;
            let dst = (y * width_u as usize + x) * 4;
            out[dst] = bytes[p + 2]; // R
            out[dst + 1] = bytes[p + 1]; // G
            out[dst + 2] = bytes[p]; // B
            out[dst + 3] = if bytes_per_px == 4 {
                let a = bytes[p + 3];
                if a == 0 { 255 } else { a }
            } else {
                255
            };
        }
    }
    ImageBuffer::from_raw(width_u, height_u, out)
}

fn save_captured_image(app: &AppHandle, img: &ImageBuffer<Rgba<u8>, Vec<u8>>, id: &str) -> Option<(String, String, String)> {
    let dir = clipboard_dir(app)?;
    let full_path = dir.join(format!("{id}.png"));
    let dyn_img = image::DynamicImage::ImageRgba8(img.clone());
    dyn_img.save_with_format(&full_path, image::ImageFormat::Png).ok()?;

    let thumb = if img.width() > MAX_THUMB_EDGE || img.height() > MAX_THUMB_EDGE {
        dyn_img.thumbnail(MAX_THUMB_EDGE, MAX_THUMB_EDGE)
    } else {
        dyn_img
    };
    let mut png_bytes = Vec::new();
    thumb
        .write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .ok()?;
    let data_url = format!(
        "data:image/png;base64,{}",
        general_purpose::STANDARD.encode(&png_bytes)
    );
    let hash = sha256_hex(img.as_raw());
    Some((full_path.to_string_lossy().to_string(), data_url, hash))
}

enum CapturedClipboard {
    Text(String),
    Image(ImageBuffer<Rgba<u8>, Vec<u8>>),
}

fn read_current_clipboard(ignore_passwords: bool) -> Option<CapturedClipboard> {
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let captured = if ignore_passwords && clipboard_has_privacy_marker() {
            None
        } else if let Some(text) = read_clipboard_unicode_text() {
            Some(CapturedClipboard::Text(text))
        } else {
            read_clipboard_dib_rgba().map(CapturedClipboard::Image)
        };
        let _ = CloseClipboard();
        captured
    }
}

fn emit_history(app: &AppHandle, items: &[ClipboardItem]) {
    let _ = app.emit("clipboard-history-updated", items);
}

fn is_clipboard_enabled(app: &AppHandle) -> bool {
    crate::utils::get_setting_str(app, "zenith-clipboard-enabled").as_deref() != Some("false")
}

fn max_unpinned_limit(app: &AppHandle) -> usize {
    crate::utils::get_setting_str(app, "zenith-clipboard-max-items")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map(|n| n.clamp(10, 200))
        .unwrap_or(MAX_UNPINNED_ITEMS)
}

fn save_images_enabled(app: &AppHandle) -> bool {
    crate::utils::get_setting_str(app, "zenith-clipboard-save-images").as_deref() != Some("false")
}

fn ignore_passwords_enabled(app: &AppHandle) -> bool {
    crate::utils::get_setting_str(app, "zenith-clipboard-ignore-passwords").as_deref()
        != Some("false")
}

fn clear_on_exit_enabled(app: &AppHandle) -> bool {
    crate::utils::get_setting_str(app, "zenith-clipboard-clear-on-exit").as_deref() == Some("true")
}

pub fn setup_clipboard_monitor(app: AppHandle) {
    let initial = load_history_from_disk(&app);
    {
        let mut guard = crate::utils::lock_recover(clipboard_cache());
        *guard = initial;
    }

    std::thread::Builder::new()
        .name("zenith-clipboard-monitor".into())
        .spawn(move || {
            let mut last_seq = unsafe { GetClipboardSequenceNumber() };
            while !crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(450));
                if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                    break;
                }
                let seq = unsafe { GetClipboardSequenceNumber() };
                if seq == 0 || seq == last_seq {
                    continue;
                }
                last_seq = seq;
                if IGNORE_NEXT_SEQ.load(Ordering::Acquire) == seq {
                    continue;
                }
                if !is_clipboard_enabled(&app) {
                    continue;
                }

                let ignore_pw = ignore_passwords_enabled(&app);
                let Some(captured) = read_current_clipboard(ignore_pw) else {
                    continue;
                };

                let now = now_epoch_ms();
                let new_item = match captured {
                    CapturedClipboard::Text(text) => {
                        if ignore_pw && is_likely_password_or_secret(&text) {
                            continue;
                        }
                        let kind = classify_text_kind(&text);
                        let preview = make_preview(&text);
                        let hash = sha256_hex(text.as_bytes());
                        ClipboardItem {
                            id: format!("cb-{now}-{seq}"),
                            kind,
                            text,
                            preview,
                            image_path: None,
                            image_data_url: None,
                            pinned: false,
                            created_at: now,
                            hash,
                        }
                    }
                    CapturedClipboard::Image(img) => {
                        if !save_images_enabled(&app) {
                            continue;
                        }
                        let id = format!("cb-{now}-{seq}");
                        let Some((path, data_url, hash)) = save_captured_image(&app, &img, &id) else {
                            continue;
                        };
                        let preview = format!("{}×{} px", img.width(), img.height());
                        ClipboardItem {
                            id,
                            kind: ClipboardItemKind::Image,
                            text: String::new(),
                            preview,
                            image_path: Some(path),
                            image_data_url: Some(data_url),
                            pinned: false,
                            created_at: now,
                            hash,
                        }
                    }
                };

                let pulse_item = new_item.clone();
                let max_unpinned = max_unpinned_limit(&app);
                let (snapshot, evicted) = {
                    let mut guard = crate::utils::lock_recover(clipboard_cache());
                    let evicted = upsert_item(&mut guard, new_item, max_unpinned);
                    let snap = guard.clone();
                    (snap, evicted)
                };
                remove_image_files(evicted);
                save_history_to_disk(&app, &snapshot);
                emit_history(&app, &snapshot);
                crate::context_notch::maybe_emit_clipboard_pulse(&app, &pulse_item);
            }
        })
        .ok();
}

#[tauri::command]
pub fn clipboard_get_history(app: AppHandle) -> Vec<ClipboardItem> {
    let mut guard = crate::utils::lock_recover(clipboard_cache());
    if guard.is_empty() {
        let disk = load_history_from_disk(&app);
        if !disk.is_empty() {
            *guard = disk;
        }
    }
    guard.clone()
}

#[tauri::command]
pub fn clipboard_toggle_pin(app: AppHandle, id: String) -> Vec<ClipboardItem> {
    let max_unpinned = max_unpinned_limit(&app);
    let (snapshot, evicted) = {
        let mut guard = crate::utils::lock_recover(clipboard_cache());
        if let Some(item) = guard.iter_mut().find(|i| i.id == id) {
            item.pinned = !item.pinned;
        }
        let evicted = sort_and_prune(&mut guard, max_unpinned);
        (guard.clone(), evicted)
    };
    remove_image_files(evicted);
    save_history_to_disk(&app, &snapshot);
    emit_history(&app, &snapshot);
    snapshot
}

#[tauri::command]
pub fn clipboard_delete_item(app: AppHandle, id: String) -> Vec<ClipboardItem> {
    let (snapshot, removed_path) = {
        let mut guard = crate::utils::lock_recover(clipboard_cache());
        let mut removed_path = None;
        if let Some(pos) = guard.iter().position(|i| i.id == id) {
            removed_path = guard.remove(pos).image_path;
        }
        (guard.clone(), removed_path)
    };
    if let Some(p) = removed_path {
        remove_image_files(vec![p]);
    }
    save_history_to_disk(&app, &snapshot);
    emit_history(&app, &snapshot);
    snapshot
}

fn clear_unpinned_items(items: &mut Vec<ClipboardItem>) -> Vec<String> {
    let mut removed = Vec::new();
    items.retain(|item| {
        if item.pinned {
            true
        } else {
            if let Some(p) = &item.image_path {
                removed.push(p.clone());
            }
            false
        }
    });
    removed
}

#[tauri::command]
pub fn clipboard_clear_history(app: AppHandle) -> Vec<ClipboardItem> {
    let (snapshot, removed_paths) = {
        let mut guard = crate::utils::lock_recover(clipboard_cache());
        let removed = clear_unpinned_items(&mut guard);
        (guard.clone(), removed)
    };
    remove_image_files(removed_paths);
    save_history_to_disk(&app, &snapshot);
    emit_history(&app, &snapshot);
    snapshot
}

pub fn shutdown(app: &AppHandle) {
    if !clear_on_exit_enabled(app) {
        return;
    }
    let (snapshot, removed_paths) = {
        let mut guard = crate::utils::lock_recover(clipboard_cache());
        let removed = clear_unpinned_items(&mut guard);
        (guard.clone(), removed)
    };
    remove_image_files(removed_paths);
    save_history_to_disk(app, &snapshot);
}

fn write_text_to_clipboard(text: &str) -> Result<u32, String> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * 2;
    unsafe {
        if OpenClipboard(None).is_err() {
            return Err("Could not open Windows clipboard".to_string());
        }
        let _ = EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len).map_err(|e| {
            let _ = CloseClipboard();
            e.to_string()
        })?;
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return Err("GlobalLock failed".to_string());
        }
        copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, byte_len);
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT_ID, Some(HANDLE(hmem.0))).is_err() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return Err("SetClipboardData failed".to_string());
        }
        let seq = GetClipboardSequenceNumber();
        let _ = CloseClipboard();
        Ok(seq)
    }
}

fn write_image_to_clipboard(path: &Path) -> Result<u32, String> {
    let img = image::open(path)
        .map_err(|e| format!("Failed to read clipboard image: {e}"))?
        .to_rgba8();
    let w = img.width();
    let h = img.height();
    let mut dib = Vec::with_capacity(40 + (w as usize) * (h as usize) * 4);
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(w as i32).to_le_bytes());
    dib.extend_from_slice(&(h as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&((w * h * 4) as u32).to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    let raw = img.as_raw();
    for y in (0..h as usize).rev() {
        for x in 0..w as usize {
            let idx = (y * w as usize + x) * 4;
            dib.push(raw[idx + 2]);
            dib.push(raw[idx + 1]);
            dib.push(raw[idx]);
            dib.push(raw[idx + 3]);
        }
    }

    unsafe {
        if OpenClipboard(None).is_err() {
            return Err("Could not open Windows clipboard".to_string());
        }
        let _ = EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, dib.len()).map_err(|e| {
            let _ = CloseClipboard();
            e.to_string()
        })?;
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return Err("GlobalLock failed".to_string());
        }
        copy_nonoverlapping(dib.as_ptr(), ptr as *mut u8, dib.len());
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(CF_DIB_ID, Some(HANDLE(hmem.0))).is_err() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return Err("SetClipboardData failed".to_string());
        }
        let seq = GetClipboardSequenceNumber();
        let _ = CloseClipboard();
        Ok(seq)
    }
}

#[tauri::command]
pub async fn clipboard_paste_item(id: String, plain_text: bool) -> Result<(), String> {
    let item = {
        let guard = crate::utils::lock_recover(clipboard_cache());
        guard.iter().find(|i| i.id == id).cloned()
    }
    .ok_or_else(|| "Clipboard item not found".to_string())?;

    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let seq = match item.kind {
            ClipboardItemKind::Image => {
                let p = item
                    .image_path
                    .as_deref()
                    .ok_or_else(|| "Image file missing".to_string())?;
                write_image_to_clipboard(Path::new(p))?
            }
            ClipboardItemKind::Text | ClipboardItemKind::Link => {
                write_text_to_clipboard(&item.text)?
            }
        };
        IGNORE_NEXT_SEQ.store(seq, Ordering::Release);
        if plain_text || item.kind == ClipboardItemKind::Image {
            use windows::Win32::UI::Input::KeyboardAndMouse::VK_V;
            std::thread::sleep(Duration::from_millis(60));
            crate::translator::automation::release_modifiers();
            crate::translator::automation::send_ctrl_combo(VK_V);
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn clipboard_translate_item(app: AppHandle, id: String) -> Result<(), String> {
    let text = {
        let guard = crate::utils::lock_recover(clipboard_cache());
        guard
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.text.clone())
            .unwrap_or_default()
    };
    if text.trim().is_empty() {
        return Err("No text to translate".to_string());
    }
    crate::translator::translate_text_direct(app, text);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(id: &str, text: &str, created_at: u64, pinned: bool) -> ClipboardItem {
        ClipboardItem {
            id: id.to_string(),
            kind: classify_text_kind(text),
            text: text.to_string(),
            preview: make_preview(text),
            image_path: None,
            image_data_url: None,
            pinned,
            created_at,
            hash: sha256_hex(text.as_bytes()),
        }
    }

    #[test]
    fn password_filter_blocks_secrets_and_generated_passwords() {
        assert!(is_likely_password_or_secret("P@ssw0rd!2026"));
        assert!(is_likely_password_or_secret("xK9#mP2$vL8q"));
        assert!(is_likely_password_or_secret("sk-1234567890abcdef1234"));
        assert!(is_likely_password_or_secret("ghp_aBcDeFgHiJkLmNoPqRsTuVwXyZ012345"));
        assert!(is_likely_password_or_secret(
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"
        ));
        assert!(is_likely_password_or_secret(
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----"
        ));
    }

    #[test]
    fn password_filter_allows_emails_urls_paths_and_normal_text() {
        assert!(!is_likely_password_or_secret("hello@zenith.dev"));
        assert!(!is_likely_password_or_secret("https://github.com/AbdulllrahmanDev/Zenith"));
        assert!(!is_likely_password_or_secret(r"C:\Users\ptdng\Documents\report.pdf"));
        assert!(!is_likely_password_or_secret("Meeting at 3pm in room 204!"));
        assert!(!is_likely_password_or_secret("السلام عليكم ورحمة الله"));
    }

    #[test]
    fn classify_kind_detects_links_and_text() {
        assert_eq!(classify_text_kind("https://example.com/abc"), ClipboardItemKind::Link);
        assert_eq!(classify_text_kind("http://localhost:1420"), ClipboardItemKind::Link);
        assert_eq!(classify_text_kind("see https://example.com"), ClipboardItemKind::Text);
    }

    #[test]
    fn upsert_deduplicates_preserves_pin_and_evicts_oldest_unpinned() {
        let mut items = vec![
            sample_item("1", "first", 100, false),
            sample_item("2", "pinned-note", 200, true),
            sample_item("3", "second", 300, false),
        ];

        // Re-copying "pinned-note" updates timestamp while preserving pinned=true.
        upsert_item(&mut items, sample_item("4", "pinned-note", 400, false), 2);
        assert_eq!(items.len(), 3);
        assert!(items[0].pinned);
        assert_eq!(items[0].text, "pinned-note");
        assert_eq!(items[0].created_at, 400);

        // Adding a 3rd unpinned item with max_unpinned=2 evicts the oldest unpinned ("first").
        upsert_item(&mut items, sample_item("5", "third", 500, false), 2);
        assert_eq!(items.len(), 3);
        assert!(items.iter().any(|i| i.text == "pinned-note"));
        assert!(items.iter().any(|i| i.text == "third"));
        assert!(items.iter().any(|i| i.text == "second"));
        assert!(!items.iter().any(|i| i.text == "first"));
    }

    #[test]
    fn clear_unpinned_preserves_pinned_items() {
        let mut items = vec![
            sample_item("1", "temp-1", 100, false),
            sample_item("2", "keep-me", 200, true),
            sample_item("3", "temp-2", 300, false),
            sample_item("4", "keep-me-too", 400, true),
        ];
        let removed = clear_unpinned_items(&mut items);
        assert!(removed.is_empty());
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|i| i.pinned));
        assert!(items.iter().any(|i| i.id == "2"));
        assert!(items.iter().any(|i| i.id == "4"));
    }
}
