use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, VK_CAPITAL, VK_NUMLOCK,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

#[link(name = "gdi32")]
extern "system" {
    fn GetDeviceGammaRamp(hdc: HDC, lp_ramp: *mut core::ffi::c_void) -> BOOL;
    fn SetDeviceGammaRamp(hdc: HDC, lp_ramp: *const core::ffi::c_void) -> BOOL;
}

#[derive(Clone, Serialize)]
pub struct KeyboardHudEvent {
    pub kind: String,
    pub active: bool,
    pub label: String,
    pub lang: String,
}

#[derive(Clone, Serialize)]
pub struct MicHudEvent {
    pub volume: f32,
    pub is_muted: bool,
}

#[derive(Clone, Serialize)]
pub struct WarmthHudEvent {
    pub warmth: u32,
}

static CURRENT_WARMTH: AtomicU32 = AtomicU32::new(0);
static ORIGINAL_GAMMA_RAMPS: LazyLock<Mutex<HashMap<String, [[u16; 256]; 3]>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static LAST_MIC_STATE: LazyLock<Mutex<Option<(f32, bool)>>> = LazyLock::new(|| Mutex::new(None));

pub fn primary_lang_id_to_code(lang_id: u16) -> Option<&'static str> {
    match lang_id & 0x03FF {
        0x01 => Some("AR"),
        0x09 => Some("EN"),
        0x0C => Some("FR"),
        0x07 => Some("DE"),
        0x0A => Some("ES"),
        0x19 => Some("RU"),
        0x1F => Some("TR"),
        0x29 => Some("FA"),
        0x20 => Some("UR"),
        0x04 => Some("ZH"),
        0x11 => Some("JA"),
        0x12 => Some("KO"),
        0x10 => Some("IT"),
        0x16 => Some("PT"),
        0x13 => Some("NL"),
        0x15 => Some("PL"),
        0x0D => Some("HE"),
        0x39 => Some("HI"),
        0x08 => Some("EL"),
        0x1D => Some("SV"),
        0x22 => Some("UK"),
        0x1E => Some("TH"),
        0x2A => Some("VI"),
        0x21 => Some("ID"),
        0x3E => Some("MS"),
        _ => None,
    }
}

pub fn identity_gamma_ramp() -> [[u16; 256]; 3] {
    let mut ramp = [[0u16; 256]; 3];
    for channel in &mut ramp {
        for (i, slot) in channel.iter_mut().enumerate() {
            *slot = (i as u16).saturating_mul(257);
        }
    }
    ramp
}

pub fn compute_warmth_ramp(base: &[[u16; 256]; 3], warmth: u32) -> [[u16; 256]; 3] {
    let clamped = warmth.min(100);
    if clamped == 0 {
        return *base;
    }
    let t = clamped as f32 / 100.0;
    let scales = [1.0f32, 1.0 - 0.18 * t, 1.0 - 0.52 * t];
    let mut out = [[0u16; 256]; 3];
    for c in 0..3 {
        let s = scales[c];
        for i in 0..256 {
            let scaled = (base[c][i] as f32 * s).round();
            out[c][i] = scaled.clamp(0.0, 65535.0) as u16;
        }
    }
    out
}

unsafe extern "system" fn collect_monitor_devices(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let devices = &mut *(lparam.0 as *mut Vec<(String, [u16; 32])>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmonitor, &mut info.monitorInfo).as_bool() {
        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let name = String::from_utf16_lossy(&info.szDevice[..len]);
        if !name.is_empty() {
            devices.push((name, info.szDevice));
        }
    }
    BOOL(1)
}

fn enumerate_monitor_devices() -> Vec<(String, [u16; 32])> {
    let mut devices: Vec<(String, [u16; 32])> = Vec::new();
    unsafe {
        let ptr = &mut devices as *mut Vec<(String, [u16; 32])> as isize;
        let _ = EnumDisplayMonitors(None, None, Some(collect_monitor_devices), LPARAM(ptr));
    }
    devices
}

fn apply_warmth_to_displays(warmth: u32) -> Result<(), String> {
    let devices = enumerate_monitor_devices();
    if devices.is_empty() {
        return Err("No displays found".to_string());
    }

    let mut originals = ORIGINAL_GAMMA_RAMPS
        .lock()
        .map_err(|_| "Gamma ramp lock poisoned".to_string())?;

    for (name, wide_name) in devices {
        unsafe {
            let hdc = CreateDCW(
                windows::core::w!("DISPLAY"),
                PCWSTR(wide_name.as_ptr()),
                None,
                None,
            );
            if hdc.is_invalid() {
                continue;
            }

            let base = if let Some(saved) = originals.get(&name) {
                *saved
            } else {
                let mut current = [[0u16; 256]; 3];
                let got = GetDeviceGammaRamp(hdc, current.as_mut_ptr().cast()).as_bool();
                let baseline = if got { current } else { identity_gamma_ramp() };
                originals.insert(name.clone(), baseline);
                baseline
            };

            let target = compute_warmth_ramp(&base, warmth);
            let _ = SetDeviceGammaRamp(hdc, target.as_ptr().cast());
            let _ = DeleteDC(hdc);
        }
    }
    Ok(())
}

pub fn restore_screen_warmth() {
    let Ok(mut originals) = ORIGINAL_GAMMA_RAMPS.lock() else {
        return;
    };
    if originals.is_empty() {
        CURRENT_WARMTH.store(0, Ordering::Relaxed);
        return;
    }
    for (name, ramp) in originals.drain() {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let hdc = CreateDCW(
                windows::core::w!("DISPLAY"),
                PCWSTR(wide.as_ptr()),
                None,
                None,
            );
            if !hdc.is_invalid() {
                let _ = SetDeviceGammaRamp(hdc, ramp.as_ptr().cast());
                let _ = DeleteDC(hdc);
            }
        }
    }
    CURRENT_WARMTH.store(0, Ordering::Relaxed);
}

fn default_capture_endpoint() -> Result<IAudioEndpointVolume, String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("Failed to create MMDeviceEnumerator: {e}"))?;
        let device: IMMDevice = enumerator
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eConsole))
            .map_err(|e| format!("No capture device found: {e}"))?;
        device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("Failed to activate capture endpoint: {e}"))
    }
}

fn read_mic_state_sync() -> Result<MicHudEvent, String> {
    let _com = crate::utils::ComGuard::new_mta();
    let endpoint = default_capture_endpoint()?;
    unsafe {
        let volume = endpoint
            .GetMasterVolumeLevelScalar()
            .map_err(|e| e.to_string())?;
        let is_muted = endpoint
            .GetMute()
            .map(|m| m.as_bool())
            .map_err(|e| e.to_string())?;
        Ok(MicHudEvent { volume, is_muted })
    }
}

fn update_last_mic_state(volume: f32, is_muted: bool) {
    if let Ok(mut guard) = LAST_MIC_STATE.lock() {
        *guard = Some((volume, is_muted));
    }
}

#[tauri::command]
pub async fn get_mic_state() -> Result<MicHudEvent, String> {
    tauri::async_runtime::spawn_blocking(read_mic_state_sync)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_mic_volume(app: AppHandle, volume: f32) -> Result<(), String> {
    let clamped = volume.clamp(0.0, 1.0);
    let state = tauri::async_runtime::spawn_blocking(move || -> Result<MicHudEvent, String> {
        let _com = crate::utils::ComGuard::new_mta();
        let endpoint = default_capture_endpoint()?;
        unsafe {
            endpoint
                .SetMasterVolumeLevelScalar(clamped, std::ptr::null())
                .map_err(|e| e.to_string())?;
            if clamped > 0.0 {
                let _ = endpoint.SetMute(false, std::ptr::null());
            }
            let is_muted = endpoint.GetMute().map(|m| m.as_bool()).unwrap_or(false);
            Ok(MicHudEvent {
                volume: clamped,
                is_muted,
            })
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    update_last_mic_state(state.volume, state.is_muted);
    let _ = app.emit("mic-hud-change", state);
    Ok(())
}

#[tauri::command]
pub async fn toggle_mic_mute_hud(app: AppHandle) -> Result<MicHudEvent, String> {
    let state = tauri::async_runtime::spawn_blocking(|| -> Result<MicHudEvent, String> {
        let _com = crate::utils::ComGuard::new_mta();
        let endpoint = default_capture_endpoint()?;
        unsafe {
            let current_mute = endpoint.GetMute().map(|m| m.as_bool()).unwrap_or(false);
            let next_mute = !current_mute;
            endpoint
                .SetMute(next_mute, std::ptr::null())
                .map_err(|e| e.to_string())?;
            let volume = endpoint.GetMasterVolumeLevelScalar().unwrap_or(1.0);
            Ok(MicHudEvent {
                volume,
                is_muted: next_mute,
            })
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    update_last_mic_state(state.volume, state.is_muted);
    let _ = app.emit("mic-hud-change", state.clone());
    Ok(state)
}

#[tauri::command]
pub fn get_screen_warmth() -> u32 {
    CURRENT_WARMTH.load(Ordering::Relaxed)
}

#[tauri::command]
pub async fn set_screen_warmth(app: AppHandle, warmth: u32) -> Result<u32, String> {
    let clamped = warmth.min(100);
    tauri::async_runtime::spawn_blocking(move || apply_warmth_to_displays(clamped))
        .await
        .map_err(|e| e.to_string())??;
    CURRENT_WARMTH.store(clamped, Ordering::Relaxed);
    let _ = app.emit("warmth-hud-change", WarmthHudEvent { warmth: clamped });
    Ok(clamped)
}

fn is_setting_enabled(key: &str) -> bool {
    let Some(cache) = crate::state::SETTINGS_CACHE.get() else {
        return true;
    };
    let Ok(guard) = cache.lock() else {
        return true;
    };
    guard
        .get(key)
        .and_then(|v| v.as_str())
        .map(|s| s != "false")
        .unwrap_or(true)
}

fn current_foreground_lang_code() -> Option<&'static str> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let tid = GetWindowThreadProcessId(hwnd, None);
        if tid == 0 {
            return None;
        }
        let hkl = GetKeyboardLayout(tid);
        let lang_id = (hkl.0 as usize & 0xFFFF) as u16;
        primary_lang_id_to_code(lang_id)
    }
}

pub fn start_side_huds_worker(app: AppHandle) {
    std::thread::spawn(move || {
        let _com = crate::utils::ComGuard::new_mta();

        let mut prev_caps = unsafe { (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0 };
        let mut prev_num = unsafe { (GetKeyState(VK_NUMLOCK.0 as i32) & 1) != 0 };
        let mut prev_lang = current_foreground_lang_code();
        let mut pending_lang: Option<&'static str> = None;

        let mut mic_endpoint = default_capture_endpoint().ok();
        if let Some(ref ep) = mic_endpoint {
            if let (Ok(vol), Ok(muted)) = unsafe { (ep.GetMasterVolumeLevelScalar(), ep.GetMute()) }
            {
                update_last_mic_state(vol, muted.as_bool());
            }
        }

        while !crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(120));
            if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                break;
            }

            if is_setting_enabled("zenith-keyboard-overlay-enabled") {
                let caps = unsafe { (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0 };
                if caps != prev_caps {
                    prev_caps = caps;
                    let _ = app.emit(
                        "keyboard-hud-change",
                        KeyboardHudEvent {
                            kind: "caps".to_string(),
                            active: caps,
                            label: "CAPS".to_string(),
                            lang: prev_lang.unwrap_or("EN").to_string(),
                        },
                    );
                }

                let num = unsafe { (GetKeyState(VK_NUMLOCK.0 as i32) & 1) != 0 };
                if num != prev_num {
                    prev_num = num;
                    let _ = app.emit(
                        "keyboard-hud-change",
                        KeyboardHudEvent {
                            kind: "num".to_string(),
                            active: num,
                            label: "NUM".to_string(),
                            lang: prev_lang.unwrap_or("EN").to_string(),
                        },
                    );
                }

                let lang = current_foreground_lang_code();
                if let Some(code) = lang {
                    if Some(code) != prev_lang {
                        if pending_lang == Some(code) {
                            prev_lang = Some(code);
                            pending_lang = None;
                            let _ = app.emit(
                                "keyboard-hud-change",
                                KeyboardHudEvent {
                                    kind: "layout".to_string(),
                                    active: true,
                                    label: code.to_string(),
                                    lang: code.to_string(),
                                },
                            );
                        } else {
                            pending_lang = Some(code);
                        }
                    } else {
                        pending_lang = None;
                    }
                } else {
                    pending_lang = None;
                }
            }

            if is_setting_enabled("zenith-mic-overlay-enabled") {
                if mic_endpoint.is_none() {
                    mic_endpoint = default_capture_endpoint().ok();
                }
                if let Some(ref ep) = mic_endpoint {
                    match unsafe { (ep.GetMasterVolumeLevelScalar(), ep.GetMute()) } {
                        (Ok(vol), Ok(muted)) => {
                            let muted = muted.as_bool();
                            let changed = LAST_MIC_STATE
                                .lock()
                                .ok()
                                .map(|guard| match *guard {
                                    Some((last_v, last_m)) => {
                                        (vol - last_v).abs() > 0.005 || muted != last_m
                                    }
                                    None => true,
                                })
                                .unwrap_or(false);
                            if changed {
                                update_last_mic_state(vol, muted);
                                let _ = app.emit(
                                    "mic-hud-change",
                                    MicHudEvent {
                                        volume: vol,
                                        is_muted: muted,
                                    },
                                );
                            }
                        }
                        _ => {
                            mic_endpoint = None;
                        }
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_primary_lang_ids() {
        assert_eq!(primary_lang_id_to_code(0x0401), Some("AR"));
        assert_eq!(primary_lang_id_to_code(0x0409), Some("EN"));
        assert_eq!(primary_lang_id_to_code(0x040C), Some("FR"));
        assert_eq!(primary_lang_id_to_code(0x0000), None);
    }

    #[test]
    fn computes_warmth_gamma_ramps() {
        let base = identity_gamma_ramp();
        let zero = compute_warmth_ramp(&base, 0);
        assert_eq!(zero[0][255], base[0][255]);
        assert_eq!(zero[2][255], base[2][255]);

        let half = compute_warmth_ramp(&base, 50);
        let full = compute_warmth_ramp(&base, 100);
        assert_eq!(full[0][255], base[0][255]);
        assert!(full[1][255] < half[1][255]);
        assert!(half[1][255] < base[1][255]);
        assert!(full[2][255] < half[2][255]);
        assert!(half[2][255] < base[2][255]);
    }
}
