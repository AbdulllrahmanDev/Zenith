use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{
    atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering},
    OnceLock,
};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use windows::Win32::UI::WindowsAndMessaging::SetWindowsHookExW;

use crate::state::*;

static KEYBOARD_HOOK_APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
/// Physical Win key state, tracked so Win+1-9 can be claimed while the Win key
/// itself keeps flowing to the shell (a lone Win tap must still open Start).
static WIN_KEY_DOWN: AtomicBool = AtomicBool::new(false);
/// Digit (1-9) of the currently held Win+Number combo, 0 when none. Key
/// auto-repeat re-fires the keydown; only the first press may toggle an app.
static WIN_NUMBER_HELD: AtomicU8 = AtomicU8::new(0);
/// Virtual key Microsoft documents as "unassigned", used as the mask key.
/// See `send_start_menu_mask`.
const MASK_VK: u16 = 0xE8;

/// Raw handle of the installed keyboard hook, 0 while none is installed.
static KEYBOARD_HOOK: AtomicIsize = AtomicIsize::new(0);
/// Lock-free mirror of `zenith-dock-win-number-enabled` (default `true`).
pub(super) static DOCK_WIN_NUMBER_ENABLED: AtomicBool = AtomicBool::new(true);

enum KeyboardAction {
    WinNumber(u8),
    EscapeConverter,
}

static KEYBOARD_ACTION_SENDER: OnceLock<SyncSender<KeyboardAction>> = OnceLock::new();

fn send_keyboard_action(action: KeyboardAction) {
    if let Some(tx) = KEYBOARD_ACTION_SENDER.get() {
        let _ = tx.try_send(action);
    }
}

/// Win+1-9 is the only feature that needs a global keyboard hook: Explorer
/// already registers those hotkeys, so `RegisterHotKey` can't claim them.
/// Volume and brightness keys are left to Windows, and Zenith's overlays follow
/// the resulting changes instead. The hook only exists while Win+1-9 is in use
/// (the dock replaces the taskbar and the setting is on); the rest of the time
/// Zenith doesn't see the keyboard at all.
pub fn setup_keyboard_hook(app_handle: AppHandle) {
    let _ = KEYBOARD_HOOK_APP_HANDLE.set(app_handle.clone());
    let (action_tx, action_rx) = sync_channel::<KeyboardAction>(32);
    if KEYBOARD_ACTION_SENDER.set(action_tx).is_ok() {
        let worker_app = app_handle.clone();
        let _ = std::thread::Builder::new()
            .name("zenith-keyboard-action-worker".into())
            .spawn(move || {
                while !SHUTTING_DOWN.load(Ordering::Relaxed) {
                    match action_rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(KeyboardAction::WinNumber(index)) => {
                            send_start_menu_mask();
                            let _ = worker_app.emit_to("dock", "dock-win-number", index);
                        }
                        Ok(KeyboardAction::EscapeConverter) => {
                            crate::converter::request_close_converter_overlay_once(&worker_app);
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
    }

    let _ = std::thread::Builder::new()
        .name("zenith-keyboard-hook".into())
        .spawn(move || {
            use windows::Win32::UI::WindowsAndMessaging::{
                DispatchMessageW, GetMessageW, KillTimer, PeekMessageW, SetTimer,
                TranslateMessage, UnhookWindowsHookEx, MSG, PM_NOREMOVE, WH_KEYBOARD_LL, WM_TIMER,
            };
            unsafe {
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let timer = SetTimer(None, 1, 200, None);
                if timer == 0 {
                    eprintln!("Zenith keyboard hook: timer creation failed");
                    return;
                }
                let mut hook: Option<windows::Win32::UI::WindowsAndMessaging::HHOOK> = None;

                let sync_hook =
                    |hook: &mut Option<windows::Win32::UI::WindowsAndMessaging::HHOOK>| {
                        let wanted = NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
                            && dock_win_number_enabled();
                        if wanted && hook.is_none() {
                            if let Ok(h) =
                                SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0)
                            {
                                KEYBOARD_HOOK.store(h.0 as isize, Ordering::Relaxed);
                                *hook = Some(h);
                            }
                        } else if !wanted && hook.is_some() {
                            if let Some(h) = hook.take() {
                                let _ = UnhookWindowsHookEx(h);
                            }
                            KEYBOARD_HOOK.store(0, Ordering::Relaxed);
                            WIN_KEY_DOWN.store(false, Ordering::Relaxed);
                            WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
                        }
                    };

                sync_hook(&mut hook);

                while !SHUTTING_DOWN.load(Ordering::Relaxed)
                    && GetMessageW(&mut msg, None, 0, 0).0 > 0
                {
                    if msg.message == WM_TIMER && msg.wParam.0 == timer {
                        if SHUTTING_DOWN.load(Ordering::Relaxed) {
                            break;
                        }
                        sync_hook(&mut hook);
                    } else {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }

                let _ = KillTimer(None, timer);
                if let Some(h) = hook.take() {
                    let _ = UnhookWindowsHookEx(h);
                }
                KEYBOARD_HOOK.store(0, Ordering::Relaxed);
                WIN_KEY_DOWN.store(false, Ordering::Relaxed);
                WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
            }
        });
}

/// Maps the top-row digit keys `1`-`9` to the zero-based dock slot.
fn win_number_index(vk: u16) -> Option<u8> {
    match vk {
        0x31..=0x39 => Some((vk - 0x31) as u8),
        _ => None,
    }
}

/// The dock's Win+Number replacement can be turned off in Settings > Dock.
fn dock_win_number_enabled() -> bool {
    DOCK_WIN_NUMBER_ENABLED.load(Ordering::Relaxed)
}

/// Physical Win state straight from the OS. The tracked flag can go stale when
/// a keyup is never delivered (secure desktop, keyboard unplugged, hook
/// timeout); without this check a stale flag would swallow digits forever.
fn win_key_physically_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN};
    unsafe {
        (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0
    }
}

/// Explorer opens the Start menu when it only sees a Win keydown and keyup.
/// Swallowing a Win+Number combo would look exactly like that on Win release,
/// so a tap of an unassigned key is injected first — the same trick as
/// AutoHotkey's `#MenuMaskKey` — making the shell treat Win as a real modifier.
fn send_start_menu_mask() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    let mask = VIRTUAL_KEY(MASK_VK);
    let inputs = [
        INPUT {
            r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: mask,
                    wScan: 0,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: mask,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe extern "system" fn keyboard_hook_proc(
    code: i32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_LWIN, VK_RWIN};
    use windows::Win32::UI::WindowsAndMessaging::{
        KBDLLHOOKSTRUCT, LLKHF_INJECTED, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };
    if code >= 0 {
        let kb = *(lparam.0 as *const KBDLLHOOKSTRUCT);
        let vk_code = VIRTUAL_KEY(kb.vkCode as u16);
        let is_down = wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize;
        let is_up = wparam.0 == WM_KEYUP as usize || wparam.0 == WM_SYSKEYUP as usize;

        // Only physical presses drive the Win+Number replacement; injected
        // events (our own Start taps and mask key) must not re-enter it.
        if (kb.flags.0 & LLKHF_INJECTED.0) == 0 {
            if is_down
                && vk_code == windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE
                && crate::converter::CONVERTER_OVERLAY_OPEN.load(Ordering::Relaxed)
            {
                send_keyboard_action(KeyboardAction::EscapeConverter);
            }
            if vk_code == VK_LWIN || vk_code == VK_RWIN {
                if is_down {
                    WIN_KEY_DOWN.store(true, Ordering::Relaxed);
                    // A fresh Win press always starts a fresh combo, even if the
                    // previous digit's keyup was missed.
                    WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
                } else if is_up {
                    WIN_KEY_DOWN.store(false, Ordering::Relaxed);
                    WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
                }
            } else if WIN_KEY_DOWN.load(Ordering::Relaxed) {
                if let Some(index) = win_number_index(vk_code.0) {
                    let slot = index + 1;
                    if is_up {
                        let _ = WIN_NUMBER_HELD.compare_exchange(
                            slot,
                            0,
                            Ordering::Relaxed,
                            Ordering::Relaxed,
                        );
                    } else if is_down {
                        if !win_key_physically_down() {
                            WIN_KEY_DOWN.store(false, Ordering::Relaxed);
                            WIN_NUMBER_HELD.store(0, Ordering::Relaxed);
                        } else if NATIVE_TASKBAR_HIDDEN.load(Ordering::Relaxed)
                            && dock_win_number_enabled()
                        {
                            if WIN_NUMBER_HELD.swap(slot, Ordering::Relaxed) != slot {
                                send_keyboard_action(KeyboardAction::WinNumber(index));
                            }
                            return windows::Win32::Foundation::LRESULT(1);
                        }
                    }
                }
            }
        }
    }
    windows::Win32::UI::WindowsAndMessaging::CallNextHookEx(None, code, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::win_number_index;

    #[test]
    fn win_number_maps_top_row_digits_only() {
        assert_eq!(win_number_index(0x31), Some(0));
        assert_eq!(win_number_index(0x35), Some(4));
        assert_eq!(win_number_index(0x39), Some(8));
        // 0, letters and numpad digits are not dock slots
        assert_eq!(win_number_index(0x30), None);
        assert_eq!(win_number_index(0x41), None);
        assert_eq!(win_number_index(0x61), None);
    }
}
