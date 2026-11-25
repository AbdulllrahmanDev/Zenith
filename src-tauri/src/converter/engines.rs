use super::jobs::{build_cli_command, format_cli_error, push_stderr_tail};
use super::state::load_converter_state;
use super::watches::reconcile_watches;
use super::{
    resolve_converter_paths, ConverterPaths, ConverterRuntimeStatus, CoreInstallProgressEvent,
    EngineInstallProgressEvent, EnginePackInfo, MAX_STDERR_LINE_BYTES, MAX_STDERR_TAIL_LINES,
    MAX_STDOUT_BYTES,
};
use futures_util::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const FILEE_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/KnifeLemon/Filee/releases/latest";
const GITHUB_USER_AGENT: &str = "Zenith-Converter/1.0";

static CORE_INSTALLING: AtomicBool = AtomicBool::new(false);
static ACTIVE_ENGINE_OPS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
type CliVersionCacheEntry = (PathBuf, u64, Option<std::time::SystemTime>, String);
static CACHED_CLI_VERSION: OnceLock<Mutex<Option<CliVersionCacheEntry>>> = OnceLock::new();

fn active_engine_ops_set() -> &'static Mutex<HashSet<String>> {
    ACTIVE_ENGINE_OPS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn cli_version_cache() -> &'static Mutex<Option<CliVersionCacheEntry>> {
    CACHED_CLI_VERSION.get_or_init(|| Mutex::new(None))
}

struct CoreInstallingGuard;

impl Drop for CoreInstallingGuard {
    fn drop(&mut self) {
        CORE_INSTALLING.store(false, Ordering::SeqCst);
    }
}

struct ActiveEngineOpGuard {
    id: String,
}

impl Drop for ActiveEngineOpGuard {
    fn drop(&mut self) {
        if let Ok(mut ops) = active_engine_ops_set().lock() {
            ops.remove(&self.id);
        }
    }
}

pub fn compute_sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[derive(Deserialize)]
struct RawEnginesListDoc {
    engines: Vec<RawEngineEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEngineEntry {
    id: String,
    status: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    downloadable: bool,
    #[serde(default, alias = "download_size")]
    download_size: u64,
    #[serde(default, alias = "installed_size")]
    installed_size: u64,
    #[serde(default)]
    converters: Vec<String>,
    #[serde(default)]
    outdated: bool,
    #[serde(default, alias = "from_system")]
    from_system: bool,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default, alias = "unavailable_reason")]
    unavailable_reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEngineProgressLine {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    stage: Option<String>,
    #[serde(default)]
    component: Option<String>,
    #[serde(default)]
    fraction: Option<f64>,
    #[serde(default, alias = "bytes_done")]
    bytes_done: u64,
    #[serde(default, alias = "bytes_total")]
    bytes_total: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEngineCommandResult {
    // Deserialized from engine JSON schema; kept for serde completeness.
    #[allow(dead_code)]
    id: String,
    state: String,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default, alias = "error_key")]
    error_key: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubRelease {
    // Deserialized from GitHub Releases API; kept for serde completeness.
    #[allow(dead_code)]
    tag_name: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

pub fn parse_engines_list_json(raw_json: &str) -> Result<Vec<EnginePackInfo>, String> {
    let trimmed = raw_json.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Err("Empty engines JSON response".to_string());
    }

    let doc: RawEnginesListDoc =
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid engines JSON: {e}"))?;

    Ok(doc
        .engines
        .into_iter()
        .map(|entry| {
            let normalized_status = match entry.status.trim().to_ascii_lowercase().as_str() {
                "not_installed" => "notinstalled".to_string(),
                other => other.to_string(),
            };
            EnginePackInfo {
                id: entry.id.trim().to_string(),
                status: normalized_status,
                version: entry.version.filter(|v| !v.trim().is_empty()),
                downloadable: entry.downloadable,
                download_size: entry.download_size,
                installed_size: entry.installed_size,
                converters: entry.converters,
                outdated: entry.outdated,
                from_system: entry.from_system,
                folder: entry.folder.filter(|f| !f.trim().is_empty()),
                unavailable_reason: entry.unavailable_reason.filter(|r| !r.trim().is_empty()),
            }
        })
        .collect())
}

pub fn parse_engine_progress_line(line: &str) -> Option<EngineInstallProgressEvent> {
    let trimmed = line.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() || !trimmed.starts_with('{') {
        return None;
    }

    let raw: RawEngineProgressLine = serde_json::from_str(trimmed).ok()?;
    let id = raw.id?.trim().to_string();
    let stage = raw.stage?.trim().to_string();
    if id.is_empty() || stage.is_empty() {
        return None;
    }
    let fraction_raw = raw.fraction?;
    if !fraction_raw.is_finite() {
        return None;
    }
    let component = raw
        .component
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| id.clone());

    Some(EngineInstallProgressEvent {
        id,
        stage,
        component,
        fraction: fraction_raw.clamp(0.0, 1.0),
        bytes_done: raw.bytes_done,
        bytes_total: raw.bytes_total,
    })
}

pub fn validate_engine_id(id: &str) -> Result<&str, String> {
    if id.is_empty()
        || id.len() > 64
        || id.starts_with('-')
        || id.ends_with('-')
        || id.contains("--")
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(format!("INVALID_ENGINE_ID: Invalid engine pack id '{id}'"));
    }
    Ok(id)
}

pub fn fallback_engine_catalog() -> Vec<EnginePackInfo> {
    struct Spec {
        id: &'static str,
        version: &'static str,
        download_size: u64,
        installed_size: u64,
        converter: &'static str,
    }

    const SPECS: &[Spec] = &[
        Spec {
            id: "libreoffice",
            version: "26.2.6",
            download_size: 422_969_790,
            installed_size: 1_265_000_000,
            converter: "libreoffice",
        },
        Spec {
            id: "pandoc",
            version: "3.13",
            download_size: 42_983_200,
            installed_size: 236_000_000,
            converter: "pandoc",
        },
        Spec {
            id: "ghostscript",
            version: "10.08.0",
            download_size: 19_978_812,
            installed_size: 31_000_000,
            converter: "ghostscript",
        },
        Spec {
            id: "ffmpeg",
            version: "9.1",
            download_size: 104_990_867,
            installed_size: 272_000_000,
            converter: "ffmpeg",
        },
        Spec {
            id: "calibre",
            version: "9.17.0",
            download_size: 240_201_728,
            installed_size: 663_000_000,
            converter: "calibre",
        },
        Spec {
            id: "weasyprint",
            version: "70.0",
            download_size: 32_271_073,
            installed_size: 65_000_000,
            converter: "weasyprint",
        },
        Spec {
            id: "tesseract",
            version: "5.4.0.20240606",
            download_size: 50_175_248,
            installed_size: 168_000_000,
            converter: "tesseract",
        },
        Spec {
            id: "upscayl-bin",
            version: "20251207",
            download_size: 3_218_696,
            installed_size: 8_600_000,
            converter: "upscaler",
        },
        Spec {
            id: "whisper",
            version: "b5454",
            download_size: 156_880_105,
            installed_size: 156_880_105,
            converter: "whisper",
        },
        Spec {
            id: "exiftool",
            version: "13.60",
            download_size: 11_198_064,
            installed_size: 30_000_000,
            converter: "exiftool",
        },
    ];

    SPECS
        .iter()
        .map(|s| EnginePackInfo {
            id: s.id.to_string(),
            status: "notinstalled".to_string(),
            version: Some(s.version.to_string()),
            downloadable: true,
            download_size: s.download_size,
            installed_size: s.installed_size,
            converters: vec![s.converter.to_string()],
            outdated: false,
            from_system: false,
            folder: None,
            unavailable_reason: None,
        })
        .collect()
}

fn is_valid_sha256_hex(val: &str) -> bool {
    val.len() == 64 && val.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_sha256_sums_entry(sums_text: &str, target_filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim().trim_start_matches('\u{feff}');
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((hash_part, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        let hash = hash_part.trim();
        if !is_valid_sha256_hex(hash) {
            continue;
        }
        let file_part = rest.trim().trim_start_matches('*');
        if file_part.eq_ignore_ascii_case(target_filename) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn parse_github_digest(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    let hex = raw
        .strip_prefix("sha256:")
        .or_else(|| raw.strip_prefix("SHA256:"))?;
    if is_valid_sha256_hex(hex) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

fn select_windows_portable_asset(assets: &[GitHubAsset], is_arm64: bool) -> Option<&GitHubAsset> {
    if is_arm64 {
        if let Some(arm) = assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with("-win-arm64-portable.zip"))
        {
            return Some(arm);
        }
    }
    assets.iter().find(|a| {
        let lower = a.name.to_ascii_lowercase();
        lower.ends_with("-win-portable.zip") && !lower.contains("-arm64-")
    })
}

fn find_windows_checksum_asset(assets: &[GitHubAsset]) -> Option<&GitHubAsset> {
    assets.iter().find(|a| {
        let lower = a.name.to_ascii_lowercase();
        !lower.ends_with(".sig")
            && !lower.contains("-linux-")
            && !lower.contains("-osx-")
            && !lower.contains("-arm64-")
            && (lower.ends_with("-sha256sums.txt") || lower == "sha256sums.txt")
    })
}

fn emit_core_progress(app: &AppHandle, stage: &str, fraction: f64, message: impl Into<String>) {
    let _ = app.emit(
        "converter-core-progress",
        CoreInstallProgressEvent {
            stage: stage.to_string(),
            fraction: fraction.clamp(0.0, 1.0),
            message: message.into(),
        },
    );
}

fn ensure_converter_dirs(paths: &ConverterPaths) -> Result<(), String> {
    for dir in [
        &paths.root,
        &paths.bin_dir,
        &paths.engines_dir,
        &paths.downloads_dir,
    ] {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Failed to prepare converter folder {}: {e}", dir.display()))?;
    }
    Ok(())
}

async fn query_cli_version(paths: &ConverterPaths) -> Option<String> {
    if !paths.cli_exe.is_file() {
        return None;
    }
    let meta = std::fs::metadata(&paths.cli_exe).ok()?;
    let file_len = meta.len();
    let modified = meta.modified().ok();
    if let Ok(cache) = cli_version_cache().lock() {
        if let Some((cached_path, cached_len, cached_mod, cached_ver)) = cache.as_ref() {
            if cached_path == &paths.cli_exe && *cached_len == file_len && *cached_mod == modified
            {
                return Some(cached_ver.clone());
            }
        }
    }

    let args = vec!["version".to_string()];
    let std_cmd = build_cli_command(&paths.cli_exe, &args, paths);
    let mut cmd = tokio::process::Command::from(std_cmd);
    cmd.kill_on_drop(true);
    let output = cmd.output().await.ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().map(str::trim).find(|l| !l.is_empty())?;
    let version = line
        .strip_prefix("filee ")
        .unwrap_or(line)
        .trim()
        .to_string();
    if version.is_empty() {
        return None;
    }
    if let Ok(mut cache) = cli_version_cache().lock() {
        *cache = Some((paths.cli_exe.clone(), file_len, modified, version.clone()));
    }
    Some(version)
}

fn find_bundled_converter_dir(app: &AppHandle) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(res_dir) = app.path().resource_dir() {
        candidates.push(res_dir.join("resources").join("converter"));
        candidates.push(res_dir.join("converter"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("resources").join("converter"));
            candidates.push(dir.join("converter"));
            if let Some(target_parent) = dir.parent().and_then(|p| p.parent()) {
                candidates.push(target_parent.join("resources").join("converter"));
            }
        }
    }

    candidates
        .into_iter()
        .find(|dir| dir.join("filee-cli.exe").is_file())
}

fn copy_dir_skipping_portable(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("Failed to create directory {}: {e}", dst.display()))?;
    let entries = std::fs::read_dir(src)
        .map_err(|e| format!("Failed to read directory {}: {e}", src.display()))?;

    for entry_res in entries {
        let entry = entry_res.map_err(|e| format!("Failed to inspect directory entry: {e}"))?;
        let file_name = entry.file_name();
        let lower = file_name.to_string_lossy().to_ascii_lowercase();
        if lower == "filee.portable" {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(&file_name);
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Failed to check entry type: {e}"))?;
        if file_type.is_dir() {
            copy_dir_skipping_portable(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            std::fs::copy(&src_path, &dst_path)
                .map_err(|e| format!("Failed to copy {}: {e}", src_path.display()))?;
        }
    }
    Ok(())
}

fn promote_staging_to_bin_dir(staging_dir: &Path, bin_dir: &Path) -> Result<(), String> {
    if !staging_dir.join("filee-cli.exe").is_file() {
        let mut nested_root: Option<PathBuf> = None;
        if let Ok(entries) = std::fs::read_dir(staging_dir) {
            for entry in entries.flatten() {
                let candidate = entry.path();
                if candidate.is_dir() && candidate.join("filee-cli.exe").is_file() {
                    nested_root = Some(candidate);
                    break;
                }
            }
        }
        if let Some(inner) = nested_root {
            let flattened = staging_dir.with_file_name("bin.flattened");
            if flattened.exists() {
                let _ = std::fs::remove_dir_all(&flattened);
            }
            copy_dir_skipping_portable(&inner, &flattened)?;
            let _ = std::fs::remove_dir_all(staging_dir);
            std::fs::rename(&flattened, staging_dir)
                .map_err(|e| format!("Failed to normalize staged runtime folder: {e}"))?;
        }
    }

    if !staging_dir.join("filee-cli.exe").is_file() {
        return Err("INVALID_ARCHIVE: filee-cli.exe was not found inside archive".to_string());
    }

    let backup_dir = bin_dir.with_file_name("bin.backup");
    if backup_dir.exists() {
        let _ = std::fs::remove_dir_all(&backup_dir);
    }

    let had_existing = bin_dir.exists();
    if had_existing {
        std::fs::rename(bin_dir, &backup_dir).map_err(|e| {
            format!(
                "Failed to replace existing converter runtime (close running conversions and retry): {e}"
            )
        })?;
    }

    if let Err(e) = std::fs::rename(staging_dir, bin_dir) {
        if had_existing && backup_dir.exists() {
            let _ = std::fs::rename(&backup_dir, bin_dir);
        }
        return Err(format!("Failed to finalize converter runtime folder: {e}"));
    }

    if backup_dir.exists() {
        let _ = std::fs::remove_dir_all(&backup_dir);
    }
    if let Ok(mut cache) = cli_version_cache().lock() {
        *cache = None;
    }
    Ok(())
}

fn extract_portable_zip_verified_with_hook<F: FnOnce()>(
    zip_path: &Path,
    staging_dir: &Path,
    bin_dir: &Path,
    expected_sha256: &str,
    expected_size: u64,
    on_verified: F,
) -> Result<(), String> {
    if !is_valid_sha256_hex(expected_sha256) {
        return Err(
            "INTEGRITY_ERROR: Missing or malformed expected SHA-256 checksum for converter runtime archive."
                .to_string(),
        );
    }

    let zip_bytes = std::fs::read(zip_path)
        .map_err(|e| format!("Failed to read downloaded runtime archive: {e}"))?;
    if expected_size > 0 && zip_bytes.len() as u64 != expected_size {
        return Err(format!(
            "INTEGRITY_ERROR: Downloaded archive size mismatch (got {} bytes, expected {expected_size})",
            zip_bytes.len()
        ));
    }

    let actual_hex = compute_sha256_hex(&zip_bytes);
    if !actual_hex.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "INTEGRITY_ERROR: Converter runtime archive SHA-256 mismatch (expected {expected_sha256}, got {actual_hex})"
        ));
    }

    on_verified();

    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| format!("INVALID_ARCHIVE: Downloaded file is not a valid zip: {e}"))?;

    if staging_dir.exists() {
        std::fs::remove_dir_all(staging_dir)
            .map_err(|e| format!("Failed to clear staging directory: {e}"))?;
    }
    std::fs::create_dir_all(staging_dir)
        .map_err(|e| format!("Failed to create staging directory: {e}"))?;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("Failed to read zip entry: {e}"))?;
        let Some(enclosed) = entry.enclosed_name() else {
            return Err("INTEGRITY_ERROR: Zip archive contains unsafe path traversal".to_string());
        };
        if enclosed
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err("INTEGRITY_ERROR: Zip archive contains invalid path component".to_string());
        }
        let file_name_lower = enclosed
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if file_name_lower == "filee.portable" {
            continue;
        }

        let target_path = staging_dir.join(&enclosed);
        if entry.is_dir() {
            std::fs::create_dir_all(&target_path)
                .map_err(|e| format!("Failed to create folder {}: {e}", target_path.display()))?;
        } else {
            if let Some(parent) = target_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create parent folder: {e}"))?;
            }
            let mut out_file = std::fs::File::create(&target_path)
                .map_err(|e| format!("Failed to write {}: {e}", target_path.display()))?;
            std::io::copy(&mut entry, &mut out_file)
                .map_err(|e| format!("Failed to extract {}: {e}", target_path.display()))?;
        }
    }

    promote_staging_to_bin_dir(staging_dir, bin_dir)
}

#[cfg(test)]
fn extract_portable_zip_verified(
    zip_path: &Path,
    staging_dir: &Path,
    bin_dir: &Path,
    expected_sha256: &str,
    expected_size: u64,
) -> Result<(), String> {
    extract_portable_zip_verified_with_hook(
        zip_path,
        staging_dir,
        bin_dir,
        expected_sha256,
        expected_size,
        || {},
    )
}

fn resolve_expected_sha256(
    sums_sha: Option<String>,
    digest_sha: Option<String>,
    asset_name: &str,
) -> Result<String, String> {
    match (sums_sha, digest_sha) {
        (Some(s), Some(d)) if !s.eq_ignore_ascii_case(&d) => Err(
            "INTEGRITY_ERROR: Release SHA256SUMS and GitHub asset digest disagree.".to_string(),
        ),
        (Some(s), _) => Ok(s.to_ascii_lowercase()),
        (None, Some(d)) => Ok(d.to_ascii_lowercase()),
        (None, None) => Err(format!(
            "INTEGRITY_ERROR: No SHA-256 checksum published for {asset_name}. Refusing unverified download."
        )),
    }
}

fn map_github_reqwest_error(context: &str, err: reqwest::Error) -> String {
    if err.is_connect() || err.is_timeout() {
        format!(
            "NETWORK_ERROR: Offline or network timeout while {context}. Check your internet connection ({err})."
        )
    } else {
        format!("NETWORK_ERROR: Request failed while {context}: {err}")
    }
}

fn check_github_response_status(resp: &reqwest::Response, context: &str) -> Result<(), String> {
    let status = resp.status();
    if status.is_success() {
        return Ok(());
    }
    let remaining = resp
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok());
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || (status == reqwest::StatusCode::FORBIDDEN && remaining == Some("0"))
        || status == reqwest::StatusCode::FORBIDDEN
    {
        return Err(format!(
            "RATE_LIMITED: GitHub API rate limit or access restriction ({status}) while {context}. Please wait a bit and try again."
        ));
    }
    Err(format!(
        "RELEASE_FETCH_ERROR: GitHub returned HTTP {status} while {context}."
    ))
}

async fn ensure_core_inner(
    app: &AppHandle,
    paths: &ConverterPaths,
) -> Result<ConverterRuntimeStatus, String> {
    ensure_converter_dirs(paths)?;

    if paths.cli_exe.is_file() {
        let version = query_cli_version(paths).await;
        emit_core_progress(app, "ready", 1.0, "Converter runtime is ready");
        return Ok(ConverterRuntimeStatus {
            core_installed: true,
            version,
            cli_path: paths.cli_exe.to_string_lossy().to_string(),
            installing: false,
        });
    }

    let staging_dir = paths.root.join("bin.staging");
    if let Some(bundled_dir) = find_bundled_converter_dir(app) {
        emit_core_progress(app, "copying", 0.35, "Installing bundled converter runtime...");
        let bin_dir = paths.bin_dir.clone();
        let staging_clone = staging_dir.clone();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            if staging_clone.exists() {
                let _ = std::fs::remove_dir_all(&staging_clone);
            }
            copy_dir_skipping_portable(&bundled_dir, &staging_clone)?;
            promote_staging_to_bin_dir(&staging_clone, &bin_dir)
        })
        .await
        .map_err(|e| format!("Bundled runtime setup task failed: {e}"))??;

        let version = query_cli_version(paths).await;
        emit_core_progress(app, "ready", 1.0, "Converter runtime is ready");
        return Ok(ConverterRuntimeStatus {
            core_installed: true,
            version,
            cli_path: paths.cli_exe.to_string_lossy().to_string(),
            installing: false,
        });
    }

    emit_core_progress(app, "checking", 0.05, "Checking latest Filee release...");
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .user_agent(GITHUB_USER_AGENT)
        .build()
        .map_err(|e| format!("HTTP client initialization failed: {e}"))?;

    let release_resp = client
        .get(FILEE_LATEST_RELEASE_URL)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|e| map_github_reqwest_error("checking Filee releases", e))?;
    check_github_response_status(&release_resp, "checking Filee releases")?;

    let release: GitHubRelease = release_resp
        .json()
        .await
        .map_err(|e| format!("RELEASE_FETCH_ERROR: Invalid GitHub release payload: {e}"))?;

    let is_arm64 = cfg!(target_arch = "aarch64");
    let portable_asset = select_windows_portable_asset(&release.assets, is_arm64)
        .ok_or_else(|| {
            "RELEASE_ASSET_MISSING: No Windows Portable archive found in the latest Filee release."
                .to_string()
        })?
        .clone();

    let digest_sha = parse_github_digest(portable_asset.digest.as_deref());
    let sums_sha = if let Some(sums_asset) = find_windows_checksum_asset(&release.assets) {
        let sums_resp = client
            .get(&sums_asset.browser_download_url)
            .timeout(Duration::from_secs(25))
            .send()
            .await
            .map_err(|e| map_github_reqwest_error("downloading release checksums", e))?;
        check_github_response_status(&sums_resp, "downloading release checksums")?;
        let sums_text = sums_resp
            .text()
            .await
            .map_err(|e| format!("Failed to read SHA256SUMS text: {e}"))?;
        Some(
            parse_sha256_sums_entry(&sums_text, &portable_asset.name).ok_or_else(|| {
                format!(
                    "INTEGRITY_ERROR: Checksum entry for {} missing from {}",
                    portable_asset.name, sums_asset.name
                )
            })?,
        )
    } else {
        None
    };

    let expected_sha256 = resolve_expected_sha256(sums_sha, digest_sha, &portable_asset.name)?;

    let zip_part = paths.downloads_dir.join("filee-portable.zip.part");
    if tokio::fs::try_exists(&zip_part).await.unwrap_or(false) {
        let _ = tokio::fs::remove_file(&zip_part).await;
    }

    emit_core_progress(
        app,
        "downloading",
        0.10,
        format!("Downloading {}...", portable_asset.name),
    );

    let dl_resp = client
        .get(&portable_asset.browser_download_url)
        .send()
        .await
        .map_err(|e| map_github_reqwest_error("downloading Filee runtime", e))?;
    check_github_response_status(&dl_resp, "downloading Filee runtime")?;

    let content_len = dl_resp
        .content_length()
        .or((portable_asset.size > 0).then_some(portable_asset.size));

    {
        let mut out_file = tokio::fs::File::create(&zip_part)
            .await
            .map_err(|e| format!("Failed to create download file {}: {e}", zip_part.display()))?;
        let mut stream = dl_resp.bytes_stream();
        let mut downloaded: u64 = 0;
        let mut last_emit = Instant::now();

        while let Some(chunk_res) = stream.next().await {
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(e) => {
                    drop(out_file);
                    let _ = tokio::fs::remove_file(&zip_part).await;
                    return Err(map_github_reqwest_error("streaming Filee runtime", e));
                }
            };
            if let Err(e) = out_file.write_all(&chunk).await {
                drop(out_file);
                let _ = tokio::fs::remove_file(&zip_part).await;
                return Err(format!("Disk write failed while saving Filee runtime: {e}"));
            }
            downloaded += chunk.len() as u64;

            if last_emit.elapsed() >= Duration::from_millis(120) {
                let dl_ratio = content_len
                    .filter(|&total| total > 0)
                    .map(|total| (downloaded as f64 / total as f64).clamp(0.0, 1.0))
                    .unwrap_or(0.5);
                let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                let msg = if let Some(total) = content_len.filter(|&t| t > 0) {
                    let mb_total = total as f64 / (1024.0 * 1024.0);
                    format!("Downloading runtime ({mb_done:.1} / {mb_total:.1} MB)...")
                } else {
                    format!("Downloading runtime ({mb_done:.1} MB)...")
                };
                emit_core_progress(app, "downloading", 0.10 + dl_ratio * 0.68, msg);
                last_emit = Instant::now();
            }
        }
        if let Err(e) = out_file.flush().await {
            drop(out_file);
            let _ = tokio::fs::remove_file(&zip_part).await;
            return Err(format!("Disk flush failed for runtime archive: {e}"));
        }
    }

    emit_core_progress(app, "verifying", 0.82, "Verifying archive integrity...");
    let zip_part_clone = zip_part.clone();
    let staging_clone = staging_dir.clone();
    let bin_dir_clone = paths.bin_dir.clone();
    let expected_size = portable_asset.size;
    let app_clone = app.clone();

    let extract_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
        let res = extract_portable_zip_verified_with_hook(
            &zip_part_clone,
            &staging_clone,
            &bin_dir_clone,
            &expected_sha256,
            expected_size,
            || {
                emit_core_progress(&app_clone, "extracting", 0.88, "Extracting converter runtime...");
            },
        );
        let _ = std::fs::remove_file(&zip_part_clone);
        if staging_clone.exists() {
            let _ = std::fs::remove_dir_all(&staging_clone);
        }
        res
    })
    .await
    .map_err(|e| format!("Archive extraction task failed: {e}"))?;

    extract_res?;

    let version = query_cli_version(paths).await;
    emit_core_progress(app, "ready", 1.0, "Converter runtime is ready");
    Ok(ConverterRuntimeStatus {
        core_installed: paths.cli_exe.is_file(),
        version,
        cli_path: paths.cli_exe.to_string_lossy().to_string(),
        installing: false,
    })
}

async fn list_engines_via_cli(paths: &ConverterPaths) -> Result<Vec<EnginePackInfo>, String> {
    let args = vec!["engines".to_string(), "--json".to_string()];
    let std_cmd = build_cli_command(&paths.cli_exe, &args, paths);
    let mut cmd = tokio::process::Command::from(std_cmd);
    cmd.kill_on_drop(true);

    let output = cmd
        .output()
        .await
        .map_err(|e| format!("CLI_SPAWN_FAILED: Failed to query converter engines: {e}"))?;

    if !output.status.success() {
        let stderr_str = String::from_utf8_lossy(&output.stderr);
        return Err(format_cli_error(
            "ENGINES_LIST_FAILED",
            "Failed to query optional converter packs",
            &stderr_str,
        ));
    }

    let stdout_str = String::from_utf8_lossy(&output.stdout);
    parse_engines_list_json(&stdout_str)
}

#[derive(Copy, Clone)]
enum EngineAction {
    Install,
    Remove,
}

impl EngineAction {
    fn verb(self) -> &'static str {
        match self {
            EngineAction::Install => "install",
            EngineAction::Remove => "remove",
        }
    }
}

fn parse_engine_command_result(stdout_bytes: &[u8]) -> Option<RawEngineCommandResult> {
    let text = String::from_utf8_lossy(stdout_bytes);
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

async fn run_engine_subcommand(
    app: AppHandle,
    id: &str,
    action: EngineAction,
) -> Result<EnginePackInfo, String> {
    let valid_id = validate_engine_id(id)?;
    let paths = resolve_converter_paths(&app)?;
    ensure_converter_dirs(&paths)?;

    if !paths.cli_exe.is_file() {
        return Err(format!(
            "CORE_NOT_INSTALLED: Converter runtime missing at {}",
            paths.cli_exe.display()
        ));
    }

    {
        let mut ops = active_engine_ops_set()
            .lock()
            .map_err(|_| "Engine operations lock poisoned".to_string())?;
        if !ops.insert(valid_id.to_string()) {
            return Err(format!(
                "ENGINE_OP_IN_PROGRESS: An operation for '{valid_id}' is already running."
            ));
        }
    }
    let _op_guard = ActiveEngineOpGuard {
        id: valid_id.to_string(),
    };

    let args = vec![
        "engines".to_string(),
        action.verb().to_string(),
        valid_id.to_string(),
        "--json".to_string(),
    ];
    let std_cmd = build_cli_command(&paths.cli_exe, &args, &paths);
    let mut cmd = tokio::process::Command::from(std_cmd);
    cmd.kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("CLI_SPAWN_FAILED: Failed to run engine command: {e}"))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let read_stdout = async move {
        let mut bytes = Vec::new();
        if let Some(out) = stdout {
            let mut limited = out.take(MAX_STDOUT_BYTES as u64);
            let _ = limited.read_to_end(&mut bytes).await;
        }
        bytes
    };

    let app_for_stderr = app.clone();
    let read_stderr = async move {
        let mut tail = VecDeque::with_capacity(MAX_STDERR_TAIL_LINES);
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::with_capacity(512);
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) => break,
                    Ok(_) => {
                        if buf.len() > MAX_STDERR_LINE_BYTES {
                            buf.truncate(MAX_STDERR_LINE_BYTES);
                        }
                        let line = String::from_utf8_lossy(&buf);
                        if let Some(ev) = parse_engine_progress_line(&line) {
                            let _ = app_for_stderr.emit("converter-engine-progress", ev);
                        } else {
                            push_stderr_tail(&mut tail, &line);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        tail.into_iter().collect::<Vec<_>>().join(" | ")
    };

    let (stdout_bytes, stderr_tail) = futures_util::future::join(read_stdout, read_stderr).await;
    let status = child
        .wait()
        .await
        .map_err(|e| format!("CLI_WAIT_FAILED: {e}"))?;

    let cmd_res = parse_engine_command_result(&stdout_bytes);
    if !status.success() {
        let err_detail = cmd_res
            .as_ref()
            .and_then(|r| r.error.as_deref().or(r.reason.as_deref()))
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| stderr_tail.clone());
        let code_label = cmd_res
            .as_ref()
            .and_then(|r| r.error_key.as_deref())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(match action {
                EngineAction::Install => "ENGINE_INSTALL_FAILED",
                EngineAction::Remove => "ENGINE_REMOVE_FAILED",
            });
        return Err(format_cli_error(
            code_label,
            &format!("Engine {} failed for {valid_id}", action.verb()),
            &err_detail,
        ));
    }

    if let Some(ref r) = cmd_res {
        if r.state == "failed" || r.state == "cancelled" {
            let detail = r
                .error
                .as_deref()
                .or(r.reason.as_deref())
                .unwrap_or(&stderr_tail);
            return Err(format_cli_error(
                "ENGINE_OP_FAILED",
                &format!("Engine {} failed for {valid_id}", action.verb()),
                detail,
            ));
        }
    }

    let updated = list_engines_via_cli(&paths).await?;
    updated
        .into_iter()
        .find(|e| e.id.eq_ignore_ascii_case(valid_id))
        .ok_or_else(|| format!("ENGINE_NOT_FOUND: Pack '{valid_id}' missing from engines list"))
}

#[tauri::command]
pub async fn converter_status(app: AppHandle) -> Result<ConverterRuntimeStatus, String> {
    let paths = resolve_converter_paths(&app)?;
    let core_installed = paths.cli_exe.is_file();
    let version = if core_installed {
        query_cli_version(&paths).await
    } else {
        None
    };
    Ok(ConverterRuntimeStatus {
        core_installed,
        version,
        cli_path: paths.cli_exe.to_string_lossy().to_string(),
        installing: CORE_INSTALLING.load(Ordering::SeqCst),
    })
}

#[tauri::command]
pub async fn converter_ensure_core(app: AppHandle) -> Result<ConverterRuntimeStatus, String> {
    if CORE_INSTALLING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(
            "CORE_INSTALL_IN_PROGRESS: Core converter runtime setup is already in progress."
                .to_string(),
        );
    }
    let _guard = CoreInstallingGuard;

    let paths = resolve_converter_paths(&app)?;
    match ensure_core_inner(&app, &paths).await {
        Ok(status) => {
            if status.core_installed {
                let app_clone = app.clone();
                let paths_clone = paths.clone();
                tauri::async_runtime::spawn(async move {
                    let st = tokio::task::spawn_blocking({
                        let p = paths_clone.clone();
                        move || load_converter_state(&p)
                    })
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
                    let statuses = reconcile_watches(app_clone.clone(), paths_clone, st).await;
                    let _ = app_clone.emit("converter-watch-status", &statuses);
                });
            }
            Ok(status)
        }
        Err(err) => {
            emit_core_progress(&app, "error", 0.0, err.clone());
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn converter_list_engines(app: AppHandle) -> Result<Vec<EnginePackInfo>, String> {
    let paths = resolve_converter_paths(&app)?;
    if !paths.cli_exe.is_file() {
        return Ok(fallback_engine_catalog());
    }
    list_engines_via_cli(&paths).await
}

#[tauri::command]
pub async fn converter_install_engine(
    app: AppHandle,
    id: String,
) -> Result<EnginePackInfo, String> {
    run_engine_subcommand(app, &id, EngineAction::Install).await
}

#[tauri::command]
pub async fn converter_remove_engine(
    app: AppHandle,
    id: String,
) -> Result<EnginePackInfo, String> {
    run_engine_subcommand(app, &id, EngineAction::Remove).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parse_engines_list_json_extracts_status_and_sizes() {
        let raw = r#"{
            "platform": "win-x64",
            "engines": [
                {
                    "id": "libreoffice",
                    "status": "notinstalled",
                    "version": "26.2.6",
                    "downloadable": true,
                    "downloadSize": 422969790,
                    "installedSize": 1265000000,
                    "converters": ["libreoffice"]
                },
                {
                    "id": "ffmpeg",
                    "status": "installed",
                    "outdated": false,
                    "version": "9.1",
                    "downloadable": true,
                    "downloadSize": 104990867,
                    "installedSize": 272000000,
                    "converters": ["ffmpeg"]
                },
                {
                    "id": "pandoc",
                    "status": "owncopy",
                    "fromSystem": true,
                    "folder": "C:\\Program Files\\Pandoc",
                    "version": "3.13",
                    "downloadable": true,
                    "downloadSize": 42983200,
                    "installedSize": 236000000,
                    "converters": ["pandoc"]
                },
                {
                    "id": "upscayl-bin",
                    "status": "notinstalled",
                    "downloadable": false,
                    "unavailableReason": "No Filee download is available for win-arm64.",
                    "converters": ["upscaler"]
                }
            ]
        }"#;

        let parsed = parse_engines_list_json(raw).expect("valid engines json");
        assert_eq!(parsed.len(), 4);

        assert_eq!(
            parsed[0],
            EnginePackInfo {
                id: "libreoffice".to_string(),
                status: "notinstalled".to_string(),
                version: Some("26.2.6".to_string()),
                downloadable: true,
                download_size: 422_969_790,
                installed_size: 1_265_000_000,
                converters: vec!["libreoffice".to_string()],
                outdated: false,
                from_system: false,
                folder: None,
                unavailable_reason: None,
            }
        );
        assert_eq!(parsed[1].status, "installed");
        assert!(!parsed[1].outdated);
        assert_eq!(parsed[1].download_size, 104_990_867);

        assert_eq!(parsed[2].status, "owncopy");
        assert!(parsed[2].from_system);
        assert_eq!(
            parsed[2].folder.as_deref(),
            Some(r"C:\Program Files\Pandoc")
        );

        assert!(!parsed[3].downloadable);
        assert_eq!(
            parsed[3].unavailable_reason.as_deref(),
            Some("No Filee download is available for win-arm64.")
        );

        assert!(parse_engines_list_json("").is_err());
        assert!(parse_engines_list_json("not json").is_err());
        assert!(parse_engines_list_json("{}").is_err());
    }

    #[test]
    fn parse_engine_progress_line_handles_download_and_noise() {
        assert_eq!(
            parse_engine_progress_line(
                r#"{"id":"ffmpeg","stage":"downloading","component":"ffmpeg","fraction":0.45,"bytesDone":450,"bytesTotal":1000}"#
            ),
            Some(EngineInstallProgressEvent {
                id: "ffmpeg".to_string(),
                stage: "downloading".to_string(),
                component: "ffmpeg".to_string(),
                fraction: 0.45,
                bytes_done: 450,
                bytes_total: 1000,
            })
        );

        assert_eq!(
            parse_engine_progress_line(
                r#"  {"id":"libreoffice","stage":"unpacking","component":"h2orestart","fraction":1.2,"bytesDone":611297,"bytesTotal":611297}  "#
            ),
            Some(EngineInstallProgressEvent {
                id: "libreoffice".to_string(),
                stage: "unpacking".to_string(),
                component: "h2orestart".to_string(),
                fraction: 1.0,
                bytes_done: 611_297,
                bytes_total: 611_297,
            })
        );

        assert_eq!(parse_engine_progress_line(""), None);
        assert_eq!(parse_engine_progress_line("   \r\n  "), None);
        assert_eq!(parse_engine_progress_line("Downloading ffmpeg..."), None);
        assert_eq!(parse_engine_progress_line(r#"{"id":"ffmpeg""#), None);
        assert_eq!(
            parse_engine_progress_line(r#"{"id":"","stage":"downloading","fraction":0.5}"#),
            None
        );
    }

    #[test]
    fn fallback_engine_catalog_includes_all_ten_windows_packs() {
        let catalog = fallback_engine_catalog();
        let ids: Vec<&str> = catalog.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "libreoffice",
                "pandoc",
                "ghostscript",
                "ffmpeg",
                "calibre",
                "weasyprint",
                "tesseract",
                "upscayl-bin",
                "whisper",
                "exiftool",
            ]
        );
        for pack in catalog {
            assert_eq!(pack.status, "notinstalled");
            assert!(pack.downloadable);
            assert!(pack.download_size > 0);
            assert!(pack.installed_size > 0);
            assert!(!pack.converters.is_empty());
        }
    }

    #[test]
    fn validate_engine_id_accepts_slugs_and_rejects_injection() {
        assert_eq!(validate_engine_id("ffmpeg"), Ok("ffmpeg"));
        assert_eq!(validate_engine_id("upscayl-bin"), Ok("upscayl-bin"));
        assert_eq!(validate_engine_id("7zip"), Ok("7zip"));

        assert!(validate_engine_id("").is_err());
        assert!(validate_engine_id("-").is_err());
        assert!(validate_engine_id("-o").is_err());
        assert!(validate_engine_id("--help").is_err());
        assert!(validate_engine_id("ffmpeg-").is_err());
        assert!(validate_engine_id("foo--bar").is_err());
        assert!(validate_engine_id("FFmpeg").is_err());
        assert!(validate_engine_id("ffmpeg --help").is_err());
        assert!(validate_engine_id("../evil").is_err());
        assert!(validate_engine_id("ffmpeg&calc").is_err());
        assert!(validate_engine_id("ffmpeg_extra").is_err());
    }

    #[test]
    fn parse_sha256_sums_and_select_windows_portable_asset() {
        let sums = "\
# comment line\n\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  Filee-2.5.0-win-Setup.exe\n\
BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB *Filee-2.5.0-win-Portable.zip\n\
cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc  Filee-2.5.0-win-arm64-Portable.zip\n";

        assert_eq!(
            parse_sha256_sums_entry(sums, "Filee-2.5.0-win-Portable.zip").as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(
            parse_sha256_sums_entry(sums, "missing.zip"),
            None
        );

        assert_eq!(
            parse_github_digest(Some(
                "sha256:ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789"
            ))
            .as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert_eq!(parse_github_digest(Some("sha256:short")), None);

        let assets = vec![
            GitHubAsset {
                name: "Filee-2.5.0-linux-x64.tar.gz".to_string(),
                browser_download_url: "https://example.invalid/linux.tar.gz".to_string(),
                size: 100,
                digest: None,
            },
            GitHubAsset {
                name: "Filee-2.5.0-win-arm64-Portable.zip".to_string(),
                browser_download_url: "https://example.invalid/arm64.zip".to_string(),
                size: 200,
                digest: None,
            },
            GitHubAsset {
                name: "Filee-2.5.0-win-Portable.zip".to_string(),
                browser_download_url: "https://example.invalid/x64.zip".to_string(),
                size: 300,
                digest: None,
            },
            GitHubAsset {
                name: "Filee-2.5.0-SHA256SUMS.txt".to_string(),
                browser_download_url: "https://example.invalid/sums.txt".to_string(),
                size: 400,
                digest: None,
            },
            GitHubAsset {
                name: "Filee-2.5.0-SHA256SUMS.txt.sig".to_string(),
                browser_download_url: "https://example.invalid/sums.txt.sig".to_string(),
                size: 500,
                digest: None,
            },
        ];

        assert_eq!(
            select_windows_portable_asset(&assets, false).map(|a| a.name.as_str()),
            Some("Filee-2.5.0-win-Portable.zip")
        );
        assert_eq!(
            select_windows_portable_asset(&assets, true).map(|a| a.name.as_str()),
            Some("Filee-2.5.0-win-arm64-Portable.zip")
        );
        assert_eq!(
            find_windows_checksum_asset(&assets).map(|a| a.name.as_str()),
            Some("Filee-2.5.0-SHA256SUMS.txt")
        );
    }

    #[test]
    fn extract_portable_zip_verifies_sha256_and_skips_portable_marker() {
        let base = std::env::temp_dir().join(format!(
            "zenith_converter_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let zip_path = base.join("portable.zip");
        let staging_dir = base.join("bin.staging");
        let bin_dir = base.join("bin");

        let zip_bytes = {
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut writer = zip::ZipWriter::new(&mut cursor);
                let opts = zip::write::SimpleFileOptions::default();
                writer.start_file("filee-cli.exe", opts).unwrap();
                writer.write_all(b"MZ-stub").unwrap();
                writer.start_file("filee.portable", opts).unwrap();
                writer.write_all(b"").unwrap();
                writer.start_file("engines/rhwp/rhwp.exe", opts).unwrap();
                writer.write_all(b"rhwp-stub").unwrap();
                writer.finish().unwrap();
            }
            cursor.into_inner()
        };
        std::fs::write(&zip_path, &zip_bytes).unwrap();
        let actual_sha = compute_sha256_hex(&zip_bytes);

        let wrong_sha = "0".repeat(64);
        let err = extract_portable_zip_verified(
            &zip_path,
            &staging_dir,
            &bin_dir,
            &wrong_sha,
            zip_bytes.len() as u64,
        )
        .unwrap_err();
        assert!(err.starts_with("INTEGRITY_ERROR:"), "got: {err}");

        let missing_sha_err = extract_portable_zip_verified(
            &zip_path,
            &staging_dir,
            &bin_dir,
            "",
            zip_bytes.len() as u64,
        )
        .unwrap_err();
        assert!(
            missing_sha_err.starts_with("INTEGRITY_ERROR:"),
            "got: {missing_sha_err}"
        );

        extract_portable_zip_verified(
            &zip_path,
            &staging_dir,
            &bin_dir,
            &actual_sha,
            zip_bytes.len() as u64,
        )
        .expect("verified extraction should succeed");

        assert!(bin_dir.join("filee-cli.exe").is_file());
        assert!(bin_dir.join("engines").join("rhwp").join("rhwp.exe").is_file());
        assert!(!bin_dir.join("filee.portable").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_expected_sha256_requires_verified_hash_and_detects_mismatch() {
        let sha_a = "a".repeat(64);
        let sha_b = "b".repeat(64);

        let missing = resolve_expected_sha256(None, None, "Filee-2.5.0-win-Portable.zip")
            .unwrap_err();
        assert!(missing.starts_with("INTEGRITY_ERROR:"), "got: {missing}");

        let disagree = resolve_expected_sha256(
            Some(sha_a.clone()),
            Some(sha_b),
            "Filee-2.5.0-win-Portable.zip",
        )
        .unwrap_err();
        assert!(disagree.starts_with("INTEGRITY_ERROR:"), "got: {disagree}");

        assert_eq!(
            resolve_expected_sha256(
                Some(sha_a.to_ascii_uppercase()),
                Some(sha_a.clone()),
                "Filee-2.5.0-win-Portable.zip",
            ),
            Ok(sha_a.clone())
        );
        assert_eq!(
            resolve_expected_sha256(None, Some(sha_a.clone()), "Filee-2.5.0-win-Portable.zip"),
            Ok(sha_a)
        );
    }
}
