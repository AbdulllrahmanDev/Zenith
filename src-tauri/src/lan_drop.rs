use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const SESSION_TTL_SECS: u64 = 300;
const MAX_UPLOAD_BYTES: u64 = 200 * 1024 * 1024; // 200 MiB
const MAX_HEADER_BYTES: usize = 32 * 1024;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct LanDropFileInput {
    pub path: Option<String>,
    pub name: String,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LanDropSessionInfo {
    pub url: String,
    pub ip: String,
    pub port: u16,
    pub token: String,
    pub file_count: usize,
    pub expires_in_secs: u64,
    pub connected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LanDropReceivedPayload {
    pub path: String,
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
enum SharedEntryKind {
    File { path: PathBuf, size: u64 },
    Text { content: String },
}

#[derive(Debug, Clone)]
struct SharedEntry {
    name: String,
    kind: SharedEntryKind,
}

struct ActiveSession {
    info: LanDropSessionInfo,
    stop: Arc<AtomicBool>,
    expires_at: Instant,
    connected: Arc<AtomicBool>,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

static ACTIVE_SESSION: OnceLock<Mutex<Option<ActiveSession>>> = OnceLock::new();
static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(1);

fn session_mutex() -> &'static Mutex<Option<ActiveSession>> {
    ACTIVE_SESSION.get_or_init(|| Mutex::new(None))
}

fn stop_inner() {
    crate::online_share::stop_tunnel_process();
    let prev = {
        let mut guard = session_mutex().lock().unwrap_or_else(|e| e.into_inner());
        guard.take()
    };
    if let Some(mut sess) = prev {
        sess.stop.store(true, Ordering::Release);
        if let Some(handle) = sess.join_handle.take() {
            let _ = handle.join();
        }
    }
}

pub fn shutdown() {
    stop_inner();
}

fn detect_lan_ipv4() -> Result<Ipv4Addr, String> {
    let socket = UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("Failed to open UDP socket for LAN detection: {e}"))?;
    for target in ["192.0.2.1:80", "8.8.8.8:80"] {
        if socket.connect(target).is_ok() {
            if let Ok(local) = socket.local_addr() {
                if let std::net::IpAddr::V4(v4) = local.ip() {
                    if !v4.is_loopback() && !v4.is_unspecified() {
                        return Ok(v4);
                    }
                }
            }
        }
    }
    Err("No active Wi-Fi or LAN network detected".to_string())
}

fn generate_token() -> String {
    let mut hasher = Sha256::new();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    hasher.update(now.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(seq.to_le_bytes());
    let digest = hasher.finalize();
    digest[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

fn build_entries(items: Vec<LanDropFileInput>) -> Vec<SharedEntry> {
    let mut entries = Vec::new();
    for item in items {
        if let Some(raw_path) = item.path {
            let p = Path::new(&raw_path);
            if p.is_file() {
                if let Ok(meta) = std::fs::metadata(p) {
                    let name = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| item.name.clone());
                    entries.push(SharedEntry {
                        name,
                        kind: SharedEntryKind::File {
                            path: p.to_path_buf(),
                            size: meta.len(),
                        },
                    });
                }
            }
        } else if let Some(text) = item.text {
            let name = if item.name.trim().is_empty() {
                "snippet.txt".to_string()
            } else {
                item.name
            };
            entries.push(SharedEntry {
                name,
                kind: SharedEntryKind::Text { content: text },
            });
        }
    }
    entries
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn sanitize_upload_filename(raw: &str) -> String {
    let decoded = percent_decode(raw.trim());
    let base = decoded
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches('.');
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 32 => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "phone-upload.bin".to_string()
    } else if trimmed.chars().count() > 140 {
        let mut s: String = trimmed.chars().take(140).collect();
        if s.trim().is_empty() {
            s = "phone-upload.bin".to_string();
        }
        s
    } else {
        trimmed.to_string()
    }
}

pub fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn unique_upload_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(filename);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("upload");
    let ext = path.extension().and_then(|s| s.to_str());
    for idx in 1..=9999 {
        let name = match ext {
            Some(e) if !e.is_empty() => format!("{stem}_{idx}.{e}"),
            _ => format!("{stem}_{idx}"),
        };
        let next = dir.join(name);
        if !next.exists() {
            return next;
        }
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    dir.join(format!("{ts}_{filename}"))
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn render_mobile_page(token: &str, entries: &[SharedEntry], lang: &str) -> String {
    let is_ar = lang == "ar";
    let dir = if is_ar { "rtl" } else { "ltr" };
    let title = if is_ar {
        "Zenith — مشاركة سريعة"
    } else {
        "Zenith — LAN Drop"
    };
    let count_badge = if is_ar {
        format!("{} ملف", entries.len())
    } else if entries.len() == 1 {
        "1 item".to_string()
    } else {
        format!("{} items", entries.len())
    };
    let shared_heading = if is_ar {
        "الملفات المشتركة"
    } else {
        "Shared from PC"
    };
    let upload_heading = if is_ar {
        "إرسال إلى الرف"
    } else {
        "Send to PC Shelf"
    };
    let upload_btn = if is_ar {
        "اختر ملفات أو أسقطها هنا"
    } else {
        "Choose files or drop them here"
    };
    let upload_hint = if is_ar {
        "الحد الأقصى 200 MB لكل ملف"
    } else {
        "Up to 200 MB per file"
    };
    let download_lbl = if is_ar { "تنزيل" } else { "Download" };
    let download_all_lbl = if is_ar {
        "تحميل الكل"
    } else {
        "Download all"
    };
    let copy_lbl = if is_ar { "نسخ" } else { "Copy" };
    let copied_lbl = if is_ar { "تم النسخ" } else { "Copied" };
    let empty_lbl = if is_ar {
        "لا توجد ملفات مشتركة حالياً — يمكنك إرسال ملفات من هاتفك بالأسفل"
    } else {
        "No shared files yet — send files from your phone below"
    };
    let retry_lbl = if is_ar { "إعادة" } else { "Retry" };
    let sent_lbl = if is_ar { "تم الإرسال" } else { "Sent" };
    let upload_err_lbl = if is_ar { "فشل الرفع" } else { "Failed" };

    fn file_icon_for_name(name: &str) -> &'static str {
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ico" | "heic" | "avif" => {
                r#"<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/></svg>"#
            }
            "pdf" => {
                r#"<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M9 15h6"/><path d="M9 11h2"/></svg>"#
            }
            "mp4" | "mkv" | "mov" | "webm" | "avi" => {
                r#"<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m16 13 5.223 3.482a.5.5 0 0 0 .777-.416V7.87a.5.5 0 0 0-.752-.432L16 10.5"/><rect x="2" y="6" width="14" height="12" rx="2"/></svg>"#
            }
            "mp3" | "wav" | "flac" | "ogg" | "m4a" => {
                r#"<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>"#
            }
            "zip" | "rar" | "7z" | "tar" | "gz" => {
                r#"<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/></svg>"#
            }
            "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "csv" | "json" => {
                r#"<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/></svg>"#
            }
            _ => {
                r#"<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="18" cy="5" r="3"/><circle cx="6" cy="12" r="3"/><circle cx="18" cy="19" r="3"/><line x1="8.59" x2="15.42" y1="13.51" y2="17.49"/><line x1="15.41" x2="8.59" y1="6.51" y2="10.49"/></svg>"#
            }
        }
    }
    let dl_svg = r#"<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/></svg>"#;
    let copy_svg = r#"<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"#;
    let text_svg = r#"<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M17 6.1H3"/><path d="M21 12.1H3"/><path d="M15.1 18H3"/></svg>"#;

    let mut items_html = String::new();
    if entries.is_empty() {
        items_html.push_str(&format!("<div class=\"empty\">{empty_lbl}</div>"));
    } else {
        items_html.push_str("<div class=\"list\">");
        for (idx, entry) in entries.iter().enumerate() {
            let safe_name = html_escape(&entry.name);
            match &entry.kind {
                SharedEntryKind::File { size, .. } => {
                    let sz = format_bytes(*size);
                    let icon_svg = file_icon_for_name(&entry.name);
                    items_html.push_str(&format!(
                        "<div class=\"row\"><div class=\"row-icon\">{icon_svg}</div><div class=\"meta\"><div class=\"name\" dir=\"auto\">{safe_name}</div><div class=\"size\" dir=\"ltr\">{sz}</div></div><a class=\"btn\" href=\"/{token}/file/{idx}\" download>{dl_svg}<span>{download_lbl}</span></a></div>"
                    ));
                }
                SharedEntryKind::Text { content } => {
                    let safe_text = html_escape(content);
                    items_html.push_str(&format!(
                        "<div class=\"row row-text\"><div class=\"row-icon\">{text_svg}</div><div class=\"meta\"><div class=\"name\" dir=\"auto\">{safe_name}</div><pre class=\"snippet\" id=\"txt-{idx}\" dir=\"auto\">{safe_text}</pre></div><button class=\"btn btn-subtle\" type=\"button\" onclick=\"copyText({idx}, this)\">{copy_svg}<span>{copy_lbl}</span></button></div>"
                    ));
                }
            }
        }
        items_html.push_str("</div>");
    }

    let shared_header = if entries.len() >= 2 {
        format!(
            "<div class=\"sec-head\"><h2 class=\"sec-title\">{shared_heading}</h2><div class=\"dl-actions\"><a class=\"dl-all-btn dl-zip-btn\" href=\"/{token}/all.zip\" download=\"zenith-files.zip\"><span>ZIP</span></a><button type=\"button\" class=\"dl-all-btn\" onclick=\"downloadAllFiles(this)\">{dl_svg}<span>{download_all_lbl}</span></button></div></div>"
        )
    } else {
        format!("<h2 class=\"sec-title\">{shared_heading}</h2>")
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="{lang}" dir="{dir}">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover" />
<title>{title}</title>
<style>
  :root {{
    color-scheme: light;
    --bg: #f5f7fb;
    --surface: #ffffff;
    --surface-hover: #f1f5f9;
    --border: rgba(15, 23, 42, 0.09);
    --text: #0f172a;
    --muted: #64748b;
    --accent: #0f172a;
    --accent-hover: #1e293b;
    --accent-fg: #ffffff;
    --drop-border: rgba(15, 23, 42, 0.28);
    --drop-hover-bg: rgba(15, 23, 42, 0.05);
    --ok: #16a34a;
    --err: #dc2626;
    --icon-bg: rgba(15, 23, 42, 0.055);
    --snippet-bg: #f8fafc;
    --bar-bg: rgba(15, 23, 42, 0.08);
    --card-shadow: 0 1px 3px rgba(15, 23, 42, 0.05);
    --err-bg: rgba(220, 38, 38, 0.09);
    --err-text: #b91c1c;
    --subtle-btn-bg: rgba(15, 23, 42, 0.05);
    --subtle-btn-hover: rgba(15, 23, 42, 0.1);
  }}
  :root[data-theme="dark"] {{
    color-scheme: dark;
    --bg: #040406;
    --surface: #0b0c10;
    --surface-hover: #14161e;
    --border: rgba(255, 255, 255, 0.14);
    --text: #ffffff;
    --muted: #cbd5e1;
    --accent: #ffffff;
    --accent-hover: #e2e8f0;
    --accent-fg: #090b10;
    --drop-border: rgba(255, 255, 255, 0.28);
    --drop-hover-bg: rgba(255, 255, 255, 0.07);
    --ok: #22c55e;
    --err: #f87171;
    --icon-bg: rgba(255, 255, 255, 0.09);
    --snippet-bg: rgba(255, 255, 255, 0.04);
    --bar-bg: rgba(255, 255, 255, 0.14);
    --card-shadow: none;
    --err-bg: rgba(239, 68, 68, 0.15);
    --err-text: #fecaca;
    --subtle-btn-bg: rgba(255, 255, 255, 0.12);
    --subtle-btn-hover: rgba(255, 255, 255, 0.2);
  }}
  * {{ box-sizing: border-box; -webkit-tap-highlight-color: transparent; }}
  ::selection {{ background: var(--accent); color: var(--accent-fg); }}
  body {{
    margin: 0;
    min-height: 100dvh;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    background: var(--bg);
    color: var(--text);
    padding: max(16px, env(safe-area-inset-top)) 16px max(24px, env(safe-area-inset-bottom));
    line-height: 1.5;
  }}
  .wrap {{ max-width: 520px; margin: 0 auto; }}
  .topbar {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding-bottom: 14px;
    border-bottom: 1px solid var(--border);
  }}
  .brand {{ display: flex; align-items: center; gap: 10px; }}
  .brand-mark {{
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text);
    flex-shrink: 0;
  }}
  .brand-title {{ font-size: 1.2rem; font-weight: 700; letter-spacing: -0.02em; margin: 0; }}
  .topbar-actions {{ display: flex; align-items: center; gap: 8px; }}
  .theme-btn {{
    width: 32px;
    height: 32px;
    border-radius: 999px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    box-shadow: var(--card-shadow);
    transition: background 150ms ease, color 150ms ease;
  }}
  .theme-btn:hover {{ background: var(--surface-hover); color: var(--text); }}
  .theme-btn:focus-visible {{ outline: 2px solid var(--accent); outline-offset: 2px; }}
  .count-pill {{
    font-size: 0.78rem;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--muted);
    background: var(--surface);
    border: 1px solid var(--border);
    padding: 4px 10px;
    border-radius: 999px;
    box-shadow: var(--card-shadow);
  }}
  .sec-head {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin: 24px 0 10px;
  }}
  .sec-head .sec-title {{ margin: 0; }}
  .dl-actions {{ display: flex; align-items: center; gap: 6px; }}
  .dl-all-btn {{
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 12px;
    border-radius: 999px;
    border: none;
    background: var(--accent);
    color: var(--accent-fg);
    text-decoration: none;
    font-size: 0.78rem;
    font-weight: 600;
    cursor: pointer;
    transition: background 150ms ease, transform 120ms ease;
  }}
  .dl-zip-btn {{
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--text);
  }}
  .dl-all-btn:hover {{ background: var(--accent-hover); }}
  .dl-zip-btn:hover {{ background: var(--accent-hover); border-color: var(--accent-hover); color: var(--accent-fg); }}
  .dl-all-btn:active {{ transform: scale(0.97); }}
  .dl-all-btn:focus-visible {{ outline: 2px solid var(--accent); outline-offset: 2px; }}
  .sec-title {{
    margin: 24px 0 10px;
    font-size: 0.85rem;
    font-weight: 600;
    color: var(--muted);
  }}
  .list {{
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 16px;
    overflow: hidden;
    box-shadow: var(--card-shadow);
  }}
  .row {{
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 14px;
    border-top: 1px solid var(--border);
    transition: background 150ms ease;
  }}
  .row:first-child {{ border-top: none; }}
  .row:hover {{ background: var(--surface-hover); }}
  .row-text {{ align-items: flex-start; }}
  .row-icon {{
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: var(--icon-bg);
    color: var(--muted);
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }}
  .meta {{ min-width: 0; flex: 1; display: flex; flex-direction: column; align-items: flex-start; }}
  .name {{ max-width: 100%; font-size: 0.9rem; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }}
  .size {{ font-size: 0.78rem; color: var(--muted); font-variant-numeric: tabular-nums; margin-top: 2px; display: inline-block; }}
  .snippet {{
    margin: 6px 0 0;
    font-size: 0.8rem;
    color: var(--text);
    white-space: pre-wrap;
    word-break: break-word;
    max-height: 110px;
    overflow: auto;
    background: var(--snippet-bg);
    border: 1px solid var(--border);
    padding: 8px 10px;
    border-radius: 10px;
  }}
  .btn {{
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 38px;
    padding: 0 13px;
    border-radius: 10px;
    border: none;
    background: var(--accent);
    color: var(--accent-fg);
    text-decoration: none;
    font-size: 0.82rem;
    font-weight: 600;
    cursor: pointer;
    flex-shrink: 0;
    transition: background 150ms ease, transform 120ms ease;
  }}
  .btn:hover {{ background: var(--accent-hover); }}
  .btn:active {{ transform: scale(0.97); }}
  .btn:focus-visible, .dropzone:focus-within, .retry-btn:focus-visible {{
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }}
  .btn-subtle {{
    background: var(--subtle-btn-bg);
    border: 1px solid var(--border);
    color: var(--text);
  }}
  .btn-subtle:hover {{ background: var(--subtle-btn-hover); }}
  .empty {{
    padding: 18px 14px;
    border-radius: 14px;
    background: var(--surface);
    border: 1px solid var(--border);
    font-size: 0.84rem;
    color: var(--muted);
    text-align: center;
  }}
  .dropzone {{
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    width: 100%;
    padding: 22px 16px;
    border-radius: 16px;
    border: 1.5px dashed var(--drop-border);
    background: var(--surface);
    color: var(--text);
    cursor: pointer;
    text-align: center;
    transition: border-color 150ms ease, background 150ms ease;
  }}
  .dropzone:hover, .dropzone.is-drag {{
    border-color: var(--accent);
    background: var(--drop-hover-bg);
  }}
  .drop-icon {{ color: var(--accent); margin-bottom: 2px; }}
  .drop-title {{ font-size: 0.92rem; font-weight: 600; }}
  .drop-hint {{ font-size: 0.76rem; color: var(--muted); }}
  input[type=file] {{ position: absolute; width: 1px; height: 1px; opacity: 0; pointer-events: none; }}
  .queue {{ margin-top: 12px; display: flex; flex-direction: column; gap: 8px; }}
  .q-item {{
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 10px 12px;
  }}
  .q-top {{ display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 0.82rem; }}
  .q-name {{ font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }}
  .q-state {{ font-variant-numeric: tabular-nums; color: var(--muted); flex-shrink: 0; font-size: 0.78rem; }}
  .q-state.ok {{ color: var(--ok); font-weight: 600; }}
  .q-state.err {{ color: var(--err); font-weight: 600; }}
  .q-bar {{ margin-top: 8px; height: 4px; border-radius: 999px; background: var(--bar-bg); overflow: hidden; }}
  .q-fill {{ height: 100%; width: 0%; background: var(--accent); transition: width 120ms linear; }}
  .q-fill.ok {{ background: var(--ok); }}
  .q-fill.err {{ background: var(--err); }}
  .q-err-row {{ margin-top: 8px; display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 0.76rem; color: var(--err-text); background: var(--err-bg); padding: 6px 9px; border-radius: 8px; }}
  .retry-btn {{ background: var(--subtle-btn-bg); border: 1px solid var(--border); color: var(--text); border-radius: 6px; padding: 4px 9px; font-size: 0.75rem; font-weight: 600; cursor: pointer; }}
  @media (prefers-reduced-motion: reduce) {{
    *, *::before, *::after {{ transition: none !important; }}
  }}
</style>
</head>
<body>
<div class="wrap">
  <header class="topbar">
    <div class="brand">
      <div class="brand-mark" aria-hidden="true">
        <svg width="30" height="30" viewBox="430 60 120 120" fill="none"><path d="M543.74 120.00 L528.00 135.74 L528.00 158.00 L505.74 158.00 L490.00 173.74 L474.26 158.00 L452.00 158.00 L452.00 135.74 L436.26 120.00 L452.00 104.26 L452.00 82.00 L474.26 82.00 L490.00 66.26 L505.74 82.00 L528.00 82.00 L528.00 104.26 Z M467 114 a7 7 0 1 0 14 0 a7 7 0 1 0 -14 0 Z M499 114 a7 7 0 1 0 14 0 a7 7 0 1 0 -14 0 Z" fill="currentColor" fill-rule="evenodd"/><path d="M543.74 120.00 L528.00 135.74 L528.00 158.00 L505.74 158.00 L490.00 173.74 L474.26 158.00 L452.00 158.00 L452.00 135.74 L436.26 120.00 L452.00 104.26 L452.00 82.00 L474.26 82.00 L490.00 66.26 L505.74 82.00 L528.00 82.00 L528.00 104.26 Z" fill="none" stroke="currentColor" stroke-width="6" stroke-linejoin="round"/></svg>
      </div>
      <h1 class="brand-title">Zenith</h1>
    </div>
    <div class="topbar-actions">
      <span class="count-pill">{count_badge}</span>
      <button type="button" class="theme-btn" id="themeBtn" aria-label="Toggle theme">
        <svg id="themeIcon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>
      </button>
    </div>
  </header>

  {shared_header}
  {items_html}

  <h2 class="sec-title">{upload_heading}</h2>
  <label class="dropzone" id="dropzone">
    <span class="drop-icon" aria-hidden="true">
      <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="17 8 12 3 7 8"/><line x1="12" x2="12" y1="3" y2="15"/></svg>
    </span>
    <span class="drop-title">{upload_btn}</span>
    <span class="drop-hint">{upload_hint}</span>
    <input type="file" id="picker" multiple />
  </label>
  <div class="queue" id="queue"></div>
</div>
<script>
(function() {{
  const root = document.documentElement;
  const saved = localStorage.getItem('zenith-lan-theme') || 'light';
  const apply = (mode) => {{
    root.dataset.theme = mode;
    localStorage.setItem('zenith-lan-theme', mode);
    const icon = document.getElementById('themeIcon');
    if (icon) {{
      icon.innerHTML = mode === 'dark'
        ? '<circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/>'
        : '<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/>';
    }}
  }};
  apply(saved);
  const btn = document.getElementById('themeBtn');
  if (btn) btn.addEventListener('click', () => apply(root.dataset.theme === 'dark' ? 'light' : 'dark'));
}})();
function downloadAllFiles(btn) {{
  const links = Array.from(document.querySelectorAll('.list a.btn[download]'));
  if (!links.length) return;
  const span = btn.querySelector('span');
  const orig = span ? span.textContent : '';
  btn.disabled = true;
  let i = 0;
  const next = () => {{
    if (i >= links.length) {{
      if (span) span.textContent = orig;
      btn.disabled = false;
      return;
    }}
    if (span) span.textContent = (i + 1) + '/' + links.length;
    const a = document.createElement('a');
    a.href = links[i].href;
    a.download = '';
    document.body.appendChild(a);
    a.click();
    a.remove();
    i++;
    setTimeout(next, 350);
  }};
  next();
}}
function copyText(idx, btn) {{
  const el = document.getElementById('txt-' + idx);
  if (!el) return;
  navigator.clipboard.writeText(el.textContent || '').then(() => {{
    const span = btn.querySelector('span');
    const old = span ? span.textContent : btn.textContent;
    if (span) span.textContent = '{copied_lbl}'; else btn.textContent = '{copied_lbl}';
    setTimeout(() => {{ if (span) span.textContent = old; else btn.textContent = old; }}, 1400);
  }});
}}

const queueEl = document.getElementById('queue');
const dropzone = document.getElementById('dropzone');
const picker = document.getElementById('picker');

function uploadFile(file) {{
  const row = document.createElement('div');
  row.className = 'q-item';
  const top = document.createElement('div');
  top.className = 'q-top';
  const nameEl = document.createElement('span');
  nameEl.className = 'q-name';
  nameEl.dir = 'auto';
  nameEl.textContent = file.name;
  const stateEl = document.createElement('span');
  stateEl.className = 'q-state';
  stateEl.textContent = '0%';
  top.appendChild(nameEl);
  top.appendChild(stateEl);

  const bar = document.createElement('div');
  bar.className = 'q-bar';
  const fill = document.createElement('div');
  fill.className = 'q-fill';
  bar.appendChild(fill);

  row.appendChild(top);
  row.appendChild(bar);
  queueEl.prepend(row);

  const send = () => {{
    const prevErr = row.querySelector('.q-err-row');
    if (prevErr) prevErr.remove();
    stateEl.className = 'q-state';
    stateEl.textContent = '0%';
    fill.className = 'q-fill';
    fill.style.width = '0%';

    const xhr = new XMLHttpRequest();
    xhr.open('POST', '/{token}/upload', true);
    xhr.setRequestHeader('X-Filename', encodeURIComponent(file.name));
    xhr.upload.onprogress = (ev) => {{
      if (ev.lengthComputable && ev.total > 0) {{
        const pct = Math.min(100, Math.round((ev.loaded / ev.total) * 100));
        fill.style.width = pct + '%';
        stateEl.textContent = pct + '%';
      }}
    }};
    xhr.onload = () => {{
      if (xhr.status >= 200 && xhr.status < 300) {{
        fill.style.width = '100%';
        fill.className = 'q-fill ok';
        stateEl.className = 'q-state ok';
        stateEl.textContent = '{sent_lbl}';
      }} else {{
        showFail('HTTP ' + xhr.status);
      }}
    }};
    xhr.onerror = () => showFail('{upload_err_lbl}');
    xhr.ontimeout = () => showFail('Timeout');
    xhr.send(file);
  }};

  const showFail = (reason) => {{
    fill.className = 'q-fill err';
    stateEl.className = 'q-state err';
    stateEl.textContent = '{upload_err_lbl}';
    const errRow = document.createElement('div');
    errRow.className = 'q-err-row';
    const msg = document.createElement('span');
    msg.textContent = reason;
    const retry = document.createElement('button');
    retry.type = 'button';
    retry.className = 'retry-btn';
    retry.textContent = '{retry_lbl}';
    retry.onclick = send;
    errRow.appendChild(msg);
    errRow.appendChild(retry);
    row.appendChild(errRow);
  }};

  send();
}}

function handleFiles(fileList) {{
  for (const file of Array.from(fileList || [])) {{
    uploadFile(file);
  }}
}}

picker.addEventListener('change', (e) => {{
  handleFiles(e.target.files);
  e.target.value = '';
}});
dropzone.addEventListener('dragover', (e) => {{
  e.preventDefault();
  dropzone.classList.add('is-drag');
}});
dropzone.addEventListener('dragleave', () => dropzone.classList.remove('is-drag'));
dropzone.addEventListener('drop', (e) => {{
  e.preventDefault();
  dropzone.classList.remove('is-drag');
  handleFiles(e.dataTransfer && e.dataTransfer.files);
}});
</script>
</body>
</html>"#
    )
}

fn handle_client(
    mut stream: TcpStream,
    token: &str,
    entries: &[SharedEntry],
    lang: &str,
    app: Option<&AppHandle>,
    connected: Option<&Arc<AtomicBool>>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));

    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("");
    let target = raw_target.split('?').next().unwrap_or("");

    let mut headers: HashMap<String, String> = HashMap::new();
    let mut header_bytes = request_line.len();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap_or(0);
        if n == 0 {
            break;
        }
        header_bytes += n;
        if header_bytes > MAX_HEADER_BYTES {
            let _ = write_http_response(
                &mut stream,
                "431 Request Header Fields Too Large",
                "text/plain",
                b"Headers too large",
            );
            return;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let prefix = format!("/{token}");
    if target != prefix && !target.starts_with(&format!("{prefix}/")) {
        let _ = write_http_response(&mut stream, "404 Not Found", "text/plain", b"Not Found");
        return;
    }

    if let Some(flag) = connected {
        if !flag.swap(true, Ordering::AcqRel) {
            if let Some(app_handle) = app {
                let _ = app_handle.emit("lan-drop-connected", ());
            }
        }
    }

    let sub_path = &target[prefix.len()..];
    if method == "GET" && (sub_path.is_empty() || sub_path == "/") {
        let html = render_mobile_page(token, entries, lang);
        let _ = write_http_response(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            html.as_bytes(),
        );
        return;
    }

    if method == "GET" && sub_path == "/all.zip" {
        if entries.is_empty() {
            let _ = write_http_response(&mut stream, "404 Not Found", "text/plain", b"No files");
            return;
        }
        let zip_dir = std::env::temp_dir().join("zenith-lan-drop");
        if std::fs::create_dir_all(&zip_dir).is_err() {
            let _ = write_http_response(
                &mut stream,
                "500 Internal Server Error",
                "text/plain",
                b"Storage error",
            );
            return;
        }
        let zip_path = unique_upload_path(&zip_dir, "zenith-bundle.zip");
        let build_ok = (|| -> std::io::Result<()> {
            let out = File::create(&zip_path)?;
            let mut zw = zip::ZipWriter::new(out);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            let mut used_names: HashMap<String, usize> = HashMap::new();
            for (idx, entry) in entries.iter().enumerate() {
                let base_name = if entry.name.trim().is_empty() {
                    format!("item_{idx}")
                } else {
                    entry.name.replace(['/', '\\'], "_")
                };
                let count = used_names.entry(base_name.clone()).or_insert(0);
                *count += 1;
                let entry_name = if *count == 1 {
                    base_name
                } else {
                    format!("{}_{}", *count, base_name)
                };
                match &entry.kind {
                    SharedEntryKind::File { path, .. } => {
                        if let Ok(mut src) = File::open(path) {
                            zw.start_file(&entry_name, opts)
                                .map_err(std::io::Error::other)?;
                            std::io::copy(&mut src, &mut zw)?;
                        }
                    }
                    SharedEntryKind::Text { content } => {
                        let txt_name = if entry_name.to_ascii_lowercase().ends_with(".txt") {
                            entry_name
                        } else {
                            format!("{entry_name}.txt")
                        };
                        zw.start_file(&txt_name, opts)
                            .map_err(std::io::Error::other)?;
                        zw.write_all(content.as_bytes())?;
                    }
                }
            }
            let mut f = zw.finish().map_err(std::io::Error::other)?;
            f.flush()?;
            Ok(())
        })();

        if build_ok.is_err() {
            let _ = std::fs::remove_file(&zip_path);
            let _ = write_http_response(
                &mut stream,
                "500 Internal Server Error",
                "text/plain",
                b"Zip creation failed",
            );
            return;
        }

        if let Ok(meta) = std::fs::metadata(&zip_path) {
            if let Ok(mut file) = File::open(&zip_path) {
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Disposition: attachment; filename=\"zenith-files.zip\"\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    meta.len()
                );
                if stream.write_all(header.as_bytes()).is_ok() {
                    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
                    while let Ok(n) = file.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        if stream.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                    let _ = stream.flush();
                    if let Some(app) = app {
                        let _ = app.emit(
                            "lan-drop-downloaded",
                            serde_json::json!({ "name": "zenith-files.zip" }),
                        );
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&zip_path);
        return;
    }

    if method == "GET" && sub_path.starts_with("/file/") {
        let idx_str = &sub_path["/file/".len()..];
        let Ok(idx) = idx_str.parse::<usize>() else {
            let _ = write_http_response(&mut stream, "400 Bad Request", "text/plain", b"Bad index");
            return;
        };
        let Some(entry) = entries.get(idx) else {
            let _ = write_http_response(&mut stream, "404 Not Found", "text/plain", b"Not Found");
            return;
        };

        match &entry.kind {
            SharedEntryKind::File { path, size } => {
                let Ok(mut file) = File::open(path) else {
                    let _ = write_http_response(
                        &mut stream,
                        "404 Not Found",
                        "text/plain",
                        b"File unavailable",
                    );
                    return;
                };
                let safe_disp = entry.name.replace('"', "_");
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{safe_disp}\"\r\nContent-Length: {size}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
                );
                if stream.write_all(header.as_bytes()).is_err() {
                    return;
                }
                let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
                loop {
                    match file.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if stream.write_all(&buf[..n]).is_err() {
                                return;
                            }
                        }
                        Err(_) => return,
                    }
                }
                let _ = stream.flush();
                if let Some(app) = app {
                    let _ = app.emit(
                        "lan-drop-downloaded",
                        serde_json::json!({ "name": entry.name }),
                    );
                }
            }
            SharedEntryKind::Text { content } => {
                let _ = write_http_response(
                    &mut stream,
                    "200 OK",
                    "text/plain; charset=utf-8",
                    content.as_bytes(),
                );
                if let Some(app) = app {
                    let _ = app.emit(
                        "lan-drop-downloaded",
                        serde_json::json!({ "name": entry.name }),
                    );
                }
            }
        }
        return;
    }

    if method == "POST" && sub_path == "/upload" {
        if headers
            .get("expect")
            .map(|v| v.eq_ignore_ascii_case("100-continue"))
            .unwrap_or(false)
        {
            let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
            let _ = stream.flush();
        }
        let Some(content_len) = headers
            .get("content-length")
            .and_then(|v| v.parse::<u64>().ok())
        else {
            let _ = write_http_response(
                &mut stream,
                "411 Length Required",
                "text/plain",
                b"Missing Content-Length",
            );
            return;
        };
        if content_len > MAX_UPLOAD_BYTES {
            let _ = write_http_response(
                &mut stream,
                "413 Payload Too Large",
                "text/plain",
                b"File too large",
            );
            return;
        }

        let raw_name = headers
            .get("x-filename")
            .map(String::as_str)
            .unwrap_or("phone-upload.bin");
        let filename = sanitize_upload_filename(raw_name);
        let upload_dir = received_upload_dir();
        if std::fs::create_dir_all(&upload_dir).is_err() {
            let _ = write_http_response(
                &mut stream,
                "500 Internal Server Error",
                "text/plain",
                b"Storage error",
            );
            return;
        }
        let dest = unique_upload_path(&upload_dir, &filename);
        let Ok(mut out_file) = File::create(&dest) else {
            let _ = write_http_response(
                &mut stream,
                "500 Internal Server Error",
                "text/plain",
                b"File create error",
            );
            return;
        };

        let mut remaining = content_len;
        let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
        while remaining > 0 {
            let to_read = (remaining as usize).min(buf.len());
            match reader.read(&mut buf[..to_read]) {
                Ok(0) => {
                    let _ = std::fs::remove_file(&dest);
                    let _ = write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        "text/plain",
                        b"Truncated upload",
                    );
                    return;
                }
                Ok(n) => {
                    if out_file.write_all(&buf[..n]).is_err() {
                        let _ = std::fs::remove_file(&dest);
                        let _ = write_http_response(
                            &mut stream,
                            "500 Internal Server Error",
                            "text/plain",
                            b"Write error",
                        );
                        return;
                    }
                    remaining -= n as u64;
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    let _ = std::fs::remove_file(&dest);
                    return;
                }
            }
        }
        let _ = out_file.flush();

        if let Some(app) = app {
            let _ = app.emit(
                "lan-drop-received",
                LanDropReceivedPayload {
                    path: dest.to_string_lossy().into_owned(),
                    name: filename.clone(),
                    size: content_len,
                },
            );
        }
        let ok_json = serde_json::json!({ "ok": true, "name": filename }).to_string();
        let _ = write_http_response(
            &mut stream,
            "200 OK",
            "application/json",
            ok_json.as_bytes(),
        );
        return;
    }

    let _ = write_http_response(&mut stream, "404 Not Found", "text/plain", b"Not Found");
}

#[tauri::command]
pub fn lan_drop_start(
    app: AppHandle,
    items: Vec<LanDropFileInput>,
    lang: Option<String>,
) -> Result<LanDropSessionInfo, String> {
    start_session(app, items, lang, false)
}

pub(crate) fn start_for_tunnel(
    app: AppHandle,
    items: Vec<LanDropFileInput>,
    lang: Option<String>,
) -> Result<LanDropSessionInfo, String> {
    start_session(app, items, lang, true)
}

fn start_session(
    app: AppHandle,
    items: Vec<LanDropFileInput>,
    lang: Option<String>,
    allow_localhost_fallback: bool,
) -> Result<LanDropSessionInfo, String> {
    stop_inner();

    let ip = match detect_lan_ipv4() {
        Ok(addr) => addr,
        Err(err) => {
            if allow_localhost_fallback {
                Ipv4Addr::LOCALHOST
            } else {
                return Err(err);
            }
        }
    };
    let listener = TcpListener::bind("0.0.0.0:0")
        .map_err(|e| format!("Failed to bind LAN Drop server: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Failed to configure non-blocking listener: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed to read bound port: {e}"))?
        .port();

    let token = generate_token();
    let entries = Arc::new(build_entries(items));
    let lang = lang.unwrap_or_else(|| "en".to_string());
    let url = format!("http://{ip}:{port}/{token}");

    let info = LanDropSessionInfo {
        url,
        ip: ip.to_string(),
        port,
        token: token.clone(),
        file_count: entries.len(),
        expires_in_secs: SESSION_TTL_SECS,
        connected: false,
    };

    let stop = Arc::new(AtomicBool::new(false));
    let connected = Arc::new(AtomicBool::new(false));
    let expires_at = Instant::now() + Duration::from_secs(SESSION_TTL_SECS);
    let stop_thread = stop.clone();
    let connected_thread = connected.clone();
    let token_thread = token.clone();
    let entries_thread = entries.clone();
    let app_thread = app.clone();

    let join_handle = std::thread::Builder::new()
        .name("zenith-lan-drop".to_string())
        .spawn(move || {
            loop {
                if stop_thread.load(Ordering::Acquire) {
                    break;
                }
                if !connected_thread.load(Ordering::Acquire) && Instant::now() >= expires_at {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        let t = token_thread.clone();
                        let e = entries_thread.clone();
                        let l = lang.clone();
                        let a = app_thread.clone();
                        let c = connected_thread.clone();
                        std::thread::spawn(move || {
                            handle_client(stream, &t, &e, &l, Some(&a), Some(&c));
                        });
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    Err(_) => break,
                }
            }
            if !stop_thread.load(Ordering::Acquire) {
                if let Ok(mut guard) = session_mutex().lock() {
                    if let Some(ref active) = *guard {
                        if Arc::ptr_eq(&active.stop, &stop_thread) {
                            *guard = None;
                        }
                    }
                }
                let _ = app_thread.emit("lan-drop-closed", ());
            }
        })
        .map_err(|e| format!("Failed to spawn LAN Drop server thread: {e}"))?;

    let mut guard = session_mutex().lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(ActiveSession {
        info: info.clone(),
        stop,
        expires_at,
        connected,
        join_handle: Some(join_handle),
    });

    Ok(info)
}

#[tauri::command]
pub fn lan_drop_stop() -> Result<(), String> {
    stop_inner();
    Ok(())
}

#[tauri::command]
pub fn lan_drop_status() -> Option<LanDropSessionInfo> {
    let guard = session_mutex().lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().map(|s| {
        let is_connected = s.connected.load(Ordering::Acquire);
        let mut info = s.info.clone();
        info.connected = is_connected;
        info.expires_in_secs = if is_connected {
            0
        } else {
            s.expires_at
                .saturating_duration_since(Instant::now())
                .as_secs()
        };
        info
    })
}

fn received_upload_dir() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let downloads = PathBuf::from(profile).join("Downloads");
        if downloads.is_dir() {
            return downloads.join("Zenith Drop");
        }
    }
    std::env::temp_dir().join("zenith-lan-drop")
}

#[tauri::command]
pub fn lan_drop_reveal(path: String) -> Result<(), String> {
    let target = PathBuf::from(&path);
    if !target.exists() {
        return Err("File not found".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let arg = format!("/select,\"{}\"", target.to_string_lossy());
        std::process::Command::new("explorer.exe")
            .raw_arg(&arg)
            .spawn()
            .map_err(|e| format!("Failed to open Explorer: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_upload_filenames() {
        assert_eq!(sanitize_upload_filename("photo.jpg"), "photo.jpg");
        assert_eq!(
            sanitize_upload_filename("../../etc/passwd"),
            "passwd"
        );
        assert_eq!(
            sanitize_upload_filename("C:\\Users\\test\\my:file?.png"),
            "my_file_.png"
        );
        assert_eq!(sanitize_upload_filename(".."), "phone-upload.bin");
        assert_eq!(
            sanitize_upload_filename("hello%20world.pdf"),
            "hello world.pdf"
        );
    }

    #[test]
    fn escapes_html_and_decodes_percent() {
        assert_eq!(
            html_escape("<script>\"a&b'</script>"),
            "&lt;script&gt;&quot;a&amp;b&#39;&lt;/script&gt;"
        );
        assert_eq!(percent_decode("a%20b%2Bc"), "a b+c");
    }

    #[test]
    fn loopback_http_roundtrip_serves_and_rejects_bad_token() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let entries = vec![SharedEntry {
            name: "note.txt".to_string(),
            kind: SharedEntryKind::Text {
                content: "hello zenith".to_string(),
            },
        }];

        let handle = std::thread::spawn(move || {
            for _ in 0..3 {
                let (stream, _) = listener.accept().unwrap();
                handle_client(stream, "tok123", &entries, "en", None, None);
            }
        });

        let mut s1 = TcpStream::connect(addr).unwrap();
        s1.write_all(b"GET /wrong HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut r1 = String::new();
        s1.read_to_string(&mut r1).unwrap();
        assert!(r1.starts_with("HTTP/1.1 404 Not Found"));

        let mut s2 = TcpStream::connect(addr).unwrap();
        s2.write_all(b"GET /tok123 HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut r2 = String::new();
        s2.read_to_string(&mut r2).unwrap();
        assert!(r2.starts_with("HTTP/1.1 200 OK"));
        assert!(r2.contains("hello zenith"));

        let mut s3 = TcpStream::connect(addr).unwrap();
        s3.write_all(b"GET /tok123/file/0 HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut r3 = String::new();
        s3.read_to_string(&mut r3).unwrap();
        assert!(r3.starts_with("HTTP/1.1 200 OK"));
        assert!(r3.ends_with("hello zenith"));

        handle.join().unwrap();
    }

    #[test]
    fn nonblocking_listener_handles_multipacket_upload() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let entries: Vec<SharedEntry> = Vec::new();
        let upload_name = format!("test_upload_{}.bin", std::process::id());
        let expected_path = received_upload_dir().join(&upload_name);
        let _ = std::fs::remove_file(&expected_path);

        let handle = std::thread::spawn(move || {
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        handle_client(stream, "tok123", &entries, "en", None, None);
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(e) => panic!("accept failed: {e}"),
                }
            }
        });

        let payload = vec![0xABu8; 128 * 1024];
        let mut client = TcpStream::connect(addr).unwrap();
        let req_head = format!(
            "POST /tok123/upload HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nX-Filename: {}\r\n\r\n",
            payload.len(),
            upload_name
        );
        client.write_all(req_head.as_bytes()).unwrap();
        client.flush().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        client.write_all(&payload).unwrap();
        client.flush().unwrap();

        let mut resp = String::new();
        client.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "resp={resp}");
        assert!(resp.contains("\"ok\":true"));

        handle.join().unwrap();
        let saved = std::fs::read(&expected_path).unwrap();
        assert_eq!(saved.len(), payload.len());
        let _ = std::fs::remove_file(&expected_path);
    }

    #[test]
    fn all_zip_bundles_multiple_entries() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let entries = vec![
            SharedEntry {
                name: "one.txt".to_string(),
                kind: SharedEntryKind::Text {
                    content: "first".to_string(),
                },
            },
            SharedEntry {
                name: "two.txt".to_string(),
                kind: SharedEntryKind::Text {
                    content: "second".to_string(),
                },
            },
        ];

        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_client(stream, "tok123", &entries, "en", None, None);
        });

        let mut client = TcpStream::connect(addr).unwrap();
        client
            .write_all(b"GET /tok123/all.zip HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut resp = Vec::new();
        client.read_to_end(&mut resp).unwrap();
        let split = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&resp[..split]);
        assert!(head.starts_with("HTTP/1.1 200 OK"), "head={head}");
        assert!(head.contains("Content-Type: application/zip"));
        assert!(resp[split + 4..].starts_with(b"PK\x03\x04"));
        handle.join().unwrap();
    }
}
