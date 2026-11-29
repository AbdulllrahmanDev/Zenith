use crate::lan_drop::LanDropFileInput;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const LITTERBOX_ENDPOINT: &str = "https://litterbox.catbox.moe/resources/internals/api.php";
const CLOUDFLARED_WIN_URL: &str =
    "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe";
const MAX_UPLOAD_PAYLOAD_BYTES: usize = 200 * 1024 * 1024;
const TUNNEL_READY_TIMEOUT: Duration = Duration::from_secs(20);

static TUNNEL_CHILD: OnceLock<Mutex<Option<Child>>> = OnceLock::new();

fn tunnel_child_mutex() -> &'static Mutex<Option<Child>> {
    TUNNEL_CHILD.get_or_init(|| Mutex::new(None))
}

#[derive(Debug, Clone, Deserialize)]
pub struct OnlineShareInput {
    pub items: Vec<LanDropFileInput>,
    #[serde(default)]
    pub provider_override: Option<String>,
    #[serde(default)]
    pub lang: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OnlineShareResult {
    pub url: String,
    pub provider: String,
    pub is_live_tunnel: bool,
    pub local_url: Option<String>,
    pub expires_label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OnlineShareStatusEvent {
    pub stage: String,
    pub message: String,
}

fn emit_status(app: &AppHandle, stage: &str, message: &str) {
    let _ = app.emit(
        "online-share-status",
        OnlineShareStatusEvent {
            stage: stage.to_string(),
            message: message.to_string(),
        },
    );
}

pub fn stop_tunnel_process() {
    let child = {
        let mut guard = tunnel_child_mutex().lock().unwrap_or_else(|e| e.into_inner());
        guard.take()
    };
    if let Some(mut child) = child {
        let _ = child.kill();
        let _ = child.wait();
    }
}

pub fn shutdown() {
    stop_tunnel_process();
}

fn read_setting(app: &AppHandle, key: &str, default: &str) -> String {
    crate::utils::get_setting_str(app, key)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn normalize_provider(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "temp" | "temporary" | "litterbox" => "temp",
        "custom" | "webhook" => "custom",
        _ => "tunnel",
    }
}

fn normalize_temp_expiry(raw: &str) -> &'static str {
    match raw.trim() {
        "1h" => "1h",
        "12h" => "12h",
        "72h" => "72h",
        _ => "24h",
    }
}

fn cloudflared_data_path(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_data_dir().ok()?.join("tools");
    Some(dir.join("cloudflared.exe"))
}

fn find_cloudflared(app: &AppHandle) -> Option<PathBuf> {
    if let Some(path) = cloudflared_data_path(app) {
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(paths) = std::env::var("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join("cloudflared.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
            let candidate_no_ext = dir.join("cloudflared");
            if candidate_no_ext.is_file() {
                return Some(candidate_no_ext);
            }
        }
    }
    None
}

async fn ensure_cloudflared(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(existing) = find_cloudflared(app) {
        return Ok(existing);
    }
    let target = cloudflared_data_path(app)
        .ok_or_else(|| "Unable to resolve app data directory for cloudflared".to_string())?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create tools directory: {e}"))?;
    }

    emit_status(app, "downloading_tool", "Downloading Cloudflare Tunnel...");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let resp = client
        .get(CLOUDFLARED_WIN_URL)
        .header("User-Agent", "Zenith-Desktop")
        .send()
        .await
        .map_err(|e| format!("Failed to download cloudflared: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Failed to download cloudflared (HTTP {})",
            resp.status()
        ));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed to read cloudflared download: {e}"))?;

    if bytes.len() < 1024 * 1024 {
        return Err("Downloaded cloudflared binary looks incomplete".to_string());
    }

    let tmp = target.with_extension("exe.tmp");
    std::fs::write(&tmp, &bytes)
        .map_err(|e| format!("Failed to write temporary cloudflared binary: {e}"))?;
    std::fs::rename(&tmp, &target)
        .map_err(|e| format!("Failed to finalize cloudflared binary: {e}"))?;

    Ok(target)
}

pub fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let idx = line.find("https://")?;
    let tail = &line[idx..];
    let end = tail
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '|' | ')'))
        .unwrap_or(tail.len());
    let candidate = tail[..end].trim_end_matches('/');
    if candidate.contains(".trycloudflare.com") && candidate.len() > "https://.trycloudflare.com".len()
    {
        Some(candidate.to_string())
    } else {
        None
    }
}

pub fn build_multipart_body(
    boundary: &str,
    fields: &[(&str, &str)],
    file_field: &str,
    filename: &str,
    file_bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(file_bytes.len() + 512);
    for (name, value) in fields {
        let _ = write!(
            body,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        );
    }
    let safe_name = filename.replace(['"', '\r', '\n'], "_");
    let _ = write!(
        body,
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"{safe_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
    );
    body.extend_from_slice(file_bytes);
    let _ = write!(body, "\r\n--{boundary}--\r\n");
    body
}

pub fn parse_custom_headers(raw: &str) -> Vec<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('{') {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(trimmed)
        {
            return map
                .into_iter()
                .filter_map(|(k, v)| match v {
                    serde_json::Value::String(s) => Some((k, s)),
                    serde_json::Value::Number(n) => Some((k, n.to_string())),
                    serde_json::Value::Bool(b) => Some((k, b.to_string())),
                    _ => None,
                })
                .filter(|(k, _)| !k.trim().is_empty())
                .collect();
        }
    }

    trimmed
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (k, v) = line.split_once(':')?;
            let key = k.trim();
            let val = v.trim();
            if key.is_empty() {
                None
            } else {
                Some((key.to_string(), val.to_string()))
            }
        })
        .collect()
}

pub fn extract_url_from_response(body: &str, json_path: &str) -> Result<String, String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err("Empty response from upload endpoint".to_string());
    }

    if let Ok(json) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let path = json_path.trim();
        if !path.is_empty() {
            let mut cursor = &json;
            let mut found = true;
            for segment in path.split('.').filter(|s| !s.is_empty()) {
                if let Some(next) = cursor.get(segment) {
                    cursor = next;
                } else if let Ok(idx) = segment.parse::<usize>() {
                    if let Some(next) = cursor.get(idx) {
                        cursor = next;
                    } else {
                        found = false;
                        break;
                    }
                } else {
                    found = false;
                    break;
                }
            }
            if found {
                if let Some(url) = cursor.as_str() {
                    let u = url.trim();
                    if u.starts_with("http://") || u.starts_with("https://") {
                        return Ok(u.to_string());
                    }
                }
            }
        }

        for candidate_key in ["url", "link", "downloadUrl", "download_url"] {
            if let Some(u) = json.get(candidate_key).and_then(|v| v.as_str()) {
                let u = u.trim();
                if u.starts_with("http://") || u.starts_with("https://") {
                    return Ok(u.to_string());
                }
            }
        }

        if let Some(data) = json.get("data") {
            for candidate_key in ["url", "link"] {
                if let Some(u) = data.get(candidate_key).and_then(|v| v.as_str()) {
                    let u = u.trim();
                    if u.starts_with("http://") || u.starts_with("https://") {
                        return Ok(u.to_string());
                    }
                }
            }
        }

        return Err("JSON response did not contain a valid share URL".to_string());
    }

    if let Some(line) = trimmed
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("http://") || l.starts_with("https://"))
    {
        return Ok(line.to_string());
    }

    Err(format!(
        "Upload endpoint returned unexpected response: {}",
        trimmed.chars().take(120).collect::<String>()
    ))
}

fn make_boundary() -> String {
    let mut hasher = Sha256::new();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    hasher.update(now.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    let digest = hasher.finalize();
    let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("----ZenithBoundary{hex}")
}

fn ensure_txt_filename(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "snippet.txt".to_string()
    } else if Path::new(trimmed).extension().is_some() {
        trimmed.to_string()
    } else {
        format!("{trimmed}.txt")
    }
}

fn build_upload_payload(items: &[LanDropFileInput]) -> Result<(String, Vec<u8>), String> {
    if items.is_empty() {
        return Err("No items selected to share".to_string());
    }

    if items.len() == 1 {
        let item = &items[0];
        if let Some(ref raw_path) = item.path {
            let p = Path::new(raw_path);
            if !p.is_file() {
                return Err(format!("File not found: {raw_path}"));
            }
            let meta = std::fs::metadata(p).map_err(|e| format!("Failed to read file: {e}"))?;
            if meta.len() as usize > MAX_UPLOAD_PAYLOAD_BYTES {
                return Err("File exceeds 200 MB upload limit".to_string());
            }
            let bytes = std::fs::read(p).map_err(|e| format!("Failed to read file: {e}"))?;
            let filename = p
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(item.name.as_str())
                .to_string();
            return Ok((filename, bytes));
        }
        if let Some(ref text) = item.text {
            let bytes = text.as_bytes().to_vec();
            if bytes.len() > MAX_UPLOAD_PAYLOAD_BYTES {
                return Err("Text exceeds 200 MB upload limit".to_string());
            }
            return Ok((ensure_txt_filename(&item.name), bytes));
        }
        return Err("Item has neither file path nor text".to_string());
    }

    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buf);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut total_bytes: usize = 0;

        for (idx, item) in items.iter().enumerate() {
            if let Some(ref raw_path) = item.path {
                let p = Path::new(raw_path);
                if p.is_file() {
                    let bytes =
                        std::fs::read(p).map_err(|e| format!("Failed to read file: {e}"))?;
                    total_bytes = total_bytes.saturating_add(bytes.len());
                    if total_bytes > MAX_UPLOAD_PAYLOAD_BYTES {
                        return Err("Combined items exceed 200 MB upload limit".to_string());
                    }
                    let base = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("file");
                    let entry_name = format!("{}_{}", idx + 1, base);
                    zip.start_file(entry_name, options)
                        .map_err(|e| format!("Failed to add ZIP entry: {e}"))?;
                    zip.write_all(&bytes)
                        .map_err(|e| format!("Failed to write ZIP entry: {e}"))?;
                }
            } else if let Some(ref text) = item.text {
                let bytes = text.as_bytes();
                total_bytes = total_bytes.saturating_add(bytes.len());
                if total_bytes > MAX_UPLOAD_PAYLOAD_BYTES {
                    return Err("Combined items exceed 200 MB upload limit".to_string());
                }
                let entry_name = format!("{}_{}", idx + 1, ensure_txt_filename(&item.name));
                zip.start_file(entry_name, options)
                    .map_err(|e| format!("Failed to add ZIP entry: {e}"))?;
                zip.write_all(bytes)
                    .map_err(|e| format!("Failed to write ZIP entry: {e}"))?;
            }
        }

        zip.finish()
            .map_err(|e| format!("Failed to finalize ZIP archive: {e}"))?;
    }

    Ok(("zenith-share.zip".to_string(), buf.into_inner()))
}

async fn share_via_tunnel(
    app: AppHandle,
    items: Vec<LanDropFileInput>,
    lang: Option<String>,
) -> Result<OnlineShareResult, String> {
    if items.is_empty() {
        return Err("No items selected to share".to_string());
    }

    stop_tunnel_process();
    let binary = ensure_cloudflared(&app).await?;

    let session = crate::lan_drop::start_for_tunnel(app.clone(), items, lang)?;
    let local_target = format!("http://127.0.0.1:{}", session.port);

    emit_status(&app, "starting_tunnel", "Starting private tunnel...");

    let mut cmd = Command::new(&binary);
    cmd.args(["tunnel", "--url", &local_target, "--no-autoupdate"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch cloudflared: {e}"))?;

    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<String>();

    if let Some(err_stream) = stderr {
        std::thread::Builder::new()
            .name("zenith-cloudflared-stderr".to_string())
            .spawn(move || {
                let reader = BufReader::new(err_stream);
                for line in reader.lines().map_while(Result::ok) {
                    if let Some(url) = extract_trycloudflare_url(&line) {
                        let _ = tx.send(url);
                        break;
                    }
                }
            })
            .ok();
    }

    let deadline = Instant::now() + TUNNEL_READY_TIMEOUT;
    let mut public_base: Option<String> = None;

    while Instant::now() < deadline {
        if let Ok(url) = rx.recv_timeout(Duration::from_millis(120)) {
            public_base = Some(url);
            break;
        }
        if let Ok(Some(status)) = child.try_wait() {
            let _ = crate::lan_drop::lan_drop_stop();
            return Err(format!("cloudflared exited early ({status})"));
        }
    }

    let Some(base) = public_base else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = crate::lan_drop::lan_drop_stop();
        return Err("Timed out waiting for Cloudflare Tunnel URL".to_string());
    };

    {
        let mut guard = tunnel_child_mutex().lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(child);
    }

    let full_url = format!("{base}/{}", session.token);
    emit_status(&app, "ready", "Online share ready");

    Ok(OnlineShareResult {
        url: full_url,
        provider: "tunnel".to_string(),
        is_live_tunnel: true,
        local_url: Some(session.url),
        expires_label: "live".to_string(),
    })
}

async fn share_via_temp_upload(
    app: AppHandle,
    items: Vec<LanDropFileInput>,
) -> Result<OnlineShareResult, String> {
    let expiry = normalize_temp_expiry(&read_setting(&app, "zenith-share-temp-expiry", "24h"));
    emit_status(&app, "uploading", "Uploading temporary file...");

    let (filename, bytes) = build_upload_payload(&items)?;
    let boundary = make_boundary();
    let body = build_multipart_body(
        &boundary,
        &[("reqtype", "fileupload"), ("time", expiry)],
        "fileToUpload",
        &filename,
        &bytes,
    );

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let resp = client
        .post(LITTERBOX_ENDPOINT)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header("User-Agent", "Zenith-Desktop")
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Temporary upload failed: {e}"))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read upload response: {e}"))?;

    if !status.is_success() {
        return Err(format!("Temporary upload error (HTTP {status}): {text}"));
    }

    let url = text.trim().to_string();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(format!("Unexpected upload response: {url}"));
    }

    emit_status(&app, "ready", "Online share ready");

    Ok(OnlineShareResult {
        url,
        provider: "temp".to_string(),
        is_live_tunnel: false,
        local_url: None,
        expires_label: expiry.to_string(),
    })
}

async fn share_via_custom_webhook(
    app: AppHandle,
    items: Vec<LanDropFileInput>,
) -> Result<OnlineShareResult, String> {
    let endpoint = read_setting(&app, "zenith-share-custom-url", "");
    if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
        return Err("Custom upload URL must start with http:// or https://".to_string());
    }

    let field = read_setting(&app, "zenith-share-custom-field", "file");
    let headers_raw = read_setting(&app, "zenith-share-custom-headers", "");
    let json_path = read_setting(&app, "zenith-share-custom-json-path", "");

    emit_status(&app, "uploading", "Uploading to custom endpoint...");

    let (filename, bytes) = build_upload_payload(&items)?;
    let boundary = make_boundary();
    let body = build_multipart_body(&boundary, &[], &field, &filename, &bytes);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let mut req = client
        .post(&endpoint)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header("User-Agent", "Zenith-Desktop");

    for (k, v) in parse_custom_headers(&headers_raw) {
        req = req.header(&k, &v);
    }

    let resp = req
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Custom upload failed: {e}"))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read custom endpoint response: {e}"))?;

    if !status.is_success() {
        return Err(format!("Custom upload error (HTTP {status}): {text}"));
    }

    let url = extract_url_from_response(&text, &json_path)?;
    emit_status(&app, "ready", "Online share ready");

    Ok(OnlineShareResult {
        url,
        provider: "custom".to_string(),
        is_live_tunnel: false,
        local_url: None,
        expires_label: "custom".to_string(),
    })
}

#[tauri::command]
pub async fn online_share_items(
    app: AppHandle,
    input: OnlineShareInput,
) -> Result<OnlineShareResult, String> {
    let provider_raw = input
        .provider_override
        .unwrap_or_else(|| read_setting(&app, "zenith-share-provider", "tunnel"));
    match normalize_provider(&provider_raw) {
        "temp" => share_via_temp_upload(app, input.items).await,
        "custom" => share_via_custom_webhook(app, input.items).await,
        _ => share_via_tunnel(app, input.items, input.lang).await,
    }
}

#[tauri::command]
pub fn online_share_stop_tunnel() -> Result<(), String> {
    stop_tunnel_process();
    let _ = crate::lan_drop::lan_drop_stop();
    Ok(())
}

#[tauri::command]
pub fn online_share_check_cloudflared(app: AppHandle) -> bool {
    find_cloudflared(&app).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_trycloudflare_url_from_stderr() {
        let line = "2026-11-29T18:00:00Z INF |  https://quiet-river-1234.trycloudflare.com                                  |";
        assert_eq!(
            extract_trycloudflare_url(line).as_deref(),
            Some("https://quiet-river-1234.trycloudflare.com")
        );
        assert_eq!(extract_trycloudflare_url("https://example.com"), None);
    }

    #[test]
    fn builds_multipart_body_with_fields_and_file() {
        let body = build_multipart_body(
            "bound123",
            &[("reqtype", "fileupload"), ("time", "24h")],
            "fileToUpload",
            "hello.txt",
            b"abc",
        );
        let text = String::from_utf8(body).unwrap();
        assert!(text.contains("--bound123\r\nContent-Disposition: form-data; name=\"reqtype\"\r\n\r\nfileupload\r\n"));
        assert!(text.contains("name=\"fileToUpload\"; filename=\"hello.txt\""));
        assert!(text.contains("\r\n\r\nabc\r\n--bound123--\r\n"));
    }

    #[test]
    fn parses_custom_headers_json_and_lines() {
        let json_headers = parse_custom_headers(r#"{"Authorization": "Bearer tok", "X-Num": 42}"#);
        assert_eq!(json_headers.len(), 2);
        assert!(json_headers.contains(&("Authorization".to_string(), "Bearer tok".to_string())));
        assert!(json_headers.contains(&("X-Num".to_string(), "42".to_string())));

        let line_headers = parse_custom_headers("Authorization: Bearer abc\n# comment\nX-Custom: val");
        assert_eq!(
            line_headers,
            vec![
                ("Authorization".to_string(), "Bearer abc".to_string()),
                ("X-Custom".to_string(), "val".to_string()),
            ]
        );
    }

    #[test]
    fn extracts_url_from_json_path_fallback_and_plain_text() {
        let nested = r#"{"ok":true,"data":{"files":[{"url":"https://cdn.example.com/a.png"}]}}"#;
        assert_eq!(
            extract_url_from_response(nested, "data.files.0.url").unwrap(),
            "https://cdn.example.com/a.png"
        );

        let fallback = r#"{"url":"https://paste.example.com/xyz"}"#;
        assert_eq!(
            extract_url_from_response(fallback, "").unwrap(),
            "https://paste.example.com/xyz"
        );

        assert_eq!(
            extract_url_from_response("https://files.example.com/123\n", "").unwrap(),
            "https://files.example.com/123"
        );

        assert!(extract_url_from_response("error: unauthorized", "").is_err());
    }
}
