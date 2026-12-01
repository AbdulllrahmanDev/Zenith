use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use tauri::{AppHandle, Emitter};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};

use crate::state::SHUTTING_DOWN;

const SQLITE_OPEN_READONLY: c_int = 1;
const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const FILETIME_UNIX_EPOCH_DIFF_MS: i64 = 11_644_473_600_000;
const MAX_NOTIFICATIONS: usize = 30;
const MAX_TEST_NOTIFICATIONS: usize = 20;

pub static NOTIFICATIONS_ENABLED: AtomicBool = AtomicBool::new(true);
pub static NOTIFICATIONS_NOTCH_ONLY: AtomicBool = AtomicBool::new(true);
pub static NOTIFICATIONS_SILENT: AtomicBool = AtomicBool::new(false);
static SUPPRESS_NATIVE_TOASTS: AtomicBool = AtomicBool::new(false);

static NEXT_TEST_ID: AtomicI64 = AtomicI64::new(-1);
static SNAPSHOT_SEQ: AtomicU64 = AtomicU64::new(0);

static SEEN_IDS: LazyLock<Mutex<HashSet<i64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static LAST_KNOWN_IDS: LazyLock<Mutex<HashSet<i64>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
static DISMISSED_IDS: LazyLock<Mutex<HashSet<i64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static TEST_NOTIFICATIONS: LazyLock<Mutex<Vec<WindowsNotificationItem>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static SUPPRESSED_TOAST_HWNDS: LazyLock<Mutex<Vec<isize>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static TOAST_EVENT_HOOKS: LazyLock<Mutex<Vec<isize>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static LAST_WPN_SIGNATURE: LazyLock<Mutex<Option<WpnDbSignature>>> =
    LazyLock::new(|| Mutex::new(None));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WpnFileSig {
    modified: Option<std::time::SystemTime>,
    len: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WpnDbSignature {
    db: Option<WpnFileSig>,
    wal: Option<WpnFileSig>,
}

fn read_file_sig(path: &Path) -> Option<WpnFileSig> {
    let meta = std::fs::metadata(path).ok()?;
    Some(WpnFileSig {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

fn current_wpn_signature() -> Option<WpnDbSignature> {
    let wpn_dir = wpn_notifications_dir()?;
    Some(WpnDbSignature {
        db: read_file_sig(&wpn_dir.join("wpndatabase.db")),
        wal: read_file_sig(&wpn_dir.join("wpndatabase.db-wal")),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowsNotificationAction {
    pub label: String,
    pub arguments: String,
    pub activation_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowsNotificationItem {
    pub id: i64,
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub attribution: Option<String>,
    pub launch_args: Option<String>,
    pub activation_type: String,
    pub actions: Vec<WindowsNotificationAction>,
    pub arrival_time_ms: i64,
    pub is_test: bool,
}

#[tauri::command]
pub fn get_windows_notification_duration_secs() -> u32 {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_DWORD, REG_VALUE_TYPE,
    };

    let subkey = HSTRING::from("Control Panel\\Accessibility");
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &subkey, Some(0), KEY_READ, &mut hkey) }.is_err()
    {
        return 5;
    }

    let val_name = HSTRING::from("MessageDuration");
    let mut val_type = REG_VALUE_TYPE::default();
    let mut val: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            &val_name,
            None,
            Some(&mut val_type),
            Some((&mut val as *mut u32).cast::<u8>()),
            Some(&mut size),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    if status.is_ok() && val_type == REG_DWORD && size == 4 && val > 0 {
        val.clamp(3, 300)
    } else {
        5
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedToast {
    pub title: String,
    pub body: String,
    pub attribution: Option<String>,
    pub launch_args: Option<String>,
    pub activation_type: String,
    pub actions: Vec<WindowsNotificationAction>,
}

pub fn unix_ms_to_filetime(unix_ms: i64) -> i64 {
    unix_ms
        .saturating_add(FILETIME_UNIX_EPOCH_DIFF_MS)
        .saturating_mul(10_000)
}

pub fn filetime_to_unix_ms(filetime: i64) -> i64 {
    if filetime <= 0 {
        return 0;
    }
    let unix_ms = (filetime / 10_000).saturating_sub(FILETIME_UNIX_EPOCH_DIFF_MS);
    unix_ms.max(0)
}

pub fn unescape_xml(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            let decoded = match entity {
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
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn find_tag_end(xml: &str, start: usize) -> Option<usize> {
    let bytes = xml.as_bytes();
    let mut i = start;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn extract_xml_attr(tag_attrs: &str, attr_name: &str) -> Option<String> {
    let mut i = 0;
    let bytes = tag_attrs.as_bytes();
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = &tag_attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                let val = &tag_attrs[val_start..i];
                if i < bytes.len() {
                    i += 1;
                }
                if name.eq_ignore_ascii_case(attr_name) {
                    return Some(unescape_xml(val));
                }
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                let val = &tag_attrs[val_start..i];
                if name.eq_ignore_ascii_case(attr_name) {
                    return Some(unescape_xml(val));
                }
            }
        } else if i < bytes.len() {
            i += 1;
        }
    }
    None
}

fn strip_cdata(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
    {
        return inner.trim().to_string();
    }
    unescape_xml(trimmed)
}

pub fn parse_toast_xml(payload_xml: &str) -> ParsedToast {
    let mut parsed = ParsedToast {
        activation_type: "foreground".to_string(),
        ..Default::default()
    };
    let mut main_texts: Vec<String> = Vec::new();
    let mut cursor = 0usize;

    while let Some(rel_lt) = payload_xml[cursor..].find('<') {
        let lt = cursor + rel_lt;
        if payload_xml[lt..].starts_with("<!--") {
            if let Some(end) = payload_xml[lt + 4..].find("-->") {
                cursor = lt + 4 + end + 3;
                continue;
            } else {
                break;
            }
        }
        if payload_xml[lt..].starts_with("<![CDATA[") {
            if let Some(end) = payload_xml[lt + 9..].find("]]>") {
                cursor = lt + 9 + end + 3;
                continue;
            } else {
                break;
            }
        }

        let Some(gt) = find_tag_end(payload_xml, lt + 1) else {
            break;
        };
        let raw_tag = payload_xml[lt + 1..gt].trim();
        cursor = gt + 1;

        if raw_tag.is_empty() || raw_tag.starts_with('/') || raw_tag.starts_with('?') {
            continue;
        }

        let self_closing = raw_tag.ends_with('/');
        let tag_body = if self_closing {
            raw_tag[..raw_tag.len() - 1].trim()
        } else {
            raw_tag
        };

        let (tag_name, attrs) = match tag_body.find(|c: char| c.is_ascii_whitespace()) {
            Some(idx) => (&tag_body[..idx], &tag_body[idx..]),
            None => (tag_body, ""),
        };

        if tag_name.eq_ignore_ascii_case("toast") {
            if let Some(launch) = extract_xml_attr(attrs, "launch") {
                let trimmed = launch.trim();
                if !trimmed.is_empty() {
                    parsed.launch_args = Some(trimmed.to_string());
                }
            }
            if let Some(act_type) = extract_xml_attr(attrs, "activationType") {
                let trimmed = act_type.trim();
                if !trimmed.is_empty() {
                    parsed.activation_type = trimmed.to_string();
                }
            }
        } else if tag_name.eq_ignore_ascii_case("text") && !self_closing {
            let close_pos = payload_xml[cursor..]
                .find("</text>")
                .or_else(|| payload_xml[cursor..].find("</TEXT>"));
            if let Some(rel_close) = close_pos {
                let inner = &payload_xml[cursor..cursor + rel_close];
                cursor += rel_close + 7;
                let text = strip_cdata(inner);
                let is_attribution = extract_xml_attr(attrs, "placement")
                    .is_some_and(|p| p.trim().eq_ignore_ascii_case("attribution"));
                if !text.is_empty() {
                    if is_attribution {
                        if parsed.attribution.is_none() {
                            parsed.attribution = Some(text);
                        }
                    } else {
                        main_texts.push(text);
                    }
                }
            }
        } else if tag_name.eq_ignore_ascii_case("action") {
            let label = extract_xml_attr(attrs, "content").unwrap_or_default();
            let arguments = extract_xml_attr(attrs, "arguments").unwrap_or_default();
            let activation_type = extract_xml_attr(attrs, "activationType")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "foreground".to_string());
            let clean_label = label.trim().to_string();
            if !clean_label.is_empty() {
                parsed.actions.push(WindowsNotificationAction {
                    label: clean_label,
                    arguments: arguments.trim().to_string(),
                    activation_type,
                });
            }
        }
    }

    if let Some(first) = main_texts.first() {
        parsed.title = first.clone();
    }
    if main_texts.len() > 1 {
        parsed.body = main_texts[1..].join("\n");
    }

    parsed
}

fn split_camel_and_separators(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    let chars: Vec<char> = raw.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        if ch == '_' || ch == '-' || ch == '.' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            continue;
        }
        if idx > 0
            && ch.is_uppercase()
            && (chars[idx - 1].is_lowercase()
                || (idx + 1 < chars.len()
                    && chars[idx - 1].is_uppercase()
                    && chars[idx + 1].is_lowercase()))
            && !out.ends_with(' ')
        {
            out.push(' ');
        }
        out.push(ch);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn friendly_app_name(app_id: &str) -> String {
    let trimmed = app_id.trim().trim_matches('"');
    if trimmed.is_empty() {
        return "Windows".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();

    if lower == "zenith.test"
        || lower == "io.github.abdulllrahmandev.zenith"
        || lower.ends_with("\\zenith.exe")
        || lower == "zenith.exe"
        || lower == "zenith"
    {
        return "Zenith".to_string();
    }

    let known: &[(&str, &str)] = &[
        ("microsoft.windows.explorer", "File Explorer"),
        ("windows.defender", "Windows Security"),
        ("microsoft.sechealthui", "Windows Security"),
        ("windows.immersivecontrolpanel", "Settings"),
        ("ms-settings", "Settings"),
        ("whatsapp", "WhatsApp"),
        ("discord", "Discord"),
        ("telegram", "Telegram"),
        ("slack", "Slack"),
        ("microsoft.teams", "Microsoft Teams"),
        ("msteams", "Microsoft Teams"),
        ("microsoft.outlook", "Outlook"),
        ("outlookforwindows", "Outlook"),
        ("msedge", "Microsoft Edge"),
        ("microsoft.microsoftedge", "Microsoft Edge"),
        ("google.chrome", "Google Chrome"),
        ("chrome", "Google Chrome"),
        ("firefox", "Firefox"),
        ("spotify", "Spotify"),
        ("visualstudiocode", "VS Code"),
        ("vscode", "VS Code"),
        ("windowsterminal", "Windows Terminal"),
        ("screensketch", "Snipping Tool"),
        ("snippingtool", "Snipping Tool"),
        ("yourphone", "Phone Link"),
        ("microsoft.windowsstore", "Microsoft Store"),
        ("microsoft.windowscommunicationsapps", "Mail & Calendar"),
        ("microsoft.windowsnotepad", "Notepad"),
        ("microsoft.windowscalculator", "Calculator"),
    ];

    for (needle, label) in known {
        if lower.contains(needle) {
            return (*label).to_string();
        }
    }

    if trimmed.contains('\\') || trimmed.contains('/') {
        if let Some(stem) = Path::new(trimmed).file_stem().and_then(|s| s.to_str()) {
            let pretty = split_camel_and_separators(stem);
            if !pretty.is_empty() {
                return pretty;
            }
        }
    }

    // UWP AUMID format: PackageName_PublisherHash!AppId
    let without_bang = trimmed.split('!').next().unwrap_or(trimmed);
    let without_pub = match without_bang.rfind('_') {
        Some(idx) if without_bang.len().saturating_sub(idx) >= 8 => &without_bang[..idx],
        _ => without_bang,
    };
    let segment = without_pub
        .rsplit('.')
        .next()
        .unwrap_or(without_pub)
        .trim();
    let pretty = split_camel_and_separators(segment);
    if pretty.is_empty() {
        trimmed.to_string()
    } else {
        pretty
    }
}

pub fn is_native_toast_popup_window(
    class_name: &str,
    _title: &str,
    exe_name: &str,
    width: i32,
    height: i32,
    ex_style: u32,
) -> bool {
    const WS_EX_TOPMOST_BITS: u32 = 0x0000_0008;
    let is_core_window = class_name == "Windows.UI.Core.CoreWindow";
    let is_shell_host = exe_name.eq_ignore_ascii_case("shellexperiencehost.exe")
        || exe_name.eq_ignore_ascii_case("explorer.exe");
    let is_topmost = (ex_style & WS_EX_TOPMOST_BITS) != 0;
    let is_banner_size = (240..=520).contains(&width) && (55..=340).contains(&height);
    is_core_window && is_shell_host && is_topmost && is_banner_size
}

pub fn is_uri_scheme(value: &str) -> bool {
    let trimmed = value.trim();
    let Some(colon) = trimmed.find(':') else {
        return false;
    };
    if colon < 2 {
        return false;
    }
    let scheme = &trimmed[..colon];
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
}

// --- Dynamic winsqlite3.dll loader ---

type Sqlite3OpenV2 = unsafe extern "C" fn(
    filename: *const c_char,
    pp_db: *mut *mut c_void,
    flags: c_int,
    z_vfs: *const c_char,
) -> c_int;
type Sqlite3BusyTimeout = unsafe extern "C" fn(db: *mut c_void, ms: c_int) -> c_int;
type Sqlite3PrepareV2 = unsafe extern "C" fn(
    db: *mut c_void,
    z_sql: *const c_char,
    n_byte: c_int,
    pp_stmt: *mut *mut c_void,
    pz_tail: *mut *const c_char,
) -> c_int;
type Sqlite3BindInt64 =
    unsafe extern "C" fn(stmt: *mut c_void, idx: c_int, val: i64) -> c_int;
type Sqlite3Step = unsafe extern "C" fn(stmt: *mut c_void) -> c_int;
type Sqlite3ColumnInt64 = unsafe extern "C" fn(stmt: *mut c_void, i_col: c_int) -> i64;
type Sqlite3ColumnText = unsafe extern "C" fn(stmt: *mut c_void, i_col: c_int) -> *const u8;
type Sqlite3ColumnBytes = unsafe extern "C" fn(stmt: *mut c_void, i_col: c_int) -> c_int;
type Sqlite3Finalize = unsafe extern "C" fn(stmt: *mut c_void) -> c_int;
type Sqlite3Close = unsafe extern "C" fn(db: *mut c_void) -> c_int;

struct WinSqlite3 {
    module: windows::Win32::Foundation::HMODULE,
    open_v2: Sqlite3OpenV2,
    busy_timeout: Sqlite3BusyTimeout,
    prepare_v2: Sqlite3PrepareV2,
    bind_int64: Sqlite3BindInt64,
    step: Sqlite3Step,
    column_int64: Sqlite3ColumnInt64,
    column_text: Sqlite3ColumnText,
    column_bytes: Sqlite3ColumnBytes,
    finalize: Sqlite3Finalize,
    close: Sqlite3Close,
}

impl Drop for WinSqlite3 {
    fn drop(&mut self) {
        if !self.module.is_invalid() {
            unsafe {
                let _ = windows::Win32::Foundation::FreeLibrary(self.module);
            }
        }
    }
}

unsafe fn load_proc<T>(
    module: windows::Win32::Foundation::HMODULE,
    name: &'static [u8],
) -> Result<T, String> {
    use windows::core::PCSTR;
    use windows::Win32::System::LibraryLoader::GetProcAddress;

    let sym = GetProcAddress(module, PCSTR(name.as_ptr())).ok_or_else(|| {
        format!(
            "Missing symbol {} in winsqlite3.dll",
            String::from_utf8_lossy(name).trim_end_matches('\0')
        )
    })?;
    Ok(std::mem::transmute_copy(&sym))
}

fn system32_winsqlite3_path() -> PathBuf {
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 512];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if len > 0 && len < buf.len() {
        let dir = String::from_utf16_lossy(&buf[..len]);
        return PathBuf::from(dir).join("winsqlite3.dll");
    }
    PathBuf::from(r"C:\Windows\System32\winsqlite3.dll")
}

impl WinSqlite3 {
    fn load() -> Result<Self, String> {
        use windows::core::PCWSTR;
        use windows::Win32::System::LibraryLoader::LoadLibraryW;

        let dll_path = system32_winsqlite3_path();
        let wide: Vec<u16> = dll_path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let module = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
            .map_err(|e| format!("Failed to load {}: {e}", dll_path.display()))?;

        let result = unsafe {
            Ok(Self {
                module,
                open_v2: load_proc(module, b"sqlite3_open_v2\0")?,
                busy_timeout: load_proc(module, b"sqlite3_busy_timeout\0")?,
                prepare_v2: load_proc(module, b"sqlite3_prepare_v2\0")?,
                bind_int64: load_proc(module, b"sqlite3_bind_int64\0")?,
                step: load_proc(module, b"sqlite3_step\0")?,
                column_int64: load_proc(module, b"sqlite3_column_int64\0")?,
                column_text: load_proc(module, b"sqlite3_column_text\0")?,
                column_bytes: load_proc(module, b"sqlite3_column_bytes\0")?,
                finalize: load_proc(module, b"sqlite3_finalize\0")?,
                close: load_proc(module, b"sqlite3_close\0")?,
            })
        };
        if result.is_err() {
            unsafe {
                let _ = windows::Win32::Foundation::FreeLibrary(module);
            }
        }
        result
    }
}

struct SqliteDbGuard<'a> {
    api: &'a WinSqlite3,
    db: *mut c_void,
}

impl Drop for SqliteDbGuard<'_> {
    fn drop(&mut self) {
        if !self.db.is_null() {
            unsafe {
                (self.api.close)(self.db);
            }
        }
    }
}

struct SqliteStmtGuard<'a> {
    api: &'a WinSqlite3,
    stmt: *mut c_void,
}

impl Drop for SqliteStmtGuard<'_> {
    fn drop(&mut self) {
        if !self.stmt.is_null() {
            unsafe {
                (self.api.finalize)(self.stmt);
            }
        }
    }
}

struct TempSnapshotDir(PathBuf);

impl Drop for TempSnapshotDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wpn_notifications_dir() -> Option<PathBuf> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(local_app_data)
            .join("Microsoft")
            .join("Windows")
            .join("Notifications"),
    )
}

unsafe fn read_sqlite_text(api: &WinSqlite3, stmt: *mut c_void, col: c_int) -> String {
    let ptr = (api.column_text)(stmt, col);
    let len = (api.column_bytes)(stmt, col);
    if ptr.is_null() || len <= 0 {
        return String::new();
    }
    let slice = std::slice::from_raw_parts(ptr, len as usize);
    String::from_utf8_lossy(slice).into_owned()
}

fn read_wpndatabase_notifications() -> Result<Vec<WindowsNotificationItem>, String> {
    let Some(wpn_dir) = wpn_notifications_dir() else {
        return Ok(Vec::new());
    };
    let db_src = wpn_dir.join("wpndatabase.db");
    if !db_src.exists() {
        return Ok(Vec::new());
    }

    let snap_dir_path = std::env::temp_dir().join(format!(
        "zenith-wpn-snap-{}-{}",
        std::process::id(),
        SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&snap_dir_path)
        .map_err(|e| format!("Failed to create snapshot dir: {e}"))?;
    let _snap_guard = TempSnapshotDir(snap_dir_path.clone());

    let db_snap = snap_dir_path.join("wpndatabase.db");
    std::fs::copy(&db_src, &db_snap)
        .map_err(|e| format!("Failed to snapshot wpndatabase.db: {e}"))?;
    for suffix in ["-wal", "-shm"] {
        let extra_src = wpn_dir.join(format!("wpndatabase.db{suffix}"));
        if extra_src.exists() {
            let extra_dst = snap_dir_path.join(format!("wpndatabase.db{suffix}"));
            let _ = std::fs::copy(&extra_src, &extra_dst);
        }
    }

    let api = WinSqlite3::load()?;
    let c_path = CString::new(db_snap.to_string_lossy().as_bytes())
        .map_err(|e| format!("Invalid snapshot path: {e}"))?;
    let mut db_ptr: *mut c_void = std::ptr::null_mut();
    let rc = unsafe {
        (api.open_v2)(
            c_path.as_ptr(),
            &mut db_ptr,
            SQLITE_OPEN_READONLY,
            std::ptr::null(),
        )
    };
    let _db_guard = SqliteDbGuard {
        api: &api,
        db: db_ptr,
    };
    if rc != SQLITE_OK || db_ptr.is_null() {
        return Err(format!("sqlite3_open_v2 failed with code {rc}"));
    }

    unsafe {
        (api.busy_timeout)(db_ptr, 500);
    }

    let sql = CString::new(
        "SELECT n.Id, COALESCE(h.PrimaryId, ''), n.ArrivalTime, CAST(n.Payload AS TEXT) \
         FROM Notification n \
         LEFT JOIN NotificationHandler h ON n.HandlerId = h.RecordId \
         WHERE n.Type = 'toast' AND (n.ExpiryTime = 0 OR n.ExpiryTime > ?1) \
         ORDER BY n.ArrivalTime DESC LIMIT 30",
    )
    .expect("static SQL");

    let mut stmt_ptr: *mut c_void = std::ptr::null_mut();
    let prep_rc = unsafe {
        (api.prepare_v2)(
            db_ptr,
            sql.as_ptr(),
            -1,
            &mut stmt_ptr,
            std::ptr::null_mut(),
        )
    };
    let _stmt_guard = SqliteStmtGuard {
        api: &api,
        stmt: stmt_ptr,
    };
    if prep_rc != SQLITE_OK || stmt_ptr.is_null() {
        return Err(format!("sqlite3_prepare_v2 failed with code {prep_rc}"));
    }

    let now_ft = unix_ms_to_filetime(crate::utils::get_now_ms());
    let bind_rc = unsafe { (api.bind_int64)(stmt_ptr, 1, now_ft) };
    if bind_rc != SQLITE_OK {
        return Err(format!("sqlite3_bind_int64 failed with code {bind_rc}"));
    }

    let mut items = Vec::new();
    loop {
        let step_rc = unsafe { (api.step)(stmt_ptr) };
        if step_rc != SQLITE_ROW {
            break;
        }
        let id = unsafe { (api.column_int64)(stmt_ptr, 0) };
        let app_id = unsafe { read_sqlite_text(&api, stmt_ptr, 1) };
        let arrival_ft = unsafe { (api.column_int64)(stmt_ptr, 2) };
        let payload_xml = unsafe { read_sqlite_text(&api, stmt_ptr, 3) };

        let parsed = parse_toast_xml(&payload_xml);
        let app_name = friendly_app_name(&app_id);
        let title = if parsed.title.is_empty() {
            app_name.clone()
        } else {
            parsed.title
        };

        items.push(WindowsNotificationItem {
            id,
            app_id,
            app_name,
            title,
            body: parsed.body,
            attribution: parsed.attribution,
            launch_args: parsed.launch_args,
            activation_type: parsed.activation_type,
            actions: parsed.actions,
            arrival_time_ms: filetime_to_unix_ms(arrival_ft),
            is_test: false,
        });
    }

    Ok(items)
}

// --- Native toast popup suppression ---

unsafe fn read_window_class_name(hwnd: HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 128];
    let len = GetClassNameW(hwnd, &mut buf);
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

unsafe fn read_window_title(hwnd: HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut buf = [0u16; 256];
    let len = GetWindowTextW(hwnd, &mut buf);
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

unsafe fn suppress_if_toast_popup(hwnd: HWND) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
        ShowWindow, GWL_EXSTYLE, SW_HIDE,
    };

    if hwnd.0.is_null()
        || SHUTTING_DOWN.load(Ordering::Relaxed)
        || !SUPPRESS_NATIVE_TOASTS.load(Ordering::Relaxed)
        || !IsWindow(Some(hwnd)).as_bool()
        || !IsWindowVisible(hwnd).as_bool()
    {
        return;
    }

    let class_name = read_window_class_name(hwnd);
    if class_name != "Windows.UI.Core.CoreWindow" {
        return;
    }

    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_err() {
        return;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let Some(exe_name) = crate::utils::query_process_exe_name(pid) else {
        return;
    };
    let title = read_window_title(hwnd);

    if !is_native_toast_popup_window(&class_name, &title, &exe_name, width, height, ex_style) {
        return;
    }

    let cloak: u32 = 1;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_CLOAK,
        &cloak as *const u32 as *const c_void,
        std::mem::size_of::<u32>() as u32,
    );
    let _ = ShowWindow(hwnd, SW_HIDE);

    let raw = hwnd.0 as isize;
    if let Ok(mut guard) = SUPPRESSED_TOAST_HWNDS.lock() {
        guard.retain(|&h| IsWindow(Some(HWND(h as *mut c_void))).as_bool());
        if !guard.contains(&raw) {
            guard.push(raw);
        }
    }
}

unsafe extern "system" fn toast_enum_proc(hwnd: HWND, _lparam: LPARAM) -> BOOL {
    if SUPPRESS_NATIVE_TOASTS.load(Ordering::Relaxed) && !SHUTTING_DOWN.load(Ordering::Relaxed) {
        suppress_if_toast_popup(hwnd);
    }
    BOOL(1)
}

fn sweep_native_toast_popups() {
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    if !SUPPRESS_NATIVE_TOASTS.load(Ordering::Relaxed) || SHUTTING_DOWN.load(Ordering::Relaxed) {
        return;
    }
    unsafe {
        let _ = EnumWindows(Some(toast_enum_proc), LPARAM(0));
    }
}

unsafe extern "system" fn toast_win_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _ms_event_time: u32,
) {
    use windows::Win32::UI::WindowsAndMessaging::{EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW};
    if id_object != 0
        || id_child != 0
        || hwnd.0.is_null()
        || SHUTTING_DOWN.load(Ordering::Relaxed)
        || !SUPPRESS_NATIVE_TOASTS.load(Ordering::Relaxed)
    {
        return;
    }
    if event == EVENT_OBJECT_SHOW || event == EVENT_OBJECT_CREATE {
        suppress_if_toast_popup(hwnd);
    }
}

pub fn unhook_toast_win_event_hooks() {
    use windows::Win32::UI::Accessibility::{UnhookWinEvent, HWINEVENTHOOK};
    let hooks = {
        let mut guard = TOAST_EVENT_HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };
    let mut remaining = Vec::new();
    for raw in hooks {
        if raw != 0 {
            let unhooked = unsafe { UnhookWinEvent(HWINEVENTHOOK(raw as *mut c_void)).as_bool() };
            if !unhooked {
                remaining.push(raw);
            }
        }
    }
    if !remaining.is_empty() {
        let mut guard = TOAST_EVENT_HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        guard.extend(remaining);
    }
}

pub fn set_native_toast_suppressed(active: bool) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;

    SUPPRESS_NATIVE_TOASTS.store(active, Ordering::SeqCst);

    if active && !SHUTTING_DOWN.load(Ordering::Relaxed) {
        sweep_native_toast_popups();
        return;
    }

    let tracked = {
        let mut guard = SUPPRESSED_TOAST_HWNDS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };
    for raw in tracked {
        let hwnd = HWND(raw as *mut c_void);
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let uncloak: u32 = 0;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAK,
                    &uncloak as *const u32 as *const c_void,
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }
    }
}

pub fn sync_notifications_settings_from_map(settings: &HashMap<String, serde_json::Value>) {
    let get_str = |key: &str| settings.get(key).and_then(|v| v.as_str());
    let enabled = get_str("zenith-notifications-enabled") != Some("false");
    let notch_only = get_str("zenith-notifications-notch-enabled") != Some("false");
    let silent = get_str("zenith-notifications-silent") == Some("true");

    NOTIFICATIONS_ENABLED.store(enabled, Ordering::Relaxed);
    NOTIFICATIONS_NOTCH_ONLY.store(notch_only, Ordering::Relaxed);
    NOTIFICATIONS_SILENT.store(silent, Ordering::Relaxed);
    set_native_toast_suppressed(enabled && notch_only);
}

pub fn sync_notifications_settings_from_cache() {
    if let Some(cache) = crate::state::SETTINGS_CACHE.get() {
        if let Ok(guard) = cache.lock() {
            sync_notifications_settings_from_map(&guard);
            return;
        }
    }
    set_native_toast_suppressed(
        NOTIFICATIONS_ENABLED.load(Ordering::Relaxed)
            && NOTIFICATIONS_NOTCH_ONLY.load(Ordering::Relaxed),
    );
}

// --- Watcher & setup ---

static NEEDS_RESEED: AtomicBool = AtomicBool::new(false);

fn install_toast_win_event_hooks() {
    use windows::Win32::UI::Accessibility::SetWinEventHook;
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, WINEVENT_OUTOFCONTEXT,
    };

    unsafe {
        let mut guard = TOAST_EVENT_HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.is_empty() {
            return;
        }
        let create_hook = SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_CREATE,
            None,
            Some(toast_win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        if !create_hook.is_invalid() {
            guard.push(create_hook.0 as isize);
        }
        let show_hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(toast_win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        if !show_hook.is_invalid() {
            guard.push(show_hook.0 as isize);
        }
    }
}

fn process_db_poll_tick(app: &AppHandle) {
    sweep_native_toast_popups();

    if !NOTIFICATIONS_ENABLED.load(Ordering::Relaxed) {
        NEEDS_RESEED.store(true, Ordering::Relaxed);
        return;
    }

    if NEEDS_RESEED.swap(false, Ordering::AcqRel) {
        if let Ok(mut sig_guard) = LAST_WPN_SIGNATURE.lock() {
            *sig_guard = None;
        }
        seed_initial_notification_ids();
        if let Ok(mut sig_guard) = LAST_WPN_SIGNATURE.lock() {
            *sig_guard = current_wpn_signature();
        }
        let _ = app.emit("windows-notification-list-changed", ());
        return;
    }

    let sig = current_wpn_signature();
    if let Some(current_sig) = sig {
        if let Ok(sig_guard) = LAST_WPN_SIGNATURE.lock() {
            if *sig_guard == Some(current_sig) {
                return;
            }
        }
    }

    let Ok(mut items) = read_wpndatabase_notifications() else {
        return;
    };
    if let Ok(mut sig_guard) = LAST_WPN_SIGNATURE.lock() {
        *sig_guard = sig;
    }

    let current_ids: HashSet<i64> = items.iter().map(|i| i.id).collect();

    let newly_added = {
        let mut seen = SEEN_IDS.lock().unwrap_or_else(|e| e.into_inner());
        let dismissed = DISMISSED_IDS.lock().unwrap_or_else(|e| e.into_inner());
        let mut added = Vec::new();
        // `items` comes newest-first; iterate in reverse so banners emit oldest-to-newest.
        for item in items.drain(..).rev() {
            if seen.insert(item.id) && !dismissed.contains(&item.id) {
                added.push(item);
            }
        }
        added
    };

    let deleted_any = {
        let mut last = LAST_KNOWN_IDS.lock().unwrap_or_else(|e| e.into_inner());
        let deleted = last.iter().any(|id| !current_ids.contains(id));
        *last = current_ids;
        deleted
    };

    if !newly_added.is_empty() {
        for item in &newly_added {
            let _ = app.emit("windows-notification-added", item);
        }
        let _ = app.emit("windows-notification-list-changed", ());
    } else if deleted_any {
        let _ = app.emit("windows-notification-list-changed", ());
    }
}

fn seed_initial_notification_ids() {
    if let Ok(items) = read_wpndatabase_notifications() {
        let ids: HashSet<i64> = items.iter().map(|i| i.id).collect();
        if let Ok(mut seen) = SEEN_IDS.lock() {
            seen.extend(ids.iter().copied());
        }
        if let Ok(mut last) = LAST_KNOWN_IDS.lock() {
            *last = ids;
        }
    }
}

fn wait_for_wpn_dir_change_or_poll(
    dir_handle: windows::Win32::Foundation::HANDLE,
    h_event: windows::Win32::Foundation::HANDLE,
    notify_buffer: &mut [u8],
) -> bool {
    use windows::Win32::Foundation::{ERROR_IO_PENDING, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Storage::FileSystem::{
        ReadDirectoryChangesW, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        FILE_NOTIFY_CHANGE_SIZE,
    };
    use windows::Win32::System::Threading::WaitForSingleObject;
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

    unsafe {
        let mut overlapped = OVERLAPPED {
            hEvent: h_event,
            ..Default::default()
        };
        let mut bytes_returned = 0u32;
        let res = ReadDirectoryChangesW(
            dir_handle,
            notify_buffer.as_mut_ptr() as *mut c_void,
            notify_buffer.len() as u32,
            false,
            FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_SIZE,
            Some(&mut bytes_returned),
            Some(&mut overlapped),
            None,
        );

        if let Err(err) = res {
            if err.code() != windows::core::HRESULT::from_win32(ERROR_IO_PENDING.0) {
                return false;
            }
        }

        // Wait up to 1.5s in 300ms steps so shutdown is responsive and 1.5s fallback poll runs.
        for _ in 0..5 {
            if SHUTTING_DOWN.load(Ordering::Relaxed) {
                let _ = CancelIoEx(dir_handle, Some(&overlapped));
                let mut dummy = 0u32;
                let _ = GetOverlappedResult(dir_handle, &overlapped, &mut dummy, true);
                return false;
            }
            let wait = WaitForSingleObject(h_event, 300);
            if wait == WAIT_OBJECT_0 {
                let mut transferred = 0u32;
                let _ = GetOverlappedResult(dir_handle, &overlapped, &mut transferred, false);
                // Short coalesce delay so SQLite finishes flushing WAL.
                std::thread::sleep(std::time::Duration::from_millis(80));
                return true;
            }
            if wait != WAIT_TIMEOUT {
                let _ = CancelIoEx(dir_handle, Some(&overlapped));
                let mut dummy = 0u32;
                let _ = GetOverlappedResult(dir_handle, &overlapped, &mut dummy, true);
                return false;
            }
        }

        let _ = CancelIoEx(dir_handle, Some(&overlapped));
        let mut dummy = 0u32;
        let _ = GetOverlappedResult(dir_handle, &overlapped, &mut dummy, true);
        true
    }
}

pub fn setup_notifications(app: AppHandle) {
    sync_notifications_settings_from_cache();
    install_toast_win_event_hooks();
    seed_initial_notification_ids();

    let _ = std::thread::Builder::new()
        .name("zenith-notifications-watcher".into())
        .spawn(move || {
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
            use windows::Win32::Storage::FileSystem::{
                CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
                FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
                OPEN_EXISTING,
            };
            use windows::Win32::System::Threading::CreateEventW;

            let mut notify_buffer = [0u8; 4096];

            while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                let wpn_dir = wpn_notifications_dir();
                let dir_handle = wpn_dir.as_ref().and_then(|dir| {
                    if !dir.exists() {
                        return None;
                    }
                    let wide: Vec<u16> = dir
                        .to_string_lossy()
                        .encode_utf16()
                        .chain(std::iter::once(0))
                        .collect();
                    unsafe {
                        CreateFileW(
                            PCWSTR(wide.as_ptr()),
                            FILE_LIST_DIRECTORY.0,
                            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                            None,
                            OPEN_EXISTING,
                            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                            None,
                        )
                        .ok()
                        .filter(|h| *h != INVALID_HANDLE_VALUE)
                    }
                });

                let event_handle = unsafe { CreateEventW(None, false, false, None).ok() };

                if let (Some(dh), Some(eh)) = (dir_handle, event_handle) {
                    while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                        if !wait_for_wpn_dir_change_or_poll(dh, eh, &mut notify_buffer) {
                            break;
                        }
                        if SHUTTING_DOWN.load(Ordering::Relaxed) {
                            break;
                        }
                        process_db_poll_tick(&app);
                    }
                    unsafe {
                        let _ = CloseHandle(eh);
                        let _ = CloseHandle(dh);
                    }
                } else {
                    if let Some(eh) = event_handle {
                        unsafe {
                            let _ = CloseHandle(eh);
                        }
                    }
                    if let Some(dh) = dir_handle {
                        unsafe {
                            let _ = CloseHandle(dh);
                        }
                    }
                    for _ in 0..5 {
                        if SHUTTING_DOWN.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(300));
                    }
                    if !SHUTTING_DOWN.load(Ordering::Relaxed) {
                        process_db_poll_tick(&app);
                    }
                }
            }
        });
}

// --- Activation helpers ---

fn shell_execute_open(target: &str, params: Option<&str>) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let h_open = HSTRING::from("open");
    let h_target = HSTRING::from(target);
    let h_params = params.map(HSTRING::from);
    let params_ptr = h_params
        .as_ref()
        .map(|h| PCWSTR(h.as_ptr()))
        .unwrap_or(PCWSTR::null());

    let res = unsafe {
        ShellExecuteW(
            None,
            &h_open,
            &h_target,
            params_ptr,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if res.0 as usize <= 32 {
        Err(format!(
            "ShellExecuteW failed for '{target}' with code {}",
            res.0 as usize
        ))
    } else {
        Ok(())
    }
}

fn activate_via_aumid(app_id: &str, args: Option<&str>) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        ApplicationActivationManager, IApplicationActivationManager, AO_NONE,
    };

    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let res = (|| -> Result<(), String> {
        let mgr: IApplicationActivationManager =
            unsafe { CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL) }
                .map_err(|e| format!("CoCreateInstance(ApplicationActivationManager) failed: {e}"))?;

        let h_aumid = HSTRING::from(app_id);
        let h_args = args.map(HSTRING::from);
        let args_ptr = h_args
            .as_ref()
            .map(|h| PCWSTR(h.as_ptr()))
            .unwrap_or(PCWSTR::null());

        unsafe { mgr.ActivateApplication(&h_aumid, args_ptr, AO_NONE) }
            .map(|_pid| ())
            .map_err(|e| format!("ActivateApplication failed: {e}"))
    })();

    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }

    if res.is_ok() {
        return Ok(());
    }

    let clean_id = app_id.trim().trim_start_matches("shell:AppsFolder\\");
    shell_execute_open("explorer.exe", Some(&format!("shell:AppsFolder\\{clean_id}")))
        .or(res)
}

// --- Tauri commands ---

#[tauri::command]
pub async fn get_windows_notifications() -> Vec<WindowsNotificationItem> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut combined = Vec::new();
        let dismissed = DISMISSED_IDS
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        if let Ok(test_items) = TEST_NOTIFICATIONS.lock() {
            for item in test_items.iter() {
                if !dismissed.contains(&item.id) {
                    combined.push(item.clone());
                }
            }
        }

        if let Ok(db_items) = read_wpndatabase_notifications() {
            for item in db_items {
                if !dismissed.contains(&item.id) {
                    combined.push(item);
                }
            }
        }

        combined.sort_by_key(|a| std::cmp::Reverse(a.arrival_time_ms));
        combined.truncate(MAX_NOTIFICATIONS);
        combined
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub fn dismiss_windows_notification(app: AppHandle, id: i64) {
    if let Ok(mut dismissed) = DISMISSED_IDS.lock() {
        dismissed.insert(id);
    }
    if let Ok(mut test_items) = TEST_NOTIFICATIONS.lock() {
        test_items.retain(|item| item.id != id);
    }
    let _ = app.emit("windows-notification-list-changed", ());
}

#[tauri::command]
pub async fn clear_all_windows_notifications(app: AppHandle) {
    let db_ids: Vec<i64> = tauri::async_runtime::spawn_blocking(move || {
        read_wpndatabase_notifications()
            .map(|items| items.into_iter().map(|i| i.id).collect())
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();

    if let Ok(mut dismissed) = DISMISSED_IDS.lock() {
        dismissed.extend(db_ids);
        if let Ok(last) = LAST_KNOWN_IDS.lock() {
            dismissed.extend(last.iter().copied());
        }
    }
    if let Ok(mut test_items) = TEST_NOTIFICATIONS.lock() {
        test_items.clear();
    }
    let _ = app.emit("windows-notification-list-changed", ());
}

#[tauri::command]
pub async fn activate_windows_notification(
    app: AppHandle,
    app_id: String,
    launch_args: Option<String>,
    action_args: Option<String>,
    activation_type: Option<String>,
) -> Result<(), String> {
    let effective_args = action_args
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            launch_args
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string);

    let act_type = activation_type
        .as_deref()
        .unwrap_or("foreground")
        .trim()
        .to_ascii_lowercase();

    if let Some(ref target) = effective_args {
        if act_type == "protocol" || is_uri_scheme(target) {
            let target_owned = target.clone();
            return tauri::async_runtime::spawn_blocking(move || {
                shell_execute_open(&target_owned, None)
            })
            .await
            .map_err(|e| e.to_string())?;
        }
    }

    let trimmed_app = app_id.trim().to_string();
    let app_identifier = app.config().identifier.clone();
    if trimmed_app.eq_ignore_ascii_case("zenith.test")
        || trimmed_app.eq_ignore_ascii_case(&app_identifier)
        || trimmed_app.to_ascii_lowercase().ends_with("zenith.exe")
    {
        crate::commands::open_settings_window(app);
        return Ok(());
    }

    if trimmed_app.is_empty() {
        return Err("Notification has no target application ID".to_string());
    }

    tauri::async_runtime::spawn_blocking(move || {
        let lower = trimmed_app.to_ascii_lowercase();
        if trimmed_app.contains('\\') || trimmed_app.contains('/') || lower.ends_with(".exe") {
            shell_execute_open(&trimmed_app, effective_args.as_deref())
        } else {
            activate_via_aumid(&trimmed_app, effective_args.as_deref())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn set_windows_notifications_mode(enabled: bool, notch_only: bool, silent: bool) {
    NOTIFICATIONS_ENABLED.store(enabled, Ordering::Relaxed);
    NOTIFICATIONS_NOTCH_ONLY.store(notch_only, Ordering::Relaxed);
    NOTIFICATIONS_SILENT.store(silent, Ordering::Relaxed);
    set_native_toast_suppressed(enabled && notch_only);
}

#[tauri::command]
pub fn trigger_test_windows_notification(
    app: AppHandle,
    title: Option<String>,
    body: Option<String>,
) {
    let id = NEXT_TEST_ID.fetch_sub(1, Ordering::Relaxed);
    let clean_title = title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Zenith Notification")
        .to_string();
    let clean_body = body
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Windows notifications are now delivered right inside your Notch.")
        .to_string();

    let item = WindowsNotificationItem {
        id,
        app_id: "zenith.test".to_string(),
        app_name: "Zenith".to_string(),
        title: clean_title,
        body: clean_body,
        attribution: Some("Test Alert".to_string()),
        launch_args: None,
        activation_type: "foreground".to_string(),
        actions: vec![
            WindowsNotificationAction {
                label: "Open Settings".to_string(),
                arguments: "ms-settings:notifications".to_string(),
                activation_type: "protocol".to_string(),
            },
            WindowsNotificationAction {
                label: "Dismiss".to_string(),
                arguments: "zenith:dismiss".to_string(),
                activation_type: "dismiss".to_string(),
            },
        ],
        arrival_time_ms: crate::utils::get_now_ms(),
        is_test: true,
    };

    if let Ok(mut guard) = TEST_NOTIFICATIONS.lock() {
        guard.insert(0, item.clone());
        guard.truncate(MAX_TEST_NOTIFICATIONS);
    }

    if NOTIFICATIONS_ENABLED.load(Ordering::Relaxed) {
        let _ = app.emit("windows-notification-added", &item);
    }
    let _ = app.emit("windows-notification-list-changed", ());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_toast_xml_with_entities_attribution_and_actions() {
        let xml = r#"
        <toast launch="chatId=42&amp;mode=reply" activationType="foreground">
          <visual>
            <binding template="ToastGeneric">
              <text>Alex &amp; Sam</text>
              <text>Meeting at 3pm &lt;Room B&gt;</text>
              <text>Bring notes &quot;Q4&quot;&#10;Thanks!</text>
              <text placement="attribution">Work Workspace</text>
            </binding>
          </visual>
          <actions>
            <action content="Reply &amp; Open" arguments="action=reply&amp;id=42" activationType="foreground"/>
            <action content="Settings" arguments="ms-settings:notifications" activationType="protocol"/>
          </actions>
        </toast>"#;

        let parsed = parse_toast_xml(xml);
        assert_eq!(parsed.title, "Alex & Sam");
        assert_eq!(
            parsed.body,
            "Meeting at 3pm <Room B>\nBring notes \"Q4\"\nThanks!"
        );
        assert_eq!(parsed.attribution.as_deref(), Some("Work Workspace"));
        assert_eq!(parsed.launch_args.as_deref(), Some("chatId=42&mode=reply"));
        assert_eq!(parsed.activation_type, "foreground");
        assert_eq!(parsed.actions.len(), 2);
        assert_eq!(parsed.actions[0].label, "Reply & Open");
        assert_eq!(parsed.actions[0].arguments, "action=reply&id=42");
        assert_eq!(parsed.actions[0].activation_type, "foreground");
        assert_eq!(parsed.actions[1].label, "Settings");
        assert_eq!(parsed.actions[1].arguments, "ms-settings:notifications");
        assert_eq!(parsed.actions[1].activation_type, "protocol");
    }

    #[test]
    fn unescape_xml_decodes_single_pass_without_double_decoding() {
        assert_eq!(
            unescape_xml("&amp;lt;tag&amp;gt; &#x41; &#66; &apos;ok&apos;"),
            "&lt;tag&gt; A B 'ok'"
        );
    }

    #[test]
    fn friendly_app_name_resolves_aumids_and_paths() {
        assert_eq!(
            friendly_app_name("Microsoft.Windows.Explorer"),
            "File Explorer"
        );
        assert_eq!(
            friendly_app_name("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App"),
            "WhatsApp"
        );
        assert_eq!(friendly_app_name("com.squirrel.Discord.Discord"), "Discord");
        assert_eq!(friendly_app_name("Chrome"), "Google Chrome");
        assert_eq!(friendly_app_name("msedge"), "Microsoft Edge");
        assert_eq!(friendly_app_name("zenith.test"), "Zenith");
        assert_eq!(
            friendly_app_name(r"C:\Program Files\Acme\SmartNotes.exe"),
            "Smart Notes"
        );
        assert_eq!(
            friendly_app_name("Contoso.DailyPlanner_8wekyb3d8bbwe!App"),
            "Daily Planner"
        );
    }

    #[test]
    fn converts_filetime_and_unix_ms_roundtrip() {
        let unix_ms = 1_732_579_200_123_i64;
        let ft = unix_ms_to_filetime(unix_ms);
        assert_eq!(filetime_to_unix_ms(ft), unix_ms);
        assert_eq!(filetime_to_unix_ms(0), 0);
        assert_eq!(filetime_to_unix_ms(-5), 0);
    }

    #[test]
    fn toast_suppression_predicate_matches_banners_and_never_action_center_or_start() {
        const TOPMOST: u32 = 0x0000_0008;

        // Real Windows 10/11 toast banner popup
        assert!(is_native_toast_popup_window(
            "Windows.UI.Core.CoreWindow",
            "New notification",
            "ShellExperienceHost.exe",
            364,
            132,
            TOPMOST
        ));
        assert!(is_native_toast_popup_window(
            "Windows.UI.Core.CoreWindow",
            "Notification",
            "explorer.exe",
            400,
            240,
            TOPMOST
        ));

        // Full-height Notification Center / Action Center MUST NEVER be suppressed
        assert!(!is_native_toast_popup_window(
            "Windows.UI.Core.CoreWindow",
            "Notification Center",
            "ShellExperienceHost.exe",
            400,
            900,
            TOPMOST
        ));
        assert!(!is_native_toast_popup_window(
            "Windows.UI.Core.CoreWindow",
            "Action center",
            "ShellExperienceHost.exe",
            400,
            361,
            TOPMOST
        ));

        // Start Menu MUST NEVER be suppressed
        assert!(!is_native_toast_popup_window(
            "Windows.UI.Core.CoreWindow",
            "Start",
            "StartMenuExperienceHost.exe",
            640,
            700,
            TOPMOST
        ));
        assert!(!is_native_toast_popup_window(
            "Windows.UI.Core.CoreWindow",
            "Search",
            "SearchHost.exe",
            400,
            220,
            TOPMOST
        ));

        // Non-topmost or wrong class must not match
        assert!(!is_native_toast_popup_window(
            "Windows.UI.Core.CoreWindow",
            "New notification",
            "ShellExperienceHost.exe",
            364,
            132,
            0
        ));
        assert!(!is_native_toast_popup_window(
            "Chrome_WidgetWin_1",
            "New notification",
            "ShellExperienceHost.exe",
            364,
            132,
            TOPMOST
        ));
    }

    #[test]
    fn detects_uri_schemes_without_matching_windows_drive_paths() {
        assert!(is_uri_scheme("https://example.com"));
        assert!(is_uri_scheme("ms-settings:notifications"));
        assert!(is_uri_scheme("tg://resolve?domain=zenith"));
        assert!(!is_uri_scheme(r"C:\Program Files\App\app.exe"));
        assert!(!is_uri_scheme("plain-argument"));
    }

    #[test]
    fn winsqlite3_loads_all_required_symbols() {
        let api = WinSqlite3::load().expect("winsqlite3.dll should load from System32");
        drop(api);
    }
}
