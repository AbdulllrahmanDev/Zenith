mod app_scanner;
mod appbar;
mod brightness;
mod display_monitor;
mod keyboard_hook;
mod media_audio;
mod mouse_hook;
mod win_events;

pub use app_scanner::*;
pub use appbar::*;
pub use brightness::*;
pub use display_monitor::*;
pub use keyboard_hook::*;
pub use media_audio::*;
pub use mouse_hook::*;
pub use win_events::*;

use std::sync::atomic::Ordering;

pub fn sync_hook_settings_from_map(settings: &std::collections::HashMap<String, serde_json::Value>) {
    let get_str = |key: &str| settings.get(key).and_then(|v| v.as_str());

    keyboard_hook::DOCK_WIN_NUMBER_ENABLED.store(
        get_str("zenith-dock-win-number-enabled") != Some("false"),
        Ordering::Relaxed,
    );
    mouse_hook::MOUSE_CFG_RADIAL_ENABLED.store(
        get_str("zenith-mouse-radial-enabled") != Some("false"),
        Ordering::Relaxed,
    );
    mouse_hook::MOUSE_CFG_TRIGGER_PACKED.store(
        mouse_hook::parse_mouse_trigger_packed(
            get_str("zenith-mouse-trigger-button").unwrap_or("middle"),
        ),
        Ordering::Relaxed,
    );
    mouse_hook::MOUSE_CFG_TRIGGER_HOLD.store(
        get_str("zenith-mouse-trigger-mode").unwrap_or("hold") == "hold",
        Ordering::Relaxed,
    );
    mouse_hook::MOUSE_CFG_GAME_MODE_ENABLED.store(
        get_str("zenith-mouse-game-mode-enabled") != Some("false"),
        Ordering::Relaxed,
    );
    mouse_hook::MOUSE_CFG_GAME_MODE_SCOPE_ALL.store(
        get_str("zenith-mouse-game-mode-scope").unwrap_or("all") == "all",
        Ordering::Relaxed,
    );

    let blocked_list: Vec<String> = get_str("zenith-mouse-game-mode-blocked-apps")
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    mouse_hook::MOUSE_CFG_HAS_BLOCKED_APPS.store(!blocked_list.is_empty(), Ordering::Relaxed);
    if let Ok(mut guard) = mouse_hook::MOUSE_CFG_BLOCKED_APPS.write() {
        *guard = blocked_list;
    }
    win_events::trigger_foreground_metadata_refresh();
}

#[cfg(test)]
mod tests {
    use super::keyboard_hook::DOCK_WIN_NUMBER_ENABLED;
    use super::mouse_hook::{
        matches_mouse_trigger_with_mods, parse_mouse_trigger_packed, MouseBtn,
        MOUSE_CFG_BLOCKED_APPS, MOUSE_CFG_GAME_MODE_ENABLED, MOUSE_CFG_GAME_MODE_SCOPE_ALL,
        MOUSE_CFG_HAS_BLOCKED_APPS, MOUSE_CFG_RADIAL_ENABLED, MOUSE_CFG_TRIGGER_HOLD,
        MOUSE_CFG_TRIGGER_PACKED,
    };
    use super::sync_hook_settings_from_map;
    use std::sync::atomic::Ordering;

    #[test]
    fn hook_settings_mirror_updates_atomics_and_parses_triggers() {
        let mut settings = std::collections::HashMap::new();
        settings.insert(
            "zenith-dock-win-number-enabled".into(),
            serde_json::Value::String("false".into()),
        );
        settings.insert(
            "zenith-mouse-radial-enabled".into(),
            serde_json::Value::String("false".into()),
        );
        settings.insert(
            "zenith-mouse-trigger-button".into(),
            serde_json::Value::String("Ctrl+Shift+x1".into()),
        );
        settings.insert(
            "zenith-mouse-trigger-mode".into(),
            serde_json::Value::String("click".into()),
        );
        settings.insert(
            "zenith-mouse-game-mode-enabled".into(),
            serde_json::Value::String("true".into()),
        );
        settings.insert(
            "zenith-mouse-game-mode-scope".into(),
            serde_json::Value::String("custom".into()),
        );
        settings.insert(
            "zenith-mouse-game-mode-blocked-apps".into(),
            serde_json::Value::String("Valorant.exe,  cs2.exe , ".into()),
        );

        sync_hook_settings_from_map(&settings);

        assert!(!DOCK_WIN_NUMBER_ENABLED.load(Ordering::Relaxed));
        assert!(!MOUSE_CFG_RADIAL_ENABLED.load(Ordering::Relaxed));
        assert!(!MOUSE_CFG_TRIGGER_HOLD.load(Ordering::Relaxed));
        assert!(MOUSE_CFG_GAME_MODE_ENABLED.load(Ordering::Relaxed));
        assert!(!MOUSE_CFG_GAME_MODE_SCOPE_ALL.load(Ordering::Relaxed));
        assert!(MOUSE_CFG_HAS_BLOCKED_APPS.load(Ordering::Relaxed));

        let packed = MOUSE_CFG_TRIGGER_PACKED.load(Ordering::Relaxed);
        assert_eq!(packed, parse_mouse_trigger_packed("Ctrl+Shift+x1"));
        assert!(matches_mouse_trigger_with_mods(
            MouseBtn::X1,
            true,
            false,
            true,
            false,
            packed
        ));
        assert!(!matches_mouse_trigger_with_mods(
            MouseBtn::X1,
            false,
            false,
            true,
            false,
            packed
        ));
        assert!(!matches_mouse_trigger_with_mods(
            MouseBtn::Middle,
            true,
            false,
            true,
            false,
            packed
        ));

        let blocked = MOUSE_CFG_BLOCKED_APPS.read().unwrap();
        assert_eq!(*blocked, vec!["valorant.exe", "cs2.exe"]);
        drop(blocked);

        // Reset defaults so test leaves clean global state
        sync_hook_settings_from_map(&std::collections::HashMap::new());
        assert!(DOCK_WIN_NUMBER_ENABLED.load(Ordering::Relaxed));
        assert!(MOUSE_CFG_RADIAL_ENABLED.load(Ordering::Relaxed));
        assert!(MOUSE_CFG_TRIGGER_HOLD.load(Ordering::Relaxed));
        assert!(MOUSE_CFG_GAME_MODE_SCOPE_ALL.load(Ordering::Relaxed));
        assert!(!MOUSE_CFG_HAS_BLOCKED_APPS.load(Ordering::Relaxed));
    }
}
