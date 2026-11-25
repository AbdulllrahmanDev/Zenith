use super::ole_drop::get_converter_drag_config;
use super::resolve_converter_paths;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::AppHandle;
use tokio::io::AsyncWriteExt;

pub(crate) const MAX_URL_UNITS: usize = 1 << 15;
pub(crate) const MAX_CF_HTML_BYTES: usize = 44 * 1024 * 1024;
pub(crate) const MAX_DATA_URI_UNITS: usize = 22 * 1024 * 1024;
const MAX_BROWSER_DATA_URI_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const MAX_BROWSER_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;
const MAX_BROWSER_REDIRECTS: usize = 5;
const MAX_SAFE_DOWNLOAD_STEM_CHARS: usize = 120;
const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Zenith-Converter/1.0";

const BLOCKED_BROWSER_EXTENSIONS: &[&str] = &[
    "exe", "dll", "bat", "cmd", "msi", "scr", "vbs", "ps1", "hta", "lnk",
];

const DYNAMIC_BROWSER_ENDPOINT_EXTENSIONS: &[&str] = &[
    "php", "aspx", "asp", "jsp", "cgi", "ashx", "axd", "do", "action", "pl", "cfm", "fcgi",
    "shtml", "xhtml",
];

const BROWSER_IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jpe", "jfif", "webp", "gif", "bmp", "dib", "ico", "cur", "tif",
    "tiff", "avif", "heic", "heif", "hif", "jxl", "svg", "svgz", "apng", "tga", "psd", "raw",
    "dng", "exr", "hdr", "dds", "qoi", "xcf", "jp2", "j2k",
];

const BROWSER_EXPLICIT_FILE_EXTENSIONS: &[&str] = &[
    // Images
    "png", "jpg", "jpeg", "jpe", "jfif", "webp", "gif", "bmp", "dib", "ico", "cur", "tif",
    "tiff", "avif", "heic", "heif", "hif", "jxl", "svg", "svgz", "apng", "tga", "psd", "raw",
    "dng", "exr", "hdr", "dds", "qoi", "xcf", "jp2", "j2k", // Documents & PDF
    "pdf", "doc", "docx", "docm", "dotx", "dot", "odt", "fodt", "rtf", "xls", "xlsx", "xlsm",
    "ods", "csv", "tsv", "ppt", "pptx", "pptm", "ppsx", "odp", "key", "hwp", "hwpx", "eml",
    "msg", // Text & Data (explicitly excludes html/htm/xhtml/php/asp/jsp)
    "txt", "log", "md", "markdown", "rst", "tex", "latex", "json", "jsonl", "ndjson", "yaml",
    "yml", "toml", "xml", "ini", "sql", // Ebooks
    "epub", "mobi", "azw3", "fb2", "djvu", "cbz", "cbr", // Video
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "ts", "m2ts", "3gp", "ogv",
    // Audio & Subtitles
    "mp3", "wav", "flac", "ogg", "oga", "opus", "m4a", "aac", "wma", "aiff", "aif", "alac",
    "amr", "mid", "midi", "srt", "vtt", "ass", "ssa", "sub", // Archives
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "iso",
    // Vector / CAD / Fonts / 3D / Geo
    "eps", "ps", "ai", "emf", "wmf", "dxf", "dwg", "ttf", "otf", "woff", "woff2", "eot", "stl",
    "obj", "glb", "gltf", "fbx", "ply", "dae", "3ds", "geojson", "gpx", "kml", "kmz",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum BrowserDragSource {
    ImageDataUri {
        mime: String,
        raw_uri: String,
        suggested_name: String,
    },
    RemoteImageUrl {
        url: String,
        suggested_name: String,
    },
    RemoteFileUrl {
        url: String,
        suggested_name: String,
    },
}

pub(crate) fn is_supported_drag_url(candidate: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("http://") && trimmed.len() > "http://".len())
        || (lower.starts_with("https://") && trimmed.len() > "https://".len())
        || (lower.starts_with("file://") && trimmed.len() > "file://".len())
        || (lower.starts_with("ftp://") && trimmed.len() > "ftp://".len())
}

pub(crate) fn parse_url_lines(raw: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if is_supported_drag_url(trimmed) && !urls.iter().any(|u| u == trimmed) {
            urls.push(trimmed.to_string());
        }
    }
    urls
}

pub(crate) fn is_blocked_executable_ext(ext: &str) -> bool {
    let clean = ext
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .to_ascii_lowercase();
    BLOCKED_BROWSER_EXTENSIONS.contains(&clean.as_str())
}

fn is_dynamic_endpoint_ext(ext: &str) -> bool {
    let clean = ext
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .to_ascii_lowercase();
    DYNAMIC_BROWSER_ENDPOINT_EXTENSIONS.contains(&clean.as_str())
}

fn strip_extension_if_matches(name: &str, ext_to_strip: &str) -> String {
    let trimmed = name.trim().trim_end_matches(['.', ' ']);
    if let Some(dot) = trimmed.rfind('.') {
        let candidate = &trimmed[dot + 1..];
        if candidate.eq_ignore_ascii_case(ext_to_strip) {
            let stem = trimmed[..dot].trim_end_matches(['.', ' ']);
            if !stem.is_empty() {
                return stem.to_string();
            }
        }
    }
    trimmed.to_string()
}

pub fn resolve_browser_download_filename(
    disposition_name: Option<&str>,
    url_name: Option<&str>,
    url_ext: Option<&str>,
    content_type: Option<&str>,
    magic_head: &[u8],
) -> Result<String, String> {
    let cd_ext = disposition_name.and_then(extract_extension_from_name);
    if cd_ext.as_deref().is_some_and(is_blocked_executable_ext)
        || url_ext.is_some_and(is_blocked_executable_ext)
    {
        return Err(
            "BLOCKED_FILE_TYPE: Executable files from browsers cannot be converted".to_string(),
        );
    }

    let inferred_ext = if let Some(ext) = cd_ext.as_deref() {
        ext.to_string()
    } else if let Some(ext) = url_ext.filter(|e| {
        !is_dynamic_endpoint_ext(e) && BROWSER_EXPLICIT_FILE_EXTENSIONS.contains(e)
    }) {
        ext.to_string()
    } else {
        content_type
            .and_then(mime_to_extension)
            .or_else(|| infer_extension_from_magic_bytes(magic_head))
            .map(str::to_string)
            .or_else(|| {
                url_ext
                    .filter(|e| !is_dynamic_endpoint_ext(e))
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "bin".to_string())
    };

    if is_blocked_executable_ext(&inferred_ext) {
        return Err(
            "BLOCKED_FILE_TYPE: Executable files from browsers cannot be converted".to_string(),
        );
    }

    let raw_name = if let Some(cd) = disposition_name {
        cd.to_string()
    } else if let Some(uname) = url_name {
        if let Some(uext) = url_ext {
            if !uext.eq_ignore_ascii_case(&inferred_ext) {
                strip_extension_if_matches(uname, uext)
            } else {
                uname.to_string()
            }
        } else {
            uname.to_string()
        }
    } else {
        "browser_asset".to_string()
    };

    let final_filename = sanitize_download_filename(&raw_name, &inferred_ext);
    if extract_extension_from_name(&final_filename)
        .as_deref()
        .is_some_and(is_blocked_executable_ext)
    {
        return Err(
            "BLOCKED_FILE_TYPE: Executable files from browsers cannot be converted".to_string(),
        );
    }

    Ok(final_filename)
}

fn is_windows_reserved_device_name(name: &str) -> bool {
    let trimmed = name.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return false;
    }
    let upper = trimmed.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn sanitize_download_filename(raw_name: &str, fallback_ext: &str) -> String {
    let clean_fallback_ext: String = fallback_ext
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(16)
        .collect::<String>()
        .to_ascii_lowercase();

    let last_segment = raw_name
        .trim()
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or("");

    let mut sanitized: String = last_segment
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()
            {
                '_'
            } else {
                c
            }
        })
        .collect();

    while sanitized.contains("..") {
        sanitized = sanitized.replace("..", "_");
    }

    let trimmed = sanitized.trim_matches(|c: char| c.is_whitespace() || c == '.');

    let (raw_stem, chosen_ext) = if let Some(dot_idx) = trimmed.rfind('.') {
        let candidate_stem = &trimmed[..dot_idx];
        let candidate_ext = &trimmed[dot_idx + 1..];
        if !candidate_ext.is_empty()
            && candidate_ext.len() <= 16
            && candidate_ext.chars().all(|c| c.is_ascii_alphanumeric())
        {
            (candidate_stem, candidate_ext.to_ascii_lowercase())
        } else {
            (trimmed, clean_fallback_ext)
        }
    } else {
        (trimmed, clean_fallback_ext)
    };

    let mut stem = raw_stem
        .trim_matches(|c: char| c.is_whitespace() || c == '.')
        .to_string();
    if stem.is_empty() {
        stem = "download".to_string();
    }

    if stem.chars().count() > MAX_SAFE_DOWNLOAD_STEM_CHARS {
        stem = stem
            .chars()
            .take(MAX_SAFE_DOWNLOAD_STEM_CHARS)
            .collect::<String>()
            .trim_matches(|c: char| c.is_whitespace() || c == '.')
            .to_string();
        if stem.is_empty() {
            stem = "download".to_string();
        }
    }

    let first_dot_prefix = stem.split('.').next().unwrap_or(&stem);
    if is_windows_reserved_device_name(&stem) || is_windows_reserved_device_name(first_dot_prefix) {
        stem = format!("_{stem}");
        if stem.chars().count() > MAX_SAFE_DOWNLOAD_STEM_CHARS {
            stem = stem.chars().take(MAX_SAFE_DOWNLOAD_STEM_CHARS).collect();
        }
    }

    if chosen_ext.is_empty() {
        stem
    } else {
        format!("{stem}.{chosen_ext}")
    }
}

pub fn is_local_network_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let [a, b, c, _d] = v4.octets();
            a == 0 // 0.0.0.0/8 ("this" network)
                || a == 10 // 10.0.0.0/8 (RFC 1918)
                || (a == 100 && (b & 0b1100_0000) == 64) // 100.64.0.0/10 (CGNAT)
                || a == 127 // 127.0.0.0/8 (loopback)
                || (a == 169 && b == 254) // 169.254.0.0/16 (link-local / cloud metadata)
                || (a == 172 && (16..=31).contains(&b)) // 172.16.0.0/12 (RFC 1918)
                || (a == 192 && b == 0 && c == 0) // 192.0.0.0/24 (IETF protocol assignments)
                || (a == 192 && b == 168) // 192.168.0.0/16 (RFC 1918)
                || (a == 198 && (b == 18 || b == 19)) // 198.18.0.0/15 (benchmarking)
                || a >= 224 // >= 224.0.0.0 (multicast, reserved, broadcast)
        }
        std::net::IpAddr::V6(v6) => {
            if v6.is_unspecified() || v6.is_loopback() || v6.is_multicast() {
                return true;
            }
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return is_local_network_ip(std::net::IpAddr::V4(mapped_v4));
            }
            let seg = v6.segments();
            // ULA fc00::/7
            if (seg[0] & 0xfe00) == 0xfc00 {
                return true;
            }
            // Link-local fe80::/10
            if (seg[0] & 0xffc0) == 0xfe80 {
                return true;
            }
            // Deprecated site-local fec0::/10
            if (seg[0] & 0xffc0) == 0xfec0 {
                return true;
            }
            // IPv4-compatible ::/96
            if seg[0..6] == [0; 6] {
                let v4 = std::net::Ipv4Addr::new(
                    (seg[6] >> 8) as u8,
                    (seg[6] & 0xff) as u8,
                    (seg[7] >> 8) as u8,
                    (seg[7] & 0xff) as u8,
                );
                return is_local_network_ip(std::net::IpAddr::V4(v4));
            }
            // IPv4-translated ::ffff:0:0:0/96
            if seg[0..4] == [0; 4] && seg[4] == 0xffff && seg[5] == 0 {
                let v4 = std::net::Ipv4Addr::new(
                    (seg[6] >> 8) as u8,
                    (seg[6] & 0xff) as u8,
                    (seg[7] >> 8) as u8,
                    (seg[7] & 0xff) as u8,
                );
                return is_local_network_ip(std::net::IpAddr::V4(v4));
            }
            // NAT64 well-known prefix 64:ff9b::/96 -> inspect embedded IPv4
            if seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2..6] == [0; 4] {
                let v4 = std::net::Ipv4Addr::new(
                    (seg[6] >> 8) as u8,
                    (seg[6] & 0xff) as u8,
                    (seg[7] >> 8) as u8,
                    (seg[7] & 0xff) as u8,
                );
                return is_local_network_ip(std::net::IpAddr::V4(v4));
            }
            // NAT64 local-use prefix 64:ff9b:1::/48
            if seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2] == 0x0001 {
                return true;
            }
            // 6to4 2002::/16 -> inspect embedded IPv4
            if seg[0] == 0x2002 {
                let v4 = std::net::Ipv4Addr::new(
                    (seg[1] >> 8) as u8,
                    (seg[1] & 0xff) as u8,
                    (seg[2] >> 8) as u8,
                    (seg[2] & 0xff) as u8,
                );
                return is_local_network_ip(std::net::IpAddr::V4(v4));
            }
            // Teredo 2001:0000::/32 -> inspect server and inverted client IPv4
            if seg[0] == 0x2001 && seg[1] == 0 {
                let server_v4 = std::net::Ipv4Addr::new(
                    (seg[2] >> 8) as u8,
                    (seg[2] & 0xff) as u8,
                    (seg[3] >> 8) as u8,
                    (seg[3] & 0xff) as u8,
                );
                let client_v4 = std::net::Ipv4Addr::new(
                    (!seg[6] >> 8) as u8,
                    (!seg[6] & 0xff) as u8,
                    (!seg[7] >> 8) as u8,
                    (!seg[7] & 0xff) as u8,
                );
                return is_local_network_ip(std::net::IpAddr::V4(server_v4))
                    || is_local_network_ip(std::net::IpAddr::V4(client_v4));
            }
            false
        }
    }
}

pub fn is_local_hostname(host: &str) -> bool {
    let trimmed = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.contains('%') {
        return true;
    }
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        return is_local_network_ip(ip);
    }
    if matches!(
        trimmed.as_str(),
        "localhost" | "local" | "home.arpa" | "internal" | "localdomain" | "lan" | "intranet"
    ) || trimmed.ends_with(".localhost")
        || trimmed.ends_with(".local")
        || trimmed.ends_with(".home.arpa")
        || trimmed.ends_with(".internal")
        || trimmed.ends_with(".localdomain")
        || trimmed.ends_with(".lan")
        || trimmed.ends_with(".intranet")
    {
        return true;
    }
    if !trimmed.contains('.') {
        return true;
    }
    if let Some(last_label) = trimmed.rsplit('.').next() {
        if last_label.chars().all(|c| c.is_ascii_digit()) || last_label.starts_with("0x") {
            return true;
        }
    }
    false
}

fn percent_decode_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h1 = (bytes[i + 1] as char).to_digit(16);
            let h2 = (bytes[i + 2] as char).to_digit(16);
            if let (Some(a), Some(b)) = (h1, h2) {
                out.push(((a << 4) | b) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn extract_extension_from_name(name: &str) -> Option<String> {
    let cleaned = name.trim().trim_end_matches(['.', ' ']);
    let dot = cleaned.rfind('.')?;
    let ext = &cleaned[dot + 1..];
    if !ext.is_empty() && ext.len() <= 16 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        Some(ext.to_ascii_lowercase())
    } else {
        None
    }
}

fn extract_url_filename_and_ext(url: &tauri::Url) -> (Option<String>, Option<String>) {
    let raw_seg = url
        .path_segments()
        .and_then(|mut segs| segs.rfind(|s| !s.is_empty()))
        .map(percent_decode_lossy)
        .filter(|s| !s.trim().is_empty());
    let ext = raw_seg
        .as_deref()
        .and_then(extract_extension_from_name);
    (raw_seg, ext)
}

fn has_blocked_executable_in_url(url: &tauri::Url) -> bool {
    let (_, ext) = extract_url_filename_and_ext(url);
    if ext.as_deref().is_some_and(is_blocked_executable_ext) {
        return true;
    }
    for (k, v) in url.query_pairs() {
        let key_lower = k.to_ascii_lowercase();
        if matches!(
            key_lower.as_str(),
            "filename" | "file" | "download" | "name" | "attachment"
        ) && extract_extension_from_name(&v)
            .as_deref()
            .is_some_and(is_blocked_executable_ext)
        {
            return true;
        }
    }
    false
}

fn mime_to_extension(mime: &str) -> Option<&'static str> {
    let essence = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match essence.as_str() {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" | "image/pjpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/bmp" | "image/x-ms-bmp" => Some("bmp"),
        "image/x-icon" | "image/vnd.microsoft.icon" => Some("ico"),
        "image/tiff" => Some("tiff"),
        "image/avif" => Some("avif"),
        "image/heic" => Some("heic"),
        "image/heif" => Some("heif"),
        "image/jxl" => Some("jxl"),
        "image/svg+xml" => Some("svg"),
        "application/pdf" => Some("pdf"),
        "application/msword" => Some("doc"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/vnd.ms-excel" => Some("xls"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.ms-powerpoint" => Some("ppt"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        "text/plain" => Some("txt"),
        "text/markdown" => Some("md"),
        "text/csv" => Some("csv"),
        "application/json" => Some("json"),
        "application/xml" | "text/xml" => Some("xml"),
        "application/epub+zip" => Some("epub"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "video/quicktime" => Some("mov"),
        "video/x-matroska" => Some("mkv"),
        "video/x-msvideo" => Some("avi"),
        "audio/mpeg" | "audio/mp3" => Some("mp3"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => Some("wav"),
        "audio/flac" => Some("flac"),
        "audio/ogg" => Some("ogg"),
        "audio/mp4" => Some("m4a"),
        "application/zip" | "application/x-zip-compressed" => Some("zip"),
        "application/x-7z-compressed" => Some("7z"),
        "application/x-tar" => Some("tar"),
        "application/gzip" | "application/x-gzip" => Some("gz"),
        _ => None,
    }
}

fn is_blocked_executable_mime(mime: &str) -> bool {
    let essence = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(
        essence.as_str(),
        "application/x-msdownload"
            | "application/x-msdos-program"
            | "application/x-dosexec"
            | "application/x-msi"
            | "application/vnd.microsoft.portable-executable"
            | "application/x-bat"
            | "application/x-powershell"
            | "application/x-ms-shortcut"
            | "text/vbscript"
    )
}

fn is_html_mime(mime: &str) -> bool {
    let essence = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(essence.as_str(), "text/html" | "application/xhtml+xml")
}

pub(crate) fn is_executable_magic_bytes(bytes: &[u8]) -> bool {
    bytes.starts_with(b"MZ") || bytes.starts_with(b"\x7fELF")
}

pub(crate) fn infer_extension_from_magic_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("gif");
    }
    if bytes.starts_with(b"BM") {
        return Some("bmp");
    }
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("ico");
    }
    if bytes.starts_with(b"II*\x00") || bytes.starts_with(b"MM\x00*") {
        return Some("tiff");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if brand == b"avif" || brand == b"avis" {
            return Some("avif");
        }
        if matches!(brand, b"heic" | b"heix" | b"hevc" | b"mif1" | b"msf1") {
            return Some("heic");
        }
        if matches!(brand, b"M4A " | b"M4B ") {
            return Some("m4a");
        }
        if brand == b"qt  " {
            return Some("mov");
        }
        if matches!(brand, b"isom" | b"iso2" | b"mp41" | b"mp42" | b"M4V ") {
            return Some("mp4");
        }
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("pdf");
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return Some("zip");
    }
    if bytes.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        return Some("7z");
    }
    if bytes.starts_with(&[0x52, 0x61, 0x72, 0x21, 0x1A, 0x07]) {
        return Some("rar");
    }
    if bytes.starts_with(&[0x1F, 0x8B, 0x08]) {
        return Some("gz");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return Some("wav");
    }
    if bytes.starts_with(b"fLaC") {
        return Some("flac");
    }
    if bytes.starts_with(b"OggS") {
        return Some("ogg");
    }
    if bytes.starts_with(b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0)
    {
        return Some("mp3");
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some("mkv");
    }
    let trimmed_text = String::from_utf8_lossy(bytes);
    let trimmed_start = trimmed_text.trim_start();
    if trimmed_start.starts_with("<svg") || trimmed_start.starts_with("<?xml") && trimmed_start.contains("<svg") {
        return Some("svg");
    }
    None
}

fn parse_data_image_uri(raw: &str) -> Option<(String, Vec<u8>, &'static str)> {
    use base64::Engine;

    let trimmed = raw.trim();
    if trimmed.len() < "data:image/".len()
        || !trimmed[..5].eq_ignore_ascii_case("data:")
    {
        return None;
    }
    let rest = &trimmed[5..];
    let comma = rest.find(',')?;
    let meta = &rest[..comma];
    let payload = &rest[comma + 1..];

    let mut parts = meta.split(';');
    let mime = parts.next()?.trim().to_ascii_lowercase();
    if !mime.starts_with("image/") {
        return None;
    }
    let ext = mime_to_extension(&mime)?;
    let is_base64 = parts.any(|p| p.trim().eq_ignore_ascii_case("base64"));
    if !is_base64 {
        return None;
    }

    // Cap raw base64 characters generously to cover 32 MiB binary before decoding.
    let max_b64_len = (MAX_BROWSER_DATA_URI_BYTES / 3 + 2) * 4 + 4096;
    if payload.len() > max_b64_len {
        return None;
    }
    let compact: String = payload.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if compact.is_empty() {
        return None;
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .ok()
        .or_else(|| base64::engine::general_purpose::URL_SAFE.decode(compact.as_bytes()).ok())?;

    if decoded.is_empty() || decoded.len() > MAX_BROWSER_DATA_URI_BYTES {
        return None;
    }
    if is_executable_magic_bytes(&decoded) {
        return None;
    }
    Some((mime, decoded, ext))
}

fn parse_data_image_header(raw: &str) -> Option<(String, &'static str)> {
    let trimmed = raw.trim();
    if trimmed.len() < "data:image/".len() || !trimmed[..5].eq_ignore_ascii_case("data:") {
        return None;
    }
    let rest = &trimmed[5..];
    let comma = rest.find(',')?;
    let meta = &rest[..comma];
    let payload = &rest[comma + 1..];
    if payload.trim().is_empty() {
        return None;
    }
    let mut parts = meta.split(';');
    let mime = parts.next()?.trim().to_ascii_lowercase();
    if !mime.starts_with("image/") {
        return None;
    }
    let ext = mime_to_extension(&mime)?;
    let is_base64 = parts.any(|p| p.trim().eq_ignore_ascii_case("base64"));
    if !is_base64 {
        return None;
    }
    Some((mime, ext))
}

fn html_unescape(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(semi) = after[..after.len().min(12)].find(';') {
            let entity = &after[1..semi];
            let replacement = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => entity[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = replacement {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[amp + 1..];
    }
    out.push_str(rest);
    out
}

fn extract_cf_html_fragment_and_source(raw: &str) -> (&str, Option<String>) {
    let mut start_frag: Option<usize> = None;
    let mut end_frag: Option<usize> = None;
    let mut source_url: Option<String> = None;
    let mut header_end_offset: usize = 0;

    let mut pos = 0usize;
    for line in raw.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            pos += line.len();
            header_end_offset = pos;
            break;
        }
        if trimmed.starts_with('<') {
            break;
        }
        if let Some((key, val)) = trimmed.split_once(':') {
            let k = key.trim();
            let v = val.trim();
            if k.eq_ignore_ascii_case("StartFragment") {
                start_frag = v.parse::<usize>().ok();
            } else if k.eq_ignore_ascii_case("EndFragment") {
                end_frag = v.parse::<usize>().ok();
            } else if k.eq_ignore_ascii_case("SourceURL") && !v.is_empty() {
                source_url = Some(v.to_string());
            } else if !k.eq_ignore_ascii_case("Version")
                && !k.eq_ignore_ascii_case("StartHTML")
                && !k.eq_ignore_ascii_case("EndHTML")
                && !k.eq_ignore_ascii_case("StartSelection")
                && !k.eq_ignore_ascii_case("EndSelection")
            {
                break;
            }
            pos += line.len();
            header_end_offset = pos;
        } else {
            break;
        }
    }

    let body = &raw[header_end_offset..];
    if let Some(s_marker) = body.find("<!--StartFragment-->") {
        let after_start = s_marker + "<!--StartFragment-->".len();
        if let Some(e_rel) = body[after_start..].find("<!--EndFragment-->") {
            return (&body[after_start..after_start + e_rel], source_url);
        }
    }

    if let (Some(s), Some(e)) = (start_frag, end_frag) {
        if s < e && e <= raw.len() && raw.is_char_boundary(s) && raw.is_char_boundary(e) {
            return (&raw[s..e], source_url);
        }
    }

    (body, source_url)
}

fn is_multi_paragraph_prose(fragment: &str) -> bool {
    let lower = fragment.to_ascii_lowercase();
    let p_count = lower
        .match_indices("<p")
        .filter(|(idx, _)| {
            lower.as_bytes()
                .get(idx + 2)
                .is_some_and(|b| matches!(b, b'>' | b' ' | b'\t' | b'\r' | b'\n'))
        })
        .count();
    if p_count >= 2 {
        return true;
    }

    let mut visible_chars = 0usize;
    let mut non_empty_lines = 0usize;
    let mut current_line_has_text = false;
    let mut i = 0usize;
    let bytes = fragment.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let tag_start = i + 1;
            let Some(rel_end) = fragment[tag_start..].find('>') else {
                break;
            };
            let tag_inner = fragment[tag_start..tag_start + rel_end].trim().to_ascii_lowercase();
            let tag_name = tag_inner
                .trim_start_matches('/')
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("");
            if matches!(
                tag_name,
                "p" | "div" | "li" | "br" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "tr"
            ) && current_line_has_text
            {
                non_empty_lines += 1;
                current_line_has_text = false;
            }
            i = tag_start + rel_end + 1;
        } else {
            let ch = fragment[i..].chars().next().unwrap_or(' ');
            if ch == '\n' {
                if current_line_has_text {
                    non_empty_lines += 1;
                    current_line_has_text = false;
                }
            } else if !ch.is_whitespace() {
                current_line_has_text = true;
                visible_chars += 1;
            }
            i += ch.len_utf8();
        }
    }
    if current_line_has_text {
        non_empty_lines += 1;
    }

    non_empty_lines >= 2 || visible_chars > 120
}

fn parse_html_img_src(tag_body: &str) -> Option<String> {
    let bytes = tag_body.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let attr_name = tag_body[name_start..i].trim();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let attr_val = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() {
                ""
            } else if bytes[i] == b'"' || bytes[i] == b'\'' {
                let quote = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let v = &tag_body[val_start..i];
                if i < bytes.len() && bytes[i] == quote {
                    i += 1;
                }
                v
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                &tag_body[val_start..i]
            }
        } else {
            ""
        };
        if attr_name.eq_ignore_ascii_case("src") {
            let unescaped = html_unescape(attr_val).trim().to_string();
            if !unescaped.is_empty() {
                return Some(unescaped);
            }
        }
    }
    None
}

fn extract_single_img_src_from_html(fragment: &str) -> Option<String> {
    let lower = fragment.to_ascii_lowercase();
    let mut img_tags = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("<img") {
        let idx = search_from + rel;
        let next_byte = lower.as_bytes().get(idx + 4).copied();
        if next_byte.is_some_and(|b| b.is_ascii_whitespace() || b == b'>' || b == b'/') {
            if let Some(end_rel) = fragment[idx + 4..].find('>') {
                img_tags.push(&fragment[idx + 4..idx + 4 + end_rel]);
                search_from = idx + 4 + end_rel + 1;
                continue;
            }
        }
        search_from = idx + 4;
    }

    if img_tags.len() != 1 {
        return None;
    }
    parse_html_img_src(img_tags[0])
}

fn resolve_img_src_url(raw_src: &str, source_url: Option<&str>) -> Option<String> {
    let trimmed = raw_src.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("data:") {
        return lower.starts_with("data:image/").then(|| trimmed.to_string());
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(trimmed.to_string());
    }
    if lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
        || lower.starts_with("blob:")
        || lower.starts_with("ftp:")
        || lower.starts_with("about:")
        || lower.starts_with("chrome:")
        || lower.starts_with("edge:")
    {
        return None;
    }
    if let Some(base_raw) = source_url {
        if let Ok(base) = tauri::Url::parse(base_raw) {
            if matches!(base.scheme(), "http" | "https") {
                if let Ok(joined) = base.join(trimmed) {
                    if matches!(joined.scheme(), "http" | "https") {
                        return Some(joined.to_string());
                    }
                }
            }
        }
    }
    None
}

fn extract_first_url_candidate(raw: &str) -> Option<&str> {
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        return Some(trimmed);
    }
    None
}

fn is_unsafe_browser_scheme(candidate: &str) -> bool {
    let lower = candidate.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return false;
    }
    if lower.starts_with("data:") {
        return !lower.starts_with("data:image/");
    }
    lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
        || lower.starts_with("blob:")
        || lower.starts_with("ftp:")
        || lower.starts_with("about:")
        || lower.starts_with("chrome:")
        || lower.starts_with("edge:")
        || lower.starts_with("ms-")
}

fn suggest_name_for_http_url(url: &tauri::Url, fallback_ext: &str) -> String {
    let (raw_seg, _) = extract_url_filename_and_ext(url);
    sanitize_download_filename(raw_seg.as_deref().unwrap_or("download"), fallback_ext)
}

pub fn parse_browser_drop_payload(
    cf_html: Option<&str>,
    url_text: Option<&str>,
) -> Option<BrowserDragSource> {
    if let Some(candidate) = url_text.and_then(extract_first_url_candidate) {
        if is_unsafe_browser_scheme(candidate) {
            return None;
        }

        if candidate.len() >= 11
            && candidate[..5].eq_ignore_ascii_case("data:")
            && !candidate.chars().any(char::is_whitespace)
        {
            if let Some((mime, ext)) = parse_data_image_header(candidate) {
                return Some(BrowserDragSource::ImageDataUri {
                    mime,
                    raw_uri: candidate.to_string(),
                    suggested_name: sanitize_download_filename("image", ext),
                });
            }
            return None;
        }

        if !candidate.chars().any(char::is_whitespace) {
            if let Ok(parsed) = tauri::Url::parse(candidate) {
                if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() {
                    if has_blocked_executable_in_url(&parsed) {
                        return None;
                    }
                    let (_, ext_opt) = extract_url_filename_and_ext(&parsed);
                    if let Some(ext) = ext_opt {
                        if BROWSER_IMAGE_EXTENSIONS.contains(&ext.as_str()) {
                            return Some(BrowserDragSource::RemoteImageUrl {
                                suggested_name: suggest_name_for_http_url(&parsed, &ext),
                                url: candidate.to_string(),
                            });
                        }
                        if BROWSER_EXPLICIT_FILE_EXTENSIONS.contains(&ext.as_str()) {
                            return Some(BrowserDragSource::RemoteFileUrl {
                                suggested_name: suggest_name_for_http_url(&parsed, &ext),
                                url: candidate.to_string(),
                            });
                        }
                    }
                }
            }
        }
    }

    let html_raw = cf_html?;
    let (fragment, source_url) = extract_cf_html_fragment_and_source(html_raw);
    if is_multi_paragraph_prose(fragment) {
        return None;
    }
    let raw_src = extract_single_img_src_from_html(fragment)?;
    let resolved_src = resolve_img_src_url(&raw_src, source_url.as_deref())?;

    if resolved_src.len() >= 11 && resolved_src[..5].eq_ignore_ascii_case("data:") {
        let (mime, ext) = parse_data_image_header(&resolved_src)?;
        return Some(BrowserDragSource::ImageDataUri {
            mime,
            raw_uri: resolved_src,
            suggested_name: sanitize_download_filename("image", ext),
        });
    }

    let parsed = tauri::Url::parse(&resolved_src).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    if has_blocked_executable_in_url(&parsed) {
        return None;
    }
    let (raw_seg, ext_opt) = extract_url_filename_and_ext(&parsed);
    let fallback_ext = ext_opt
        .as_deref()
        .filter(|e| !is_dynamic_endpoint_ext(e) && BROWSER_IMAGE_EXTENSIONS.contains(e))
        .unwrap_or("png");
    let clean_base = match (raw_seg.as_deref(), ext_opt.as_deref()) {
        (Some(seg), Some(ext)) if !ext.eq_ignore_ascii_case(fallback_ext) => {
            strip_extension_if_matches(seg, ext)
        }
        (Some(seg), _) => seg.to_string(),
        (None, _) => "download".to_string(),
    };
    Some(BrowserDragSource::RemoteImageUrl {
        suggested_name: sanitize_download_filename(&clean_base, fallback_ext),
        url: resolved_src,
    })
}

fn parse_content_disposition_filename(header_val: &str) -> Option<String> {
    let mut fallback_filename: Option<String> = None;
    for part in header_val.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if key.eq_ignore_ascii_case("filename*") {
                let raw_val = v.trim().trim_matches('"');
                let encoded = raw_val
                    .split_once("''")
                    .map(|(_, right)| right)
                    .unwrap_or(raw_val);
                let decoded = percent_decode_lossy(encoded);
                let clean = decoded.trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            } else if key.eq_ignore_ascii_case("filename") {
                let raw_val = v.trim().trim_matches('"');
                let decoded = percent_decode_lossy(raw_val);
                let clean = decoded.trim();
                if !clean.is_empty() {
                    fallback_filename = Some(clean.to_string());
                }
            }
        }
    }
    fallback_filename
}

pub(crate) fn unique_download_path(downloads_dir: &Path, filename: &str) -> PathBuf {
    let candidate = downloads_dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let path_ref = Path::new(filename);
    let stem = path_ref
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("download");
    let ext = path_ref.extension().and_then(|s| s.to_str()).unwrap_or("");
    for idx in 1..=9999u32 {
        let next_name = if ext.is_empty() {
            format!("{stem}_{idx}")
        } else {
            format!("{stem}_{idx}.{ext}")
        };
        let p = downloads_dir.join(next_name);
        if !p.exists() {
            return p;
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    if ext.is_empty() {
        downloads_dir.join(format!("{stem}_{nanos}"))
    } else {
        downloads_dir.join(format!("{stem}_{nanos}.{ext}"))
    }
}

async fn unique_download_path_async(downloads_dir: &Path, filename: &str) -> PathBuf {
    let candidate = downloads_dir.join(filename);
    if !tokio::fs::try_exists(&candidate).await.unwrap_or(false) {
        return candidate;
    }
    let path_ref = Path::new(filename);
    let stem = path_ref
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("download");
    let ext = path_ref.extension().and_then(|s| s.to_str()).unwrap_or("");
    for idx in 1..=9999u32 {
        let next_name = if ext.is_empty() {
            format!("{stem}_{idx}")
        } else {
            format!("{stem}_{idx}.{ext}")
        };
        let p = downloads_dir.join(next_name);
        if !tokio::fs::try_exists(&p).await.unwrap_or(false) {
            return p;
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    if ext.is_empty() {
        downloads_dir.join(format!("{stem}_{nanos}"))
    } else {
        downloads_dir.join(format!("{stem}_{nanos}.{ext}"))
    }
}

async fn validate_and_resolve_remote_url(
    raw_url: &str,
) -> Result<(tauri::Url, String, Vec<std::net::SocketAddr>), String> {
    let url = tauri::Url::parse(raw_url)
        .map_err(|e| format!("INVALID_URL: Invalid remote URL: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("INVALID_URL: Only HTTP and HTTPS URLs are allowed".to_string());
    }
    let host = url
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "INVALID_URL: Remote URL has no hostname".to_string())?
        .to_string();

    if is_local_hostname(&host) {
        return Err("UNSAFE_URL: Local or private network hostnames are blocked".to_string());
    }
    if has_blocked_executable_in_url(&url) {
        return Err(
            "BLOCKED_FILE_TYPE: Executable files from browsers cannot be converted".to_string(),
        );
    }

    let port = url
        .port_or_known_default()
        .ok_or_else(|| "INVALID_URL: Remote URL has no valid port".to_string())?;

    let bare_host = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare_host.parse::<std::net::IpAddr>() {
        if is_local_network_ip(ip) {
            return Err("UNSAFE_URL: Local or private network IPs are blocked".to_string());
        }
        return Ok((url, host, vec![std::net::SocketAddr::new(ip, port)]));
    }

    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((bare_host, port))
        .await
        .map_err(|e| format!("NETWORK_ERROR: Failed to resolve host {bare_host}: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("NETWORK_ERROR: Host {bare_host} resolved to no addresses"));
    }
    for addr in &addrs {
        if is_local_network_ip(addr.ip()) {
            return Err(
                "UNSAFE_URL: Remote host resolves to a blocked local or private IP".to_string(),
            );
        }
    }
    Ok((url, host, addrs))
}

#[tauri::command]
pub async fn converter_fetch_browser_asset(
    app: AppHandle,
    url: String,
) -> Result<String, String> {
    if !get_converter_drag_config().browser_drag {
        return Err(
            "BROWSER_DRAG_DISABLED: Browser drag-to-convert is disabled in settings".to_string(),
        );
    }

    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("INVALID_URL: Empty browser asset URL".to_string());
    }

    let paths = resolve_converter_paths(&app)?;
    tokio::fs::create_dir_all(&paths.downloads_dir)
        .await
        .map_err(|e| format!("Failed to prepare converter downloads folder: {e}"))?;

    if trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case("data:") {
        let (_mime, bytes, ext) = parse_data_image_uri(trimmed).ok_or_else(|| {
            "INVALID_URL: Only valid base64 data:image/* URIs up to 32 MiB are supported"
                .to_string()
        })?;
        let final_ext = infer_extension_from_magic_bytes(&bytes).unwrap_or(ext);
        if is_blocked_executable_ext(final_ext) {
            return Err("BLOCKED_FILE_TYPE: Blocked executable payload".to_string());
        }
        let filename = sanitize_download_filename("browser_image", final_ext);
        let dest_path = unique_download_path_async(&paths.downloads_dir, &filename).await;
        let mut f = tokio::fs::File::create(&dest_path)
            .await
            .map_err(|e| format!("Disk write error creating {}: {e}", dest_path.display()))?;
        f.write_all(&bytes)
            .await
            .map_err(|e| format!("Disk write error saving {}: {e}", dest_path.display()))?;
        f.flush()
            .await
            .map_err(|e| format!("Disk flush error saving {}: {e}", dest_path.display()))?;
        return Ok(dest_path.to_string_lossy().to_string());
    }

    let mut current_url = trimmed.to_string();
    let mut final_url: Option<tauri::Url> = None;
    let mut final_resp: Option<reqwest::Response> = None;

    for hop in 0..=MAX_BROWSER_REDIRECTS {
        let (parsed_url, host, resolved_addrs) = validate_and_resolve_remote_url(&current_url).await?;
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .user_agent(BROWSER_USER_AGENT);
        let bare_host = host.trim_start_matches('[').trim_end_matches(']');
        if bare_host.parse::<std::net::IpAddr>().is_err() {
            builder = builder.resolve_to_addrs(bare_host, &resolved_addrs);
        }
        let client = builder
            .build()
            .map_err(|e| format!("NETWORK_ERROR: HTTP client initialization failed: {e}"))?;

        let resp = client
            .get(parsed_url.as_str())
            .send()
            .await
            .map_err(|e| format!("NETWORK_ERROR: Failed to fetch remote asset: {e}"))?;

        if resp.status().is_redirection() {
            if hop >= MAX_BROWSER_REDIRECTS {
                return Err("TOO_MANY_REDIRECTS: Remote URL exceeded maximum redirects".to_string());
            }
            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| "DOWNLOAD_FAILED: Redirect response missing Location header".to_string())?;
            let next_url = parsed_url
                .join(location.trim())
                .map_err(|e| format!("INVALID_URL: Invalid redirect location: {e}"))?;
            current_url = next_url.to_string();
            continue;
        }

        if !resp.status().is_success() {
            return Err(format!(
                "DOWNLOAD_FAILED: Remote server returned HTTP {}",
                resp.status()
            ));
        }

        final_url = Some(parsed_url);
        final_resp = Some(resp);
        break;
    }

    let parsed_url = final_url
        .ok_or_else(|| "DOWNLOAD_FAILED: Failed to resolve remote asset".to_string())?;
    let resp = final_resp
        .ok_or_else(|| "DOWNLOAD_FAILED: Failed to fetch remote asset".to_string())?;

    if let Some(len) = resp.content_length() {
        if len > MAX_BROWSER_DOWNLOAD_BYTES {
            return Err("FILE_TOO_LARGE: Remote browser asset exceeds the 256 MB limit".to_string());
        }
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if let Some(ref ct) = content_type {
        if is_blocked_executable_mime(ct) {
            return Err(
                "BLOCKED_FILE_TYPE: Executable files from browsers cannot be converted"
                    .to_string(),
            );
        }
        if is_html_mime(ct) {
            return Err(
                "UNEXPECTED_HTML_RESPONSE: Link returned an HTML web page instead of a downloadable asset"
                    .to_string(),
            );
        }
    }

    let disposition_name = resp
        .headers()
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_disposition_filename);
    if let Some(ref cd_name) = disposition_name {
        if extract_extension_from_name(cd_name)
            .as_deref()
            .is_some_and(is_blocked_executable_ext)
        {
            return Err(
                "BLOCKED_FILE_TYPE: Executable files from browsers cannot be converted"
                    .to_string(),
            );
        }
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let part_path = paths
        .downloads_dir
        .join(format!("browser_dl_{}_{}.part", std::process::id(), nanos));

    let mut magic_head: Vec<u8> = Vec::with_capacity(64);
    let mut total_bytes: u64 = 0;

    {
        let mut out_file = tokio::fs::File::create(&part_path)
            .await
            .map_err(|e| format!("Failed to create temporary download file: {e}"))?;
        let mut stream = resp.bytes_stream();

        while let Some(chunk_res) = stream.next().await {
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(e) => {
                    drop(out_file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(format!("NETWORK_ERROR: Stream interrupted: {e}"));
                }
            };
            total_bytes = total_bytes.saturating_add(chunk.len() as u64);
            if total_bytes > MAX_BROWSER_DOWNLOAD_BYTES {
                drop(out_file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(
                    "FILE_TOO_LARGE: Remote browser asset exceeds the 256 MB limit".to_string(),
                );
            }
            if magic_head.len() < 64 {
                let take = (64 - magic_head.len()).min(chunk.len());
                magic_head.extend_from_slice(&chunk[..take]);
            }
            if total_bytes == chunk.len() as u64 && is_executable_magic_bytes(&magic_head) {
                drop(out_file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(
                    "BLOCKED_FILE_TYPE: Executable binary payload cannot be converted".to_string(),
                );
            }
            if let Err(e) = out_file.write_all(&chunk).await {
                drop(out_file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(format!("Disk write error saving browser asset: {e}"));
            }
        }
        if let Err(e) = out_file.flush().await {
            drop(out_file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(format!("Disk flush error saving browser asset: {e}"));
        }
    }

    if total_bytes == 0 {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err("DOWNLOAD_FAILED: Remote browser asset was empty".to_string());
    }
    if is_executable_magic_bytes(&magic_head) {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(
            "BLOCKED_FILE_TYPE: Executable binary payload cannot be converted".to_string(),
        );
    }

    let (url_name, url_ext) = extract_url_filename_and_ext(&parsed_url);
    let final_filename = match resolve_browser_download_filename(
        disposition_name.as_deref(),
        url_name.as_deref(),
        url_ext.as_deref(),
        content_type.as_deref(),
        &magic_head,
    ) {
        Ok(name) => name,
        Err(err) => {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(err);
        }
    };

    let dest_path = unique_download_path_async(&paths.downloads_dir, &final_filename).await;
    if let Err(e) = tokio::fs::rename(&part_path, &dest_path).await {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(format!("Failed to finalize downloaded browser asset: {e}"));
    }

    Ok(dest_path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_browser_drop_payload_extracts_img_and_rejects_unsafe() {
        let cf_html = concat!(
            "Version:0.9\r\n",
            "StartHTML:0000000105\r\n",
            "EndHTML:0000000216\r\n",
            "StartFragment:0000000139\r\n",
            "EndFragment:0000000182\r\n",
            "<html><body>\r\n",
            "<!--StartFragment--><img src=\"https://cdn.example.com/pic.png\"><!--EndFragment-->\r\n",
            "</body></html>"
        );
        assert_eq!(
            parse_browser_drop_payload(Some(cf_html), None),
            Some(BrowserDragSource::RemoteImageUrl {
                url: "https://cdn.example.com/pic.png".to_string(),
                suggested_name: "pic.png".to_string(),
            })
        );

        let relative_cf_html = concat!(
            "Version:0.9\r\n",
            "StartHTML:0000000149\r\n",
            "EndHTML:0000000213\r\n",
            "StartFragment:0000000163\r\n",
            "EndFragment:0000000197\r\n",
            "SourceURL:https://cdn.example.com/gallery/\r\n",
            "<html><body>\r\n",
            "<img src=\"/media/hero.webp?w=800\">\r\n",
            "</body></html>"
        );
        assert_eq!(
            parse_browser_drop_payload(Some(relative_cf_html), None),
            Some(BrowserDragSource::RemoteImageUrl {
                url: "https://cdn.example.com/media/hero.webp?w=800".to_string(),
                suggested_name: "hero.webp".to_string(),
            })
        );

        let escaped_img = r#"<img src="https://cdn.example.com/pic.png?w=800&amp;q=90">"#;
        assert_eq!(
            parse_browser_drop_payload(Some(escaped_img), Some("https://example.com/article.html")),
            Some(BrowserDragSource::RemoteImageUrl {
                url: "https://cdn.example.com/pic.png?w=800&q=90".to_string(),
                suggested_name: "pic.png".to_string(),
            })
        );

        let wrapped_pdf = r#"<a href="https://example.com/report.pdf"><img src="https://cdn.example.com/thumb.png"></a>"#;
        assert_eq!(
            parse_browser_drop_payload(Some(wrapped_pdf), Some("https://example.com/report.pdf")),
            Some(BrowserDragSource::RemoteFileUrl {
                url: "https://example.com/report.pdf".to_string(),
                suggested_name: "report.pdf".to_string(),
            })
        );

        let data_uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        assert_eq!(
            parse_browser_drop_payload(None, Some(data_uri)),
            Some(BrowserDragSource::ImageDataUri {
                mime: "image/png".to_string(),
                raw_uri: data_uri.to_string(),
                suggested_name: "image.png".to_string(),
            })
        );

        assert_eq!(
            parse_browser_drop_payload(None, Some("https://example.com/report.pdf")),
            Some(BrowserDragSource::RemoteFileUrl {
                url: "https://example.com/report.pdf".to_string(),
                suggested_name: "report.pdf".to_string(),
            })
        );

        let prose_html = "<p>First paragraph of selected article text.</p><p>Second paragraph with <img src=\"https://cdn.example.com/icon.png\"> inline.</p>";
        assert_eq!(parse_browser_drop_payload(Some(prose_html), None), None);

        assert_eq!(parse_browser_drop_payload(None, Some("javascript:alert(1)")), None);
        assert_eq!(parse_browser_drop_payload(None, Some("vbscript:msgbox(1)")), None);
        assert_eq!(parse_browser_drop_payload(None, Some("blob:https://example.com/1234")), None);
        assert_eq!(parse_browser_drop_payload(None, Some("file:///C:/Windows/win.ini")), None);
        assert_eq!(parse_browser_drop_payload(None, Some("https://example.com/setup.exe")), None);
        assert_eq!(
            parse_browser_drop_payload(Some(r#"<img src="https://example.com/setup.exe">"#), None),
            None
        );
    }

    #[test]
    fn sanitize_download_filename_strips_traversal_and_reserved() {
        let con_clean = sanitize_download_filename(r"../../evil\..\CON.png", "png");
        assert!(!con_clean.contains('/'));
        assert!(!con_clean.contains('\\'));
        assert!(!con_clean.contains(".."));
        assert!(!con_clean.eq_ignore_ascii_case("CON.png"));
        assert!(con_clean.ends_with(".png"));

        let nul_clean = sanitize_download_filename("NUL", "pdf");
        assert!(!nul_clean.eq_ignore_ascii_case("NUL.pdf"));
        assert!(nul_clean.ends_with(".pdf"));

        let chars_clean = sanitize_download_filename(r#"bad<name>:with"chars|?*here.jpg"#, "png");
        assert!(!chars_clean.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')));
        assert!(chars_clean.ends_with(".jpg"));

        let fallback = sanitize_download_filename("../../", "webp");
        assert!(!fallback.is_empty());
        assert!(!fallback.contains(".."));
        assert!(fallback.ends_with(".webp"));

        let long_name = format!("{}.png", "a".repeat(300));
        let truncated = sanitize_download_filename(&long_name, "png");
        assert!(truncated.len() <= 160);
        assert!(truncated.ends_with(".png"));
    }

    #[test]
    fn is_local_network_ip_blocks_private_loopback_and_mapped_v6() {
        use std::net::IpAddr;

        for raw in [
            "127.0.0.1",
            "0.0.0.0",
            "10.0.0.5",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "224.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fc00::1",
            "ff02::1",
            "64:ff9b::127.0.0.1",
            "64:ff9b:1::1",
        ] {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(is_local_network_ip(ip), "expected local/blocked IP: {raw}");
        }

        for raw in ["93.184.216.34", "1.1.1.1", "2606:2800:220:1:248:1893:25c8:1946"] {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(!is_local_network_ip(ip), "expected public IP: {raw}");
        }

        assert!(is_local_hostname("localhost"));
        assert!(is_local_hostname("sub.localhost."));
        assert!(is_local_hostname("printer.local"));
        assert!(is_local_hostname("router.home.arpa"));
        assert!(is_local_hostname("api.internal"));
        assert!(!is_local_hostname("example.com"));
        assert!(!is_local_hostname("cdn.example.com"));
    }

    #[test]
    fn browser_asset_helpers_infer_magic_mime_and_block_executables() {
        assert_eq!(
            infer_extension_from_magic_bytes(b"\x89PNG\r\n\x1a\nrest"),
            Some("png")
        );
        assert_eq!(
            infer_extension_from_magic_bytes(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("jpg")
        );
        assert_eq!(
            infer_extension_from_magic_bytes(b"RIFF\x00\x00\x00\x00WEBP"),
            Some("webp")
        );
        assert_eq!(infer_extension_from_magic_bytes(b"%PDF-1.7"), Some("pdf"));
        assert!(is_executable_magic_bytes(b"MZ\x90\x00"));
        assert!(!is_executable_magic_bytes(b"BM\x00\x00"));

        assert_eq!(
            parse_content_disposition_filename(r#"attachment; filename="quarterly%20report.pdf""#),
            Some("quarterly report.pdf".to_string())
        );
        assert_eq!(
            parse_content_disposition_filename("attachment; filename*=UTF-8''my%20photo.webp"),
            Some("my photo.webp".to_string())
        );

        let data_uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        let (mime, bytes, ext) = parse_data_image_uri(data_uri).expect("valid data png");
        assert_eq!(mime, "image/png");
        assert_eq!(ext, "png");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

        assert!(parse_data_image_uri("data:text/html;base64,PHNjcmlwdD4=").is_none());
        assert!(parse_data_image_uri("data:image/png;base64,TVqQAAMAAAAEAAAA").is_none());
    }

    #[test]
    fn resolve_browser_download_filename_prefers_mime_and_magic_for_dynamic_endpoints() {
        let png_magic = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        let jpg_magic = &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        let zip_magic = b"PK\x03\x04\x14\x00\x00\x00";

        // Dynamic .php endpoint returning PNG MIME + magic bytes -> .png
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("image.php"),
                Some("php"),
                Some("image/png"),
                png_magic,
            )
            .unwrap(),
            "image.png"
        );

        // Dynamic .aspx endpoint with generic octet-stream MIME + PNG magic bytes -> .png
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("fetch.aspx"),
                Some("aspx"),
                Some("application/octet-stream"),
                png_magic,
            )
            .unwrap(),
            "fetch.png"
        );

        // Dynamic .cgi endpoint with no Content-Type + JPEG magic bytes -> .jpg
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("thumb.cgi"),
                Some("cgi"),
                None,
                jpg_magic,
            )
            .unwrap(),
            "thumb.jpg"
        );

        // Unknown non-media URL extension -> MIME wins over .v2
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("avatar.v2"),
                Some("v2"),
                Some("image/webp"),
                &[],
            )
            .unwrap(),
            "avatar.webp"
        );

        // Content-Disposition takes precedence when safe non-executable
        assert_eq!(
            resolve_browser_download_filename(
                Some("hero-banner.webp"),
                Some("image.php"),
                Some("php"),
                Some("image/png"),
                png_magic,
            )
            .unwrap(),
            "hero-banner.webp"
        );

        // Real document format (.docx) keeps .docx even though bytes start with PK zip header
        assert_eq!(
            resolve_browser_download_filename(
                None,
                Some("report.docx"),
                Some("docx"),
                Some("application/zip"),
                zip_magic,
            )
            .unwrap(),
            "report.docx"
        );

        // Blocked executable extensions remain blocked unconditionally
        assert!(resolve_browser_download_filename(
            Some("payload.ps1"),
            Some("image.png"),
            Some("png"),
            Some("image/png"),
            png_magic,
        )
        .is_err());
        assert!(resolve_browser_download_filename(
            None,
            Some("setup.exe"),
            Some("exe"),
            Some("application/octet-stream"),
            &[],
        )
        .is_err());

        // Dynamic <img src=".../image.php?id=123"> drag suggestion falls back to .png instead of .php
        assert_eq!(
            parse_browser_drop_payload(
                Some(r#"<img src="https://example.com/image.php?id=123">"#),
                None,
            ),
            Some(BrowserDragSource::RemoteImageUrl {
                url: "https://example.com/image.php?id=123".to_string(),
                suggested_name: "image.png".to_string(),
            })
        );
    }
}
