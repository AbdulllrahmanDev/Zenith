use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::cell::UnsafeCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;

#[allow(unused_imports)]
use super::{cli::*, engines::*, overlay::*, state::*, types::*, watch::*};

pub(super) const MAX_DATA_URI_UNITS: usize = 22 * 1024 * 1024;
pub(super) const MAX_BROWSER_DATA_URI_BYTES: usize = 32 * 1024 * 1024;
pub(super) const MAX_BROWSER_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;
pub(super) const MAX_BROWSER_REDIRECTS: usize = 5;
pub(super) const MAX_SAFE_DOWNLOAD_STEM_CHARS: usize = 120;
pub(super) const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Zenith-Converter/1.0";

pub(super) const BLOCKED_BROWSER_EXTENSIONS: &[&str] = &[
    "exe", "dll", "bat", "cmd", "msi", "scr", "vbs", "ps1", "hta", "lnk",
];

pub(super) const DYNAMIC_BROWSER_ENDPOINT_EXTENSIONS: &[&str] = &[
    "php", "aspx", "asp", "jsp", "cgi", "ashx", "axd", "do", "action", "pl", "cfm", "fcgi",
    "shtml", "xhtml",
];

pub(super) const BROWSER_IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jpe", "jfif", "webp", "gif", "bmp", "dib", "ico", "cur", "tif",
    "tiff", "avif", "heic", "heif", "hif", "jxl", "svg", "svgz", "apng", "tga", "psd", "raw",
    "dng", "exr", "hdr", "dds", "qoi", "xcf", "jp2", "j2k",
];

pub(super) const BROWSER_EXPLICIT_FILE_EXTENSIONS: &[&str] = &[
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

pub(super) fn is_blocked_executable_ext(ext: &str) -> bool {
    let clean = ext
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .to_ascii_lowercase();
    BLOCKED_BROWSER_EXTENSIONS.contains(&clean.as_str())
}

pub(super) fn is_dynamic_endpoint_ext(ext: &str) -> bool {
    let clean = ext
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .to_ascii_lowercase();
    DYNAMIC_BROWSER_ENDPOINT_EXTENSIONS.contains(&clean.as_str())
}

pub(super) fn strip_extension_if_matches(name: &str, ext_to_strip: &str) -> String {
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

pub(super) fn is_windows_reserved_device_name(name: &str) -> bool {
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

pub(super) fn percent_decode_lossy(input: &str) -> String {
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

pub(super) fn extract_extension_from_name(name: &str) -> Option<String> {
    let cleaned = name.trim().trim_end_matches(['.', ' ']);
    let dot = cleaned.rfind('.')?;
    let ext = &cleaned[dot + 1..];
    if !ext.is_empty() && ext.len() <= 16 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        Some(ext.to_ascii_lowercase())
    } else {
        None
    }
}

pub(super) fn extract_url_filename_and_ext(url: &tauri::Url) -> (Option<String>, Option<String>) {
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

pub(super) fn has_blocked_executable_in_url(url: &tauri::Url) -> bool {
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

pub(super) fn mime_to_extension(mime: &str) -> Option<&'static str> {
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

pub(super) fn is_blocked_executable_mime(mime: &str) -> bool {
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

pub(super) fn is_html_mime(mime: &str) -> bool {
    let essence = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(essence.as_str(), "text/html" | "application/xhtml+xml")
}

pub(super) fn is_executable_magic_bytes(bytes: &[u8]) -> bool {
    bytes.starts_with(b"MZ") || bytes.starts_with(b"\x7fELF")
}

pub(super) fn infer_extension_from_magic_bytes(bytes: &[u8]) -> Option<&'static str> {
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

pub(super) fn parse_data_image_uri(raw: &str) -> Option<(String, Vec<u8>, &'static str)> {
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

pub(super) fn parse_data_image_header(raw: &str) -> Option<(String, &'static str)> {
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

pub(super) fn html_unescape(raw: &str) -> String {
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

pub(super) fn extract_cf_html_fragment_and_source(raw: &str) -> (&str, Option<String>) {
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

pub(super) fn is_multi_paragraph_prose(fragment: &str) -> bool {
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

pub(super) fn parse_html_img_src(tag_body: &str) -> Option<String> {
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

pub(super) fn extract_single_img_src_from_html(fragment: &str) -> Option<String> {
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

pub(super) fn resolve_img_src_url(raw_src: &str, source_url: Option<&str>) -> Option<String> {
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

pub(super) fn extract_first_url_candidate(raw: &str) -> Option<&str> {
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        return Some(trimmed);
    }
    None
}

pub(super) fn is_unsafe_browser_scheme(candidate: &str) -> bool {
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

pub(super) fn suggest_name_for_http_url(url: &tauri::Url, fallback_ext: &str) -> String {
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

pub(super) fn parse_content_disposition_filename(header_val: &str) -> Option<String> {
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

pub(super) fn unique_download_path(downloads_dir: &Path, filename: &str) -> PathBuf {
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

pub(super) async fn unique_download_path_async(downloads_dir: &Path, filename: &str) -> PathBuf {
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

pub(super) async fn validate_and_resolve_remote_url(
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

pub(super) struct ConverterTargetStore(
    #[allow(dead_code)] Vec<isize>,
    #[allow(dead_code)] Vec<windows::Win32::System::Ole::IDropTarget>,
);
unsafe impl Send for ConverterTargetStore {}

pub(super) static CONVERTER_DROP_TARGETS: Mutex<Option<ConverterTargetStore>> = Mutex::new(None);
pub(super) static CF_INETURL_W: OnceLock<u16> = OnceLock::new();
pub(super) static CF_INETURL_A: OnceLock<u16> = OnceLock::new();
pub(super) static CF_HTML_FORMAT: OnceLock<u16> = OnceLock::new();
pub(super) static CF_FILEDESCRIPTOR_W: OnceLock<u16> = OnceLock::new();
pub(super) static CF_FILECONTENTS_FORMAT: OnceLock<u16> = OnceLock::new();
pub(super) static CF_TEXT_URI_LIST: OnceLock<u16> = OnceLock::new();

pub(super) fn cf_ineturl_w() -> u16 {
    *CF_INETURL_W.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "UniformResourceLocatorW"
        )) as u16
    })
}

pub(super) fn cf_ineturl_a() -> u16 {
    *CF_INETURL_A.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "UniformResourceLocator"
        )) as u16
    })
}

pub(super) fn cf_html_format() -> u16 {
    *CF_HTML_FORMAT.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "HTML Format"
        )) as u16
    })
}

pub(super) fn cf_filedescriptor_w() -> u16 {
    *CF_FILEDESCRIPTOR_W.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "FileGroupDescriptorW"
        )) as u16
    })
}

pub(super) fn cf_filecontents_format() -> u16 {
    *CF_FILECONTENTS_FORMAT.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "FileContents"
        )) as u16
    })
}

pub(super) fn cf_text_uri_list() -> u16 {
    *CF_TEXT_URI_LIST.get_or_init(|| unsafe {
        windows::Win32::System::DataExchange::RegisterClipboardFormatW(windows::core::w!(
            "text/uri-list"
        )) as u16
    })
}

pub(super) struct VirtualFileDescriptor {
    index: usize,
    raw_name: String,
    expected_size: Option<u64>,
}

pub(super) struct ConverterDragPayload {
    paths: Vec<String>,
    virtual_names: Vec<String>,
    urls: Vec<String>,
    is_browser_drag: bool,
}

#[windows::core::implement(windows::Win32::System::Ole::IDropTarget)]
pub(super) struct ConverterDropTarget {
    app: AppHandle,
    enter_valid: UnsafeCell<bool>,
    cursor_effect: UnsafeCell<windows::Win32::System::Ole::DROPEFFECT>,
    last_css_pos: UnsafeCell<Option<(i32, i32)>>,
    cached_payload: UnsafeCell<Option<ConverterDragPayload>>,
}

impl ConverterDropTarget {
    unsafe fn extract_files(data: &windows::Win32::System::Com::IDataObject) -> Vec<String> {
        use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
        use windows::Win32::System::Ole::{ReleaseStgMedium, CF_HDROP};
        use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let Ok(mut medium) = data.GetData(&format) else {
            return Vec::new();
        };
        if medium.tymed != TYMED_HGLOBAL.0 as u32 {
            ReleaseStgMedium(&mut medium);
            return Vec::new();
        }
        let hdrop = HDROP(medium.u.hGlobal.0 as _);
        if hdrop.0.is_null() {
            ReleaseStgMedium(&mut medium);
            return Vec::new();
        }
        let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
        if count == 0 || count == u32::MAX {
            ReleaseStgMedium(&mut medium);
            return Vec::new();
        }
        const MAX_DROP_FILES: usize = 4096;
        const MAX_PATH_UNITS: usize = 32768;
        let capped_count = (count as usize).min(MAX_DROP_FILES);
        let mut paths = Vec::with_capacity(capped_count);
        for i in 0..capped_count as u32 {
            let expected = DragQueryFileW(hdrop, i, None);
            if expected == 0 || expected == u32::MAX {
                continue;
            }
            let buf_chars = (expected as usize).min(MAX_PATH_UNITS);
            let mut buf = vec![0u16; buf_chars + 1];
            let copied = (DragQueryFileW(hdrop, i, Some(&mut buf)) as usize).min(buf.len());
            if copied > 0 {
                let path = String::from_utf16_lossy(&buf[..copied]);
                if !path.trim().is_empty() {
                    paths.push(path);
                }
            }
        }
        ReleaseStgMedium(&mut medium);
        normalize_directory_hints_for_ui(paths)
    }

    unsafe fn read_hglobal_bytes(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
        max_bytes: usize,
    ) -> Option<Vec<u8>> {
        use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
        use windows::Win32::System::Ole::ReleaseStgMedium;

        let format = FORMATETC {
            cfFormat: cf,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let mut medium = data.GetData(&format).ok()?;
        if medium.tymed != TYMED_HGLOBAL.0 as u32 || medium.u.hGlobal.0.is_null() {
            ReleaseStgMedium(&mut medium);
            return None;
        }
        let ptr = GlobalLock(medium.u.hGlobal) as *const u8;
        if ptr.is_null() {
            ReleaseStgMedium(&mut medium);
            return None;
        }
        let alloc_bytes = GlobalSize(medium.u.hGlobal);
        let capped = alloc_bytes.min(max_bytes);
        let bytes = if capped == 0 {
            None
        } else {
            Some(std::slice::from_raw_parts(ptr, capped).to_vec())
        };
        let _ = GlobalUnlock(medium.u.hGlobal);
        ReleaseStgMedium(&mut medium);
        bytes
    }

    unsafe fn extract_hglobal_utf16_capped(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
        max_units: usize,
    ) -> Option<String> {
        let bytes = Self::read_hglobal_bytes(data, cf, max_units.saturating_mul(2))?;
        let mut units = Vec::with_capacity(bytes.len() / 2);
        for &pair in bytes.as_chunks::<2>().0 {
            let unit = u16::from_le_bytes(pair);
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        (!units.is_empty()).then(|| String::from_utf16_lossy(&units))
    }

    unsafe fn extract_hglobal_utf16(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
    ) -> Option<String> {
        Self::extract_hglobal_utf16_capped(data, cf, MAX_URL_UNITS)
    }

    unsafe fn extract_hglobal_utf8(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
        max_bytes: usize,
    ) -> Option<String> {
        let bytes = Self::read_hglobal_bytes(data, cf, max_bytes)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        (end > 0).then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    unsafe fn extract_hglobal_ansi(
        data: &windows::Win32::System::Com::IDataObject,
        cf: u16,
    ) -> Option<String> {
        Self::extract_hglobal_utf8(data, cf, MAX_URL_UNITS)
    }

    unsafe fn extract_cf_html(data: &windows::Win32::System::Com::IDataObject) -> Option<String> {
        let cf = cf_html_format();
        if cf == 0 {
            return None;
        }
        Self::extract_hglobal_utf8(data, cf, MAX_CF_HTML_BYTES)
    }

    unsafe fn extract_raw_url_candidate(
        data: &windows::Win32::System::Com::IDataObject,
    ) -> Option<String> {
        use windows::Win32::System::Ole::CF_UNICODETEXT;

        let cf_w = cf_ineturl_w();
        if cf_w != 0 {
            if let Some(raw) = Self::extract_hglobal_utf16_capped(data, cf_w, MAX_DATA_URI_UNITS) {
                if !raw.trim().is_empty() {
                    return Some(raw);
                }
            }
        }
        let cf_a = cf_ineturl_a();
        if cf_a != 0 {
            if let Some(raw) = Self::extract_hglobal_utf8(data, cf_a, MAX_CF_HTML_BYTES) {
                if !raw.trim().is_empty() {
                    return Some(raw);
                }
            }
        }
        let cf_uri = cf_text_uri_list();
        if cf_uri != 0 {
            if let Some(raw) = Self::extract_hglobal_utf8(data, cf_uri, MAX_URL_UNITS) {
                if !raw.trim().is_empty() {
                    return Some(raw);
                }
            }
        }
        if let Some(raw) =
            Self::extract_hglobal_utf16_capped(data, CF_UNICODETEXT.0, MAX_DATA_URI_UNITS)
        {
            if !raw.trim().is_empty() {
                return Some(raw);
            }
        }
        None
    }

    unsafe fn extract_virtual_descriptors(
        data: &windows::Win32::System::Com::IDataObject,
    ) -> Vec<VirtualFileDescriptor> {
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
        use windows::Win32::UI::Shell::{FILEDESCRIPTORW, FILEGROUPDESCRIPTORW, FD_ATTRIBUTES, FD_FILESIZE};

        let cf = cf_filedescriptor_w();
        if cf == 0 {
            return Vec::new();
        }
        const MAX_VIRTUAL_ITEMS: usize = 64;
        let max_bytes =
            std::mem::size_of::<u32>() + MAX_VIRTUAL_ITEMS * std::mem::size_of::<FILEDESCRIPTORW>();
        let Some(bytes) = Self::read_hglobal_bytes(data, cf, max_bytes) else {
            return Vec::new();
        };
        if bytes.len() < std::mem::size_of::<u32>() {
            return Vec::new();
        }
        let c_items = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        if c_items == 0 {
            return Vec::new();
        }
        let fgd_offset = std::mem::offset_of!(FILEGROUPDESCRIPTORW, fgd);
        let entry_size = std::mem::size_of::<FILEDESCRIPTORW>();
        let capped = c_items.min(MAX_VIRTUAL_ITEMS);
        let mut out = Vec::new();
        for idx in 0..capped {
            let start = fgd_offset + idx * entry_size;
            let end = start + entry_size;
            if end > bytes.len() {
                break;
            }
            let desc = std::ptr::read_unaligned(bytes[start..end].as_ptr() as *const FILEDESCRIPTORW);
            if (desc.dwFlags & FD_ATTRIBUTES.0 as u32) != 0
                && (desc.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0
            {
                continue;
            }
            let c_file_name = desc.cFileName;
            let name_len = c_file_name
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(c_file_name.len());
            let raw_name = String::from_utf16_lossy(&c_file_name[..name_len])
                .trim()
                .to_string();
            if raw_name.is_empty() {
                continue;
            }
            if extract_extension_from_name(&raw_name)
                .as_deref()
                .is_some_and(is_blocked_executable_ext)
            {
                continue;
            }
            let expected_size = if (desc.dwFlags & FD_FILESIZE.0 as u32) != 0 {
                Some(((desc.nFileSizeHigh as u64) << 32) | (desc.nFileSizeLow as u64))
            } else {
                None
            };
            if expected_size.is_some_and(|sz| sz > MAX_BROWSER_DOWNLOAD_BYTES) {
                continue;
            }
            out.push(VirtualFileDescriptor {
                index: idx,
                raw_name,
                expected_size,
            });
        }
        out
    }

    unsafe fn materialize_single_virtual_file(
        data: &windows::Win32::System::Com::IDataObject,
        desc: &VirtualFileDescriptor,
        total_items: usize,
        downloads_dir: &Path,
        fallback_ext: &str,
    ) -> Option<String> {
        use windows::Win32::System::Com::{
            DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL, TYMED_ISTREAM,
        };
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
        use windows::Win32::System::Ole::ReleaseStgMedium;

        let cf = cf_filecontents_format();
        if cf == 0 {
            return None;
        }
        let mut format = FORMATETC {
            cfFormat: cf,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: desc.index as i32,
            tymed: (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0) as u32,
        };
        let mut medium = match data.GetData(&format) {
            Ok(m) => m,
            Err(_) if total_items == 1 && desc.index == 0 => {
                format.lindex = -1;
                data.GetData(&format).ok()?
            }
            Err(_) => return None,
        };

        std::fs::create_dir_all(downloads_dir).ok()?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let part_path = downloads_dir.join(format!("virtual_{}_{}_{}.part", std::process::id(), desc.index, nanos));

        let mut magic_head: Vec<u8> = Vec::with_capacity(64);
        let mut total_written: u64 = 0;
        let max_allowed = desc
            .expected_size
            .map(|sz| sz.min(MAX_BROWSER_DOWNLOAD_BYTES))
            .unwrap_or(MAX_BROWSER_DOWNLOAD_BYTES);

        let write_ok = if medium.tymed == TYMED_HGLOBAL.0 as u32 && !medium.u.hGlobal.0.is_null() {
            let ptr = GlobalLock(medium.u.hGlobal) as *const u8;
            let ok = if !ptr.is_null() {
                let sz = GlobalSize(medium.u.hGlobal) as u64;
                if sz > 0 && sz <= max_allowed {
                    let slice = std::slice::from_raw_parts(ptr, sz as usize);
                    let take = slice.len().min(64);
                    magic_head.extend_from_slice(&slice[..take]);
                    if is_executable_magic_bytes(&magic_head) {
                        false
                    } else if let Ok(mut f) = std::fs::File::create(&part_path) {
                        total_written = sz;
                        f.write_all(slice).is_ok() && f.flush().is_ok()
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            };
            let _ = GlobalUnlock(medium.u.hGlobal);
            ok
        } else if medium.tymed == TYMED_ISTREAM.0 as u32 {
            if let Some(stream) = medium.u.pstm.as_ref() {
                if let Ok(mut f) = std::fs::File::create(&part_path) {
                    let mut buf = [0u8; 65536];
                    let mut ok = true;
                    loop {
                        let mut read_bytes = 0u32;
                        let hr = stream.Read(
                            buf.as_mut_ptr() as *mut _,
                            buf.len() as u32,
                            Some(&mut read_bytes),
                        );
                        if hr.is_err() {
                            ok = false;
                            break;
                        }
                        if read_bytes == 0 {
                            break;
                        }
                        let chunk = &buf[..read_bytes as usize];
                        total_written = total_written.saturating_add(chunk.len() as u64);
                        if total_written > max_allowed {
                            ok = false;
                            break;
                        }
                        if magic_head.len() < 64 {
                            let take = (64 - magic_head.len()).min(chunk.len());
                            magic_head.extend_from_slice(&chunk[..take]);
                        }
                        if is_executable_magic_bytes(&magic_head) {
                            ok = false;
                            break;
                        }
                        if f.write_all(chunk).is_err() {
                            ok = false;
                            break;
                        }
                    }
                    ok && total_written > 0 && f.flush().is_ok()
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };

        ReleaseStgMedium(&mut medium);

        if !write_ok || total_written == 0 {
            let _ = std::fs::remove_file(&part_path);
            return None;
        }

        let name_ext = extract_extension_from_name(&desc.raw_name);
        let magic_ext = infer_extension_from_magic_bytes(&magic_head).map(str::to_string);
        let chosen_ext = name_ext
            .or(magic_ext)
            .unwrap_or_else(|| fallback_ext.to_string());
        if is_blocked_executable_ext(&chosen_ext) {
            let _ = std::fs::remove_file(&part_path);
            return None;
        }

        let clean_name = sanitize_download_filename(&desc.raw_name, &chosen_ext);
        if extract_extension_from_name(&clean_name)
            .as_deref()
            .is_some_and(is_blocked_executable_ext)
        {
            let _ = std::fs::remove_file(&part_path);
            return None;
        }
        let dest = unique_download_path(downloads_dir, &clean_name);
        if std::fs::rename(&part_path, &dest).is_err() {
            let _ = std::fs::remove_file(&part_path);
            return None;
        }
        Some(dest.to_string_lossy().to_string())
    }

    unsafe fn extract_urls(data: &windows::Win32::System::Com::IDataObject) -> Vec<String> {
        use windows::Win32::System::Ole::CF_UNICODETEXT;

        let mut urls = Vec::new();
        let cf_w = cf_ineturl_w();
        if cf_w != 0 {
            if let Some(raw) = Self::extract_hglobal_utf16(data, cf_w) {
                for url in parse_url_lines(&raw) {
                    if !urls.contains(&url) {
                        urls.push(url);
                    }
                }
            }
        }
        if urls.is_empty() {
            let cf_a = cf_ineturl_a();
            if cf_a != 0 {
                if let Some(raw) = Self::extract_hglobal_ansi(data, cf_a) {
                    for url in parse_url_lines(&raw) {
                        if !urls.contains(&url) {
                            urls.push(url);
                        }
                    }
                }
            }
        }
        if urls.is_empty() {
            if let Some(raw) = Self::extract_hglobal_utf16(data, CF_UNICODETEXT.0) {
                let all_lines_urls = raw
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .all(is_supported_drag_url);
                if all_lines_urls {
                    urls = parse_url_lines(&raw);
                }
            }
        }
        urls
    }

    unsafe fn extract_payload(
        &self,
        data: &windows::Win32::System::Com::IDataObject,
        materialize_virtual: bool,
    ) -> ConverterDragPayload {
        let mut paths = Self::extract_files(data);
        let cf_html = Self::extract_cf_html(data);
        let raw_url_text = Self::extract_raw_url_candidate(data);
        let descriptors = if paths.is_empty() {
            Self::extract_virtual_descriptors(data)
        } else {
            Vec::new()
        };

        let is_browser_source = CONVERTER_DRAG_IS_BROWSER.load(Ordering::Relaxed)
            || cf_html.is_some()
            || !descriptors.is_empty();

        let parsed_browser = if paths.is_empty() {
            parse_browser_drop_payload(cf_html.as_deref(), raw_url_text.as_deref())
        } else {
            None
        };

        let mut urls = Vec::new();
        let fallback_ext = match &parsed_browser {
            Some(BrowserDragSource::ImageDataUri { raw_uri, suggested_name, .. }) => {
                urls.push(raw_uri.clone());
                extract_extension_from_name(suggested_name).unwrap_or_else(|| "png".to_string())
            }
            Some(BrowserDragSource::RemoteImageUrl { url, suggested_name }) => {
                urls.push(url.clone());
                extract_extension_from_name(suggested_name).unwrap_or_else(|| "png".to_string())
            }
            Some(BrowserDragSource::RemoteFileUrl { url, suggested_name }) => {
                urls.push(url.clone());
                extract_extension_from_name(suggested_name).unwrap_or_else(|| "bin".to_string())
            }
            None => {
                if paths.is_empty() && !is_browser_source {
                    urls = Self::extract_urls(data);
                }
                "png".to_string()
            }
        };

        let mut virtual_names = Vec::new();
        if paths.is_empty() && !descriptors.is_empty() {
            if materialize_virtual {
                if let Ok(conv_paths) = resolve_converter_paths(&self.app) {
                    for desc in &descriptors {
                        if let Some(saved) = Self::materialize_single_virtual_file(
                            data,
                            desc,
                            descriptors.len(),
                            &conv_paths.downloads_dir,
                            &fallback_ext,
                        ) {
                            paths.push(saved);
                        }
                    }
                    if !paths.is_empty() {
                        urls.clear();
                    }
                }
            } else {
                for desc in &descriptors {
                    let item_ext = extract_extension_from_name(&desc.raw_name)
                        .unwrap_or_else(|| fallback_ext.clone());
                    virtual_names.push(sanitize_download_filename(&desc.raw_name, &item_ext));
                }
            }
        }

        let is_browser_drag = is_browser_source || (paths.is_empty() && !urls.is_empty());
        ConverterDragPayload {
            paths,
            virtual_names,
            urls,
            is_browser_drag,
        }
    }
}

#[allow(non_snake_case)]
impl windows::Win32::System::Ole::IDropTarget_Impl for ConverterDropTarget_Impl {
    fn DragEnter(
        &self,
        pdata: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _keys: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        effect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_NONE};

        if crate::services::is_point_over_notch_window(POINT { x: pt.x, y: pt.y }) {
            unsafe {
                *self.enter_valid.get() = false;
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
            }
            close_converter_overlay(&self.app);
            return Ok(());
        }

        let payload = pdata
            .as_ref()
            .map(|data| unsafe { self.extract_payload(data, false) })
            .unwrap_or(ConverterDragPayload {
                paths: Vec::new(),
                virtual_names: Vec::new(),
                urls: Vec::new(),
                is_browser_drag: false,
            });

        let browser_allowed = get_converter_drag_config().browser_drag;
        let has_any = !payload.paths.is_empty()
            || !payload.virtual_names.is_empty()
            || !payload.urls.is_empty();
        if !has_any || (payload.is_browser_drag && payload.paths.is_empty() && !browser_allowed) {
            unsafe {
                *self.enter_valid.get() = false;
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
            }
            close_converter_overlay(&self.app);
            return Ok(());
        }

        let (x, y) = crate::services::screen_to_radial_css(pt.x, pt.y);
        let real_paths = payload.paths.clone();
        let virtual_names = payload.virtual_names.clone();
        let open_urls = payload.urls.clone();
        let is_browser_drag = payload.is_browser_drag;

        unsafe {
            *self.enter_valid.get() = true;
            *self.cursor_effect.get() = DROPEFFECT_COPY;
            *self.last_css_pos.get() = Some((x, y));
            *self.cached_payload.get() = Some(payload);
            if !effect.is_null() {
                *effect = DROPEFFECT_COPY;
            }
        }
        CONVERTER_OLE_DRAG_ENTERED.store(true, Ordering::SeqCst);

        let _ = self.app.emit_to(
            "overlay",
            "converter-donut-open",
            serde_json::json!({
                "x": x,
                "y": y,
                "paths": real_paths,
                "virtualNames": virtual_names,
                "urls": open_urls,
                "isBrowserDrag": is_browser_drag,
            }),
        );
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        effect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::Ole::DROPEFFECT_NONE;

        unsafe {
            if crate::services::is_point_over_notch_window(POINT { x: pt.x, y: pt.y }) {
                *self.enter_valid.get() = false;
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
                CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
                close_converter_overlay(&self.app);
                return Ok(());
            }

            if !effect.is_null() {
                *effect = *self.cursor_effect.get();
            }
            if *self.enter_valid.get() {
                let (x, y) = crate::services::screen_to_radial_css(pt.x, pt.y);
                let last = &mut *self.last_css_pos.get();
                if *last != Some((x, y)) {
                    *last = Some((x, y));
                    let _ = self.app.emit_to(
                        "overlay",
                        "converter-donut-drag-move",
                        serde_json::json!({ "x": x, "y": y }),
                    );
                }
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        if unsafe { *self.enter_valid.get() } {
            unsafe {
                *self.enter_valid.get() = false;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
            }
            CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
            close_converter_overlay(&self.app);
        }
        Ok(())
    }

    fn Drop(
        &self,
        pdata: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _keys: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        effect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::System::Ole::DROPEFFECT_NONE;

        let over_notch = crate::services::is_point_over_notch_window(POINT { x: pt.x, y: pt.y });
        let enter_valid = unsafe { *self.enter_valid.get() };
        if over_notch || !enter_valid {
            unsafe {
                *self.enter_valid.get() = false;
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                *self.last_css_pos.get() = None;
                *self.cached_payload.get() = None;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
            }
            CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
            if over_notch {
                close_converter_overlay(&self.app);
            }
            return Ok(());
        }

        unsafe {
            *self.enter_valid.get() = false;
            *self.last_css_pos.get() = None;
        }
        let cached = unsafe { (*self.cached_payload.get()).take() };
        let extracted = pdata
            .as_ref()
            .map(|data| unsafe { self.extract_payload(data, true) });

        let (paths, urls, is_browser_drag) = match extracted {
            Some(p) if !p.paths.is_empty() || !p.urls.is_empty() => {
                (p.paths, p.urls, p.is_browser_drag)
            }
            _ => {
                if let Some(cached_payload) = cached {
                    // Never forward unmaterialized `virtual_names` as real file paths.
                    (
                        cached_payload.paths,
                        cached_payload.urls,
                        cached_payload.is_browser_drag,
                    )
                } else {
                    (
                        Vec::new(),
                        Vec::new(),
                        CONVERTER_DRAG_IS_BROWSER.load(Ordering::Relaxed),
                    )
                }
            }
        };

        let browser_allowed = get_converter_drag_config().browser_drag;
        if (paths.is_empty() && urls.is_empty())
            || (is_browser_drag && paths.is_empty() && !browser_allowed)
        {
            unsafe {
                *self.cursor_effect.get() = DROPEFFECT_NONE;
                if !effect.is_null() {
                    *effect = DROPEFFECT_NONE;
                }
            }
            CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
            close_converter_overlay(&self.app);
            return Ok(());
        }

        unsafe {
            if !effect.is_null() {
                *effect = *self.cursor_effect.get();
            }
        }

        let (x, y) = crate::services::screen_to_radial_css(pt.x, pt.y);
        CONVERTER_OLE_DRAG_ENTERED.store(false, Ordering::SeqCst);
        CONVERTER_OLE_DROP_DONE.store(true, Ordering::SeqCst);

        let _ = self.app.emit_to(
            "overlay",
            "converter-donut-drop",
            serde_json::json!({
                "x": x,
                "y": y,
                "paths": paths,
                "urls": urls,
                "isBrowserDrag": is_browser_drag,
            }),
        );
        Ok(())
    }
}

pub(super) fn collect_overlay_hwnds(top: windows::Win32::Foundation::HWND) -> Vec<isize> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::EnumChildWindows;

    unsafe extern "system" fn child_proc(child: HWND, lparam: LPARAM) -> BOOL {
        let out = &mut *(lparam.0 as *mut Vec<isize>);
        out.push(child.0 as isize);
        BOOL(1)
    }

    let mut hwnds = vec![top.0 as isize];
    unsafe {
        let _ = EnumChildWindows(
            Some(top),
            Some(child_proc),
            LPARAM(&mut hwnds as *mut Vec<isize> as isize),
        );
    }
    hwnds.sort_unstable();
    hwnds.dedup();
    hwnds
}

pub(super) unsafe fn inject_converter_target(
    hwnd: windows::Win32::Foundation::HWND,
    app: &AppHandle,
    out: &mut Vec<windows::Win32::System::Ole::IDropTarget>,
) {
    use windows::Win32::System::Ole::{
        IDropTarget, RegisterDragDrop, RevokeDragDrop, DROPEFFECT_NONE,
    };

    let target: IDropTarget = ConverterDropTarget {
        app: app.clone(),
        enter_valid: UnsafeCell::new(false),
        cursor_effect: UnsafeCell::new(DROPEFFECT_NONE),
        last_css_pos: UnsafeCell::new(None),
        cached_payload: UnsafeCell::new(None),
    }
    .into();
    let _ = RevokeDragDrop(hwnd);
    if RegisterDragDrop(hwnd, &target).is_ok() {
        out.push(target);
    }
}

/// (Re)registers the converter OLE IDropTarget on `"overlay"` and all its current
/// descendant child windows. Must run on the main thread that owns `"overlay"`.
pub fn setup_converter_drop(app: &AppHandle) {
    if CONVERTER_OLE_DRAG_ENTERED.load(Ordering::Acquire) {
        return;
    }
    let Some(win) = app.get_webview_window("overlay") else {
        return;
    };
    let Ok(hwnd) = win.hwnd() else {
        return;
    };

    let hwnds = collect_overlay_hwnds(hwnd);
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut targets = Vec::with_capacity(hwnds.len());
        let mut registered_hwnds = Vec::with_capacity(hwnds.len());
        for raw in hwnds {
            let child_hwnd = HWND(raw as *mut _);
            let before = targets.len();
            inject_converter_target(child_hwnd, app, &mut targets);
            if targets.len() > before {
                registered_hwnds.push(raw);
            }
        }
        if let Ok(mut guard) = CONVERTER_DROP_TARGETS.lock() {
            *guard = Some(ConverterTargetStore(registered_hwnds, targets));
        }
    }
}

/// Ensures `"overlay"` and all its current child windows have `ConverterDropTarget` registered,
/// only re-registering if child HWNDs changed (e.g. WebView2 recreated its render child).
pub fn ensure_converter_drop(app: &AppHandle) {
    let Some(win) = app.get_webview_window("overlay") else {
        return;
    };
    let Ok(hwnd) = win.hwnd() else {
        return;
    };
    let current = collect_overlay_hwnds(hwnd);
    let already_matches = CONVERTER_DROP_TARGETS
        .lock()
        .ok()
        .is_some_and(|guard| {
            guard
                .as_ref()
                .is_some_and(|store| !store.0.is_empty() && store.0 == current)
        });
    if !already_matches {
        setup_converter_drop(app);
    }
}

pub fn ensure_converter_drop_synced(app: &AppHandle) {
    if MAIN_THREAD_ID
        .get()
        .is_some_and(|&id| id == std::thread::current().id())
    {
        ensure_converter_drop(app);
        return;
    }
    let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
    let app_clone = app.clone();
    if app
        .run_on_main_thread(move || {
            ensure_converter_drop(&app_clone);
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = rx.recv_timeout(Duration::from_millis(80));
    }
}

