#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai_chat;
mod automations;
mod battery;
mod bluetooth;
mod clipboard;
mod context_notch;
mod commands;
mod converter;
mod diagnostics;
mod dock_extras;
mod lan_drop;
mod notifications;
mod online_share;
mod services;
mod shelf;
mod shelf_preview;
mod side_huds;
mod state;
mod tasks;
mod telegram_bot;
mod translator;
mod tray;
mod types;
mod updater;
mod utils;
mod voice;
mod wifi;
mod window_region;

use std::sync::atomic::Ordering;
use tauri::Manager;
use windows::core::BOOL;
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT};

use crate::commands::*;
use crate::services::*;
use crate::state::*;
use crate::utils::*;

unsafe extern "system" fn ctrl_handler(ctrl_type: u32) -> BOOL {
    if ctrl_type == CTRL_C_EVENT || ctrl_type == CTRL_BREAK_EVENT || ctrl_type == CTRL_CLOSE_EVENT {
        SHUTTING_DOWN.store(true, Ordering::Relaxed);
        crate::notifications::set_native_toast_suppressed(false);
        crate::notifications::unhook_toast_win_event_hooks();
        crate::converter::shutdown_converter();
        crate::translator::shutdown();
        crate::voice::shutdown();
        crate::lan_drop::shutdown();
        crate::online_share::shutdown();
        crate::automations::shutdown_local_n8n();
        set_taskbar_visibility(true, true);
        NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
        set_native_osd_suppressed(false);
        crate::side_huds::restore_screen_warmth();
        crate::commands::set_keep_awake_native(false);
        if let Ok(list) = NOTCH_HWNDS.lock() {
            for (_, h) in list.iter() {
                if *h != 0 {
                    crate::services::unregister_appbar_native(windows::Win32::Foundation::HWND(*h as *mut _));
                }
            }
        }
        if let Ok(list) = DOCK_HWNDS.lock() {
            for (_, h) in list.iter() {
                if *h != 0 {
                    crate::services::unregister_appbar_native(windows::Win32::Foundation::HWND(*h as *mut _));
                }
            }
        }
        MAIN_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
        DOCK_APPBAR_REGISTERED.store(false, Ordering::Relaxed);
    }
    BOOL(0)
}

fn main() {
    // Let the athan play without a click. Keep any arguments already set.
    {
        const AUTOPLAY: &str = "--autoplay-policy=no-user-gesture-required";
        let mut args =
            std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
        if !args.contains("--autoplay-policy") {
            if !args.is_empty() {
                args.push(' ');
            }
            args.push_str(AUTOPLAY);
            std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", args);
        }
    }

    let mut args = std::env::args_os();
    if args.nth(1).as_deref() == Some(std::ffi::OsStr::new("--taskbar-watchdog")) {
        if let (Some(pid), Some(marker)) = (args.next(), args.next()) {
            if let Ok(pid) = pid.to_string_lossy().parse::<u32>() {
                utils::run_taskbar_watchdog(pid, marker.into());
            }
        }
        return;
    }

    // Debug builds load the UI from Vite on http://127.0.0.1:1420. If launched
    // standalone (e.g. from Windows Startup) without the dev server running,
    // WebView2 renders an opaque fullscreen error page over the always-on-top
    // windows and blocks all input. Bail out early before creating any window.
    #[cfg(debug_assertions)]
    {
        use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
        use std::time::Duration;
        let addrs = [
            SocketAddr::from((Ipv6Addr::LOCALHOST, 1420)),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 1420)),
        ];
        let mut dev_server_up = false;
        'probe: for attempt in 0..3 {
            for addr in &addrs {
                if TcpStream::connect_timeout(addr, Duration::from_millis(250)).is_ok() {
                    dev_server_up = true;
                    break 'probe;
                }
            }
            if attempt < 2 {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if !dev_server_up {
            eprintln!("Zenith debug build aborted: Vite dev server is not running on localhost:1420.");
            return;
        }
    }
    let cli_convert_paths = crate::converter::parse_convert_cli_args(
        std::env::args_os().map(|s| s.to_string_lossy().into_owned()),
    );
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(ctrl_handler), true);
    }

    // Single-instance enforcement
    unsafe {
        use windows::Win32::Foundation::{CloseHandle, GetLastError};
        use windows::Win32::System::Threading::{
            CreateEventW, CreateMutexW, OpenEventW, SetEvent, SYNCHRONIZATION_ACCESS_RIGHTS,
        };

        let mutex_name: Vec<u16> = "ZenithSingleInstance"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let event_name: Vec<u16> = "ZenithOpenSettings"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let handoff_event_name: Vec<u16> = "ZenithConverterHandoff"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let h_mutex = CreateMutexW(None, true, windows::core::PCWSTR(mutex_name.as_ptr())).ok();
        let err = GetLastError();

        if err.0 == 183 {
            // Another instance is already running — forward --convert paths or open settings.
            if !cli_convert_paths.is_empty() {
                let _ = crate::converter::write_cli_handoff_paths(&cli_convert_paths);
                if let Ok(h_handoff) = OpenEventW(
                    SYNCHRONIZATION_ACCESS_RIGHTS(0x00100002),
                    false,
                    windows::core::PCWSTR(handoff_event_name.as_ptr()),
                ) {
                    let _ = SetEvent(h_handoff);
                    let _ = CloseHandle(h_handoff);
                }
            } else if let Ok(h_event) = OpenEventW(
                SYNCHRONIZATION_ACCESS_RIGHTS(0x00100002),
                false,
                windows::core::PCWSTR(event_name.as_ptr()),
            ) {
                let _ = SetEvent(h_event);
                let _ = CloseHandle(h_event);
            }
            if let Some(h) = h_mutex {
                let _ = CloseHandle(h);
            }
            return;
        }

        if let Ok(h_event) = CreateEventW(
            None,
            false,
            false,
            windows::core::PCWSTR(event_name.as_ptr()),
        ) {
            let _ = SINGLE_INSTANCE_EVENT_HANDLE.set(h_event.0 as isize);
        }
        if let Ok(h_handoff) = CreateEventW(
            None,
            false,
            false,
            windows::core::PCWSTR(handoff_event_name.as_ptr()),
        ) {
            let _ = CONVERTER_HANDOFF_EVENT_HANDLE.set(h_handoff.0 as isize);
        }
        if let Some(h) = h_mutex {
            let _ = SINGLE_INSTANCE_MUTEX_HANDLE.set(h.0 as isize);
        }
    }

    diagnostics::initialize();
    crate::utils::migrate_previous_data();
    setup_brightness_worker();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_drag::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![]),
        ))
        .invoke_handler(tauri::generate_handler![
            hide_native_osd,
            open_settings_window,
            open_sound_settings,
            open_notification_center,
            open_system_tray,
            resize_settings_window,
            minimize_settings_window,
            toggle_maximize_settings_window,
            start_mouse_recording,
            stop_mouse_recording,
            close_radial_menu,
            launch_radial_item,
            set_splash_fullscreen,
            sync_overlay_position,
            set_overlay_active_side,
            media_play_pause,
            media_next,
            media_previous,
            media_seek,
            init_dock,
            toggle_dock,
            change_dock_mode,
            change_notch_mode,
            sync_appbar,
            notch_frontend_ready,
            open_app,
            launch_new_instance,
            update_dock_rect,
            update_notch_rect,
            window_region::set_window_region,
            set_dock_hovered,
            set_notch_hovered,
            set_notch_visible,
            get_active_window_info,
            toggle_window_topmost,
            snap_active_window,
            move_window_to_next_display,
            open_files_with_app,
            move_paths_to_recycle_bin,
            setup_shelf_drop,
            shelf_thumbnail,
            shelf_drag_icon,
            shelf_prune,
            lan_drop::lan_drop_start,
            lan_drop::lan_drop_stop,
            lan_drop::lan_drop_status,
            lan_drop::lan_drop_reveal,
            shelf_open,
            get_active_windows,
            get_available_displays,
            get_tray_apps,
            show_tray_context_menu,
            activate_tray_icon,
            quit_tray_app,
            open_system_action,
            get_app_icon,
            get_installed_apps,
            save_pinned_apps,
            load_pinned_apps,
            clear_icon_cache,
            set_custom_icon,
            remove_custom_icon,
            get_custom_icons,
            set_menu_open,
            focus_window,
            focus_app_windows,
            close_window,
            quit_zenith,
            restart_zenith,
            get_volume_state,
            get_brightness,
            set_volume,
            side_huds::get_mic_state,
            side_huds::set_mic_volume,
            side_huds::toggle_mic_mute_hud,
            side_huds::get_screen_warmth,
            side_huds::set_screen_warmth,
            get_audio_sessions,
            set_app_volume,
            set_app_mute,
            set_volume_mixer_rect,
            clear_volume_mixer_rect,
            save_setting,
            load_settings,
            settings_file_readable,
            capture_window_thumbnail,
            get_wifi_status,
            set_wifi_state,
            get_bluetooth_state,
            set_bluetooth_state,
            open_bluetooth_settings,
            set_brightness,
            get_battery_saver_state,
            open_battery_saver_settings,
            get_keep_awake_state,
            set_keep_awake_state,
            battery::get_battery_details,
            get_system_accent_color,
            get_cpu_usage,
            get_ram_usage,
            get_disk_space,
            get_network_speed,
            export_settings_to_file,
            import_settings_from_file,
            reset_settings,
            get_autostart_enabled,
            set_autostart_enabled,
            diagnostics::list_auto_backups,
            diagnostics::restore_auto_backup,
            diagnostics::get_system_diagnostics,
            diagnostics::reset_system_hooks,
            updater::check_for_updates,
            updater::install_update,
            updater::get_update_state,
            dock_extras::get_dock_extras,
            dock_extras::open_dock_extra,
            dock_extras::eject_dock_extra,
            dock_extras::get_dock_drives,
            wifi::wifi_list_networks,
            wifi::wifi_scan,
            wifi::wifi_connect,
            wifi::wifi_disconnect,
            wifi::wifi_forget,
            wifi::wifi_open_settings,
            bluetooth::bluetooth_list_devices,
            bluetooth::bluetooth_set_connected,
            bluetooth::bluetooth_discovery,
            bluetooth::bluetooth_pair,
            bluetooth::bluetooth_pairing_respond,
            bluetooth::bluetooth_unpair,
            translator_get_local_status,
            translator_list_local_models,
            translator_start_download,
            translator_cancel_download,
            translator_delete_local_model,
            translator_test_connection,
            translator_set_hotkeys_paused,
            translator_submit_region,
            translator_cancel_region,
            translator_close_overlay,
            translator_close_card,
            translator_save_card_position,
            translator_copy_text,
            translator_get_initial_state,
            set_notch_keyboard_focus,
            tasks_get_snapshot,
            tasks_add_task,
            tasks_toggle_task,
            tasks_update_task,
            tasks_delete_task,
            tasks_add_note,
            tasks_update_note,
            tasks_delete_note,
            tasks_sync_now,
            tasks_google_get_status,
            tasks_google_start_auth,
            tasks_google_disconnect,
            tasks_test_notion,
            tasks_open_settings,
            ai_chat_get_state,
            ai_chat_new_conversation,
            ai_chat_select_conversation,
            ai_chat_delete_conversation,
            ai_chat_prepare_attachments,
            ai_chat_send_message,
            ai_chat_cancel,
            ai_chat_open_settings,
            converter::converter_convert,
            converter::converter_cancel,
            converter::converter_status,
            converter::converter_ensure_core,
            converter::converter_list_engines,
            converter::converter_install_engine,
            converter::converter_remove_engine,
            converter::converter_set_overlay_open,
            converter::converter_set_progress_rect,
            converter::converter_clear_progress_rect,
            converter::converter_get_state,
            converter::converter_save_profiles,
            converter::converter_save_presets,
            converter::converter_save_watch_rules,
            converter::converter_get_watch_statuses,
            converter::converter_toggle_explorer_menu,
            converter::converter_clear_history,
            converter::converter_open_output,
            converter::converter_load_image_preview,
            converter::converter_fetch_browser_asset,
            voice::voice_get_status,
            voice::voice_download_runtime_and_model,
            voice::voice_cancel_download,
            voice::voice_delete_model,
            voice::voice_start_recording,
            voice::voice_stop_recording,
            voice::voice_cancel_recording,
            voice::voice_toggle_recording,
            voice::voice_test_engine,
            notifications::get_windows_notifications,
            notifications::get_windows_notification_duration_secs,
            notifications::dismiss_windows_notification,
            notifications::clear_all_windows_notifications,
            notifications::activate_windows_notification,
            notifications::set_windows_notifications_mode,
            notifications::trigger_test_windows_notification,
            clipboard::clipboard_get_history,
            clipboard::clipboard_toggle_pin,
            clipboard::clipboard_delete_item,
            clipboard::clipboard_clear_history,
            clipboard::clipboard_paste_item,
            clipboard::clipboard_translate_item,
            context_notch::context_get_meeting_state,
            context_notch::context_toggle_mic_mute,
            context_notch::context_ocr_image,
            context_notch::context_convert_image,
            online_share::online_share_items,
            online_share::online_share_stop_tunnel,
            online_share::online_share_check_cloudflared,
            automations::automations_get_snapshot,
            automations::automations_save_n8n_config,
            automations::automations_save_telegram_config,
            automations::automations_upsert_task,
            automations::automations_delete_task,
            automations::automations_toggle_task,
            automations::automations_run_now,
            automations::automations_approve_run,
            automations::automations_reject_run,
            automations::automations_clear_runs,
            automations::automations_test_n8n,
            automations::automations_test_webhook,
            automations::automations_get_n8n_template,
            automations::automations_regenerate_callback_secret,
            automations::automations_open_settings,
            automations::automations_start_local_n8n,
            automations::automations_stop_local_n8n,
            automations::telegram_start_pairing,
            automations::telegram_unlink,
            automations::telegram_send_test
        ])
        .setup(move |app| {
            crate::converter::set_main_thread_id(std::thread::current().id());
            init_taskbar_marker(app.handle());
            // Populate the settings cache before anything else: a webview can
            // invoke save_setting as soon as it loads, which happens before the
            // rest of this hook runs.
            crate::utils::init_settings_cache(app.handle());
            crate::commands::sync_autostart_on_startup(app.handle());
            crate::notifications::setup_notifications(app.handle().clone());
            crate::clipboard::setup_clipboard_monitor(app.handle().clone());
            crate::context_notch::setup_context_monitor(app.handle().clone());
            crate::converter::sync_trigger_config_from_settings(app.handle());
            crate::converter::sync_explorer_menu_from_settings(app.handle());
            crate::converter::start_enabled_watches(app.handle());
            crate::voice::init(app.handle().clone());

            // Register system tray icon immediately on startup with a persistent ID
            {
                use tauri::menu::{Menu, MenuItem};
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
                let initial_lang = crate::utils::get_setting_str(app.handle(), "zenith-language");
                let initial_strings = crate::commands::localized_strings(initial_lang.as_deref());
                let quit_item = MenuItem::with_id(app, "quit", initial_strings.quit_zenith, true, None::<&str>)?;
                let restart_item =
                    MenuItem::with_id(app, "restart", initial_strings.restart_zenith, true, None::<&str>)?;
                let settings_item =
                    MenuItem::with_id(app, "settings", initial_strings.open_settings, true, None::<&str>)?;
                let _ = crate::state::TRAY_MENU_HANDLES.set(crate::state::TrayMenuHandles {
                    settings: settings_item.clone(),
                    restart: restart_item.clone(),
                    quit: quit_item.clone(),
                });
                let menu = Menu::with_items(app, &[&settings_item, &restart_item, &quit_item])?;
                let ah = app.handle().clone();
                let default_icon = app.default_window_icon().cloned().or_else(|| {
                    tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png")).ok()
                });
                let icon_pixels = default_icon
                    .as_ref()
                    .map(|img| (img.rgba().to_vec(), img.width(), img.height()));

                if let Some(icon) = default_icon {
                    cleanup_stale_tray_icon_from_marker();
                    let tray = TrayIconBuilder::with_id("zenith-tray")
                        .icon(icon)
                        .tooltip("Zenith")
                        .menu(&menu)
                        .show_menu_on_left_click(false)
                        .on_menu_event(move |_, event| match event.id().as_ref() {
                            "quit" => {
                                diagnostics::record("shutdown", "source=tray");
                                SHUTTING_DOWN.store(true, Ordering::Relaxed);
                                let _ = ah.remove_tray_by_id("zenith-tray");
                                cleanup_win32_tray_icon();
                                crate::notifications::set_native_toast_suppressed(false);
                                crate::notifications::unhook_toast_win_event_hooks();
                                crate::converter::shutdown_converter();
                                crate::translator::shutdown();
                                crate::voice::shutdown();
                                crate::lan_drop::shutdown();
                                crate::online_share::shutdown();
                                crate::automations::shutdown_local_n8n();
                                crate::clipboard::shutdown(&ah);
                                crate::commands::release_appbars(&ah);
                                set_taskbar_visibility(true, true);
                                NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
                                set_native_osd_suppressed(false);

                                ah.exit(0);
                            }
                            "restart" => {
                                diagnostics::record("restart", "source=tray");
                                SHUTTING_DOWN.store(true, Ordering::Relaxed);
                                let _ = ah.remove_tray_by_id("zenith-tray");
                                cleanup_win32_tray_icon();
                                crate::notifications::set_native_toast_suppressed(false);
                                crate::notifications::unhook_toast_win_event_hooks();
                                crate::converter::shutdown_converter();
                                crate::translator::shutdown();
                                crate::voice::shutdown();
                                crate::lan_drop::shutdown();
                                crate::online_share::shutdown();
                                crate::automations::shutdown_local_n8n();
                                crate::clipboard::shutdown(&ah);
                                crate::commands::release_appbars(&ah);
                                if let Some(w) = ah.get_webview_window("settings") {
                                    let _ = w.destroy();
                                }
                                set_taskbar_visibility(true, true);
                                NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
                                set_native_osd_suppressed(false);
                                close_single_instance_handles();

                                ah.restart();
                            }
                            "settings" => {
                                crate::commands::open_settings_window(ah.clone());
                            }
                            _ => {}
                        })
                        .on_tray_icon_event(|tray, event| {
                            if let TrayIconEvent::Click {
                                button: MouseButton::Left,
                                button_state: MouseButtonState::Up,
                                ..
                            } = event
                            {
                                crate::commands::open_settings_window(tray.app_handle().clone());
                            }
                        })
                        .build(app);

                    match tray {
                        Ok(tray_icon) => {
                            app.manage(tray_icon.clone());
                            diagnostics::record("tray", "tray icon registered successfully");
                            let tray_hwnd = tray_icon
                                .with_inner_tray_icon(|inner| inner.window_handle() as isize)
                                .unwrap_or(0);
                            if tray_hwnd != 0 {
                                if let Ok(mut guard) = WIN32_TRAY_REG.lock() {
                                    *guard = Some((tray_hwnd, 1, 0));
                                }
                                save_tray_hwnd_marker(tray_hwnd, 1);
                            }
                            let verify_app = app.handle().clone();
                            let _keep_tray = tray_icon;
                            tauri::async_runtime::spawn(async move {
                                for (attempt, delay_ms) in
                                    [150u64, 1000, 2500, 5000].into_iter().enumerate()
                                {
                                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms))
                                        .await;
                                    if SHUTTING_DOWN.load(Ordering::Relaxed) {
                                        return;
                                    }
                                    let (tx, rx) = tokio::sync::oneshot::channel();
                                    let pixels = icon_pixels.clone();
                                    let dispatch_res = verify_app.run_on_main_thread(move || {
                                        let res = ensure_win32_tray_icon_on_main(
                                            tray_hwnd,
                                            pixels
                                                .as_ref()
                                                .map(|(bytes, w, h)| (bytes.as_slice(), *w, *h)),
                                        );
                                        let _ = tx.send(res);
                                    });
                                    match (dispatch_res, rx.await) {
                                        (Ok(()), Ok(Ok(mode))) => {
                                            diagnostics::record(
                                                "tray_confirmed",
                                                &format!("attempt={attempt} {mode}"),
                                            );
                                            return;
                                        }
                                        (Ok(()), Ok(Err(err))) => {
                                            diagnostics::record(
                                                "tray_retry",
                                                &format!("attempt={attempt} err={err}"),
                                            );
                                        }
                                        (dispatch_err, recv_res) => {
                                            diagnostics::record(
                                                "tray_retry",
                                                &format!(
                                                    "attempt={attempt} dispatch={:?} recv={:?}",
                                                    dispatch_err.is_ok(),
                                                    recv_res.is_ok()
                                                ),
                                            );
                                        }
                                    }
                                }
                            });
                        }
                        Err(e) => diagnostics::record(
                            "tray_error",
                            &format!("failed to register tray icon: {e}"),
                        ),
                    }
                }
            }
            // Crash-recovery: if a previous session was force-killed while the native
            // taskbar was hidden, restore it now. Runs before the frontend re-hides it
            // (init_dock fires after a delay), so the flag must be removed first.
            if taskbar_marker_exists() {
                restore_taskbar_after_crash();
                NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
            }

            // Update check on startup (non-blocking). Always runs so the UI can
            // show an update badge; auto-install only happens when the user
            // enabled it and the release has aged past the rollout gate.
            {
                let app_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    updater::run_startup_check(app_handle).await;
                });
            }

            let window = app.get_webview_window("main").unwrap();
            let dock_win = app.get_webview_window("dock").unwrap();
            if let Ok(hwnd) = dock_win.hwnd() {
                DOCK_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
            }

            for label in ["main", "main-2", "main-3", "dock", "dock-2", "dock-3"] {
                if let Some(w) = app.get_webview_window(label) {
                    if let Ok(hwnd) = w.hwnd() {
                        crate::utils::make_frameless_transparent(hwnd);
                        crate::utils::re_assert_topmost(hwnd);
                        crate::utils::set_click_through(hwnd, true);
                        if label.starts_with("dock") {
                            if let Ok(mut lock) = DOCK_HWNDS.lock() {
                                lock.push((label.to_string(), hwnd.0 as isize));
                            }
                        } else {
                            if let Ok(mut lock) = NOTCH_HWNDS.lock() {
                                lock.push((label.to_string(), hwnd.0 as isize));
                            }
                        }
                    }
                }
            }

            // Sync window rects initially and on event
            let win_clone = window.clone();
            let update_main_rect = move || {
                if let (Ok(p), Ok(s)) = (win_clone.outer_position(), win_clone.outer_size()) {
                    if let Ok(mut lock) = MAIN_WINDOW_RECT.lock() {
                        *lock = Some((p, s));
                    }
                }
            };

            let dock_clone = dock_win.clone();
            let update_dock_window_rect = move || {
                if let (Ok(p), Ok(s)) = (dock_clone.outer_position(), dock_clone.outer_size()) {
                    if let Ok(mut lock) = DOCK_WINDOW_RECT.lock() {
                        *lock = Some((p, s));
                    }
                }
            };

            update_main_rect();
            update_dock_window_rect();

            let u_main = update_main_rect.clone();
            let handle_for_events = app.handle().clone();
            window.on_window_event(move |e| match e {
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                    u_main();
                    sync_overlays(&handle_for_events);
                }
                tauri::WindowEvent::ScaleFactorChanged { .. } => {
                    // Re-evaluate against the configured notch mode instead of
                    // registering unconditionally: on wake / display re-init a
                    // scale change in smart/peek mode must not reserve the top
                    // strip (issue #109).
                    let h = handle_for_events.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                        reconcile_main_appbar(&h);
                        sync_overlays(&h);
                    });
                }
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    restore_taskbar_and_exit(&handle_for_events);
                }
                _ => {}
            });

            let u_dock = update_dock_window_rect.clone();
            let dock_for_events = dock_win.clone();
            let handle_for_dock_events = app.handle().clone();
            dock_win.on_window_event(move |e| match e {
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                    u_dock();
                    sync_overlays(&handle_for_dock_events);
                }
                tauri::WindowEvent::ScaleFactorChanged { .. } => {
                    let h = handle_for_dock_events.clone();
                    if DOCK_APPBAR_REGISTERED.load(Ordering::Relaxed) {
                        let w = dock_for_events.clone();
                        tauri::async_runtime::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                            register_dock_appbar(w);
                            sync_overlays(&h);
                        });
                    } else {
                        sync_overlays(&h);
                    }
                }
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    restore_taskbar_and_exit(&handle_for_dock_events);
                }
                _ => {}
            });

            sync_overlays(app.handle());

            // Initialize the overlay window — on Windows, set_position doesn't
            // take effect on a window that has never been shown. Show it once
            // to register it with the compositor, then hide immediately.
            if let Some(ov_win) = app.get_webview_window("overlay") {
                // Layered from the start, like the notch and dock (see
                // set_click_through): the overlay has a window region too.
                if let Ok(hwnd) = ov_win.hwnd() {
                    OVERLAY_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
                    crate::utils::make_frameless_transparent(hwnd);
                    crate::utils::set_click_through(hwnd, true);
                    unsafe {
                        use windows::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
                        use windows::Win32::UI::WindowsAndMessaging::{SetWindowTextW, ShowWindow, SW_SHOWNA};
                        use windows::core::w;
                        let _ = SetWindowTextW(hwnd, w!(""));
                        let rgn = CreateRectRgn(0, 0, 0, 0);
                        let _ = SetWindowRgn(hwnd, Some(rgn), false);
                        let _ = ShowWindow(hwnd, SW_SHOWNA);
                    }
                }
                let overlay_handle = app.handle().clone();
                ov_win.on_window_event(move |e| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                        api.prevent_close();
                        restore_taskbar_and_exit(&overlay_handle);
                    }
                });
                crate::converter::setup_converter_drop(app.handle());
                let converter_drop_app = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                    let ah = converter_drop_app.clone();
                    let _ = converter_drop_app.run_on_main_thread(move || {
                        crate::converter::setup_converter_drop(&ah);
                    });
                });
            }

            watch_webview_processes(app.handle());
            setup_mouse_hook(app.handle().clone());
            setup_display_change_monitor(app.handle().clone());
            reposition_displays(app.handle().clone());
            setup_window_change_hook(app.handle().clone());
            {
                let _ = crate::state::THUMBNAIL_CACHE
                    .set(std::sync::Mutex::new(std::collections::HashMap::new()));
                let _ = crate::state::FOCUS_TIMESTAMPS
                    .set(std::sync::Mutex::new(std::collections::HashMap::new()));
                // Initialize before the scan so its results are actually stored.
                let _ = crate::state::INSTALLED_APPS_CACHE.set(std::sync::Mutex::new(Vec::new()));
            }
            setup_thumbnail_capture(app.handle().clone());
            trigger_app_scan();
            let tx = setup_system_worker(app.handle().clone());
            side_huds::start_side_huds_worker(app.handle().clone());
            let _ = COMMAND_SENDER.set(tx.clone());
            services::setup_keyboard_hook(app.handle().clone());
            setup_taskbar_hook();
            setup_audio_visualization(app.handle().clone());
            setup_settings_watcher(app.handle().clone());
            diagnostics::record("services_ready", "hooks and settings watcher initialized");
            wifi::setup_wifi_notifications(app.handle().clone());
            bluetooth::setup_bluetooth_notifications(app.handle().clone());
            translator::init(app.handle());
            diagnostics::record("translator_ready", "translator hotkeys initialized");
            automations::start_automations_worker(app.handle().clone());
            telegram_bot::start_telegram_worker(app.handle().clone());

            // Listen for second-instance signal to open settings
            if let Some(&h_event) = SINGLE_INSTANCE_EVENT_HANDLE.get() {
                if h_event != 0 {
                    let app_handle = app.handle().clone();
                    std::thread::spawn(move || {
                        use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
                        use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
                        let h_event = HANDLE(h_event as *mut _);
                        loop {
                            let result = unsafe { WaitForSingleObject(h_event, INFINITE) };
                            if result != WAIT_OBJECT_0 || SHUTTING_DOWN.load(Ordering::Relaxed) {
                                break;
                            }
                            crate::commands::open_settings_window(app_handle.clone());
                        }
                    });
                }
            }

            // Listen for second-instance --convert CLI handoff signal
            if let Some(&h_handoff) = CONVERTER_HANDOFF_EVENT_HANDLE.get() {
                if h_handoff != 0 {
                    let app_handle = app.handle().clone();
                    std::thread::spawn(move || {
                        use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
                        use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
                        let h_handoff = HANDLE(h_handoff as *mut _);
                        loop {
                            let result = unsafe { WaitForSingleObject(h_handoff, INFINITE) };
                            if result != WAIT_OBJECT_0 || SHUTTING_DOWN.load(Ordering::Relaxed) {
                                break;
                            }
                            let paths = crate::converter::take_cli_handoff_paths();
                            if !paths.is_empty() {
                                crate::converter::enqueue_cli_convert_paths(&app_handle, paths);
                            }
                        }
                    });
                }
            }

            if !cli_convert_paths.is_empty() {
                crate::converter::begin_cli_startup_batch(&cli_convert_paths);
                let app_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(750)).await;
                    let mut ready = false;
                    for _ in 0..120 {
                        if SHUTTING_DOWN.load(Ordering::Relaxed) {
                            crate::converter::cancel_cli_startup_batch();
                            return;
                        }
                        if app_handle.get_webview_window("overlay").is_some()
                            && !OVERLAY_IN_SPLASH.load(Ordering::Relaxed)
                        {
                            ready = true;
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    }
                    if ready && !SHUTTING_DOWN.load(Ordering::Relaxed) {
                        crate::converter::finish_cli_startup_batch(&app_handle);
                    } else {
                        crate::converter::cancel_cli_startup_batch();
                    }
                });
            }

            if let Some(settings_win) = app.get_webview_window("settings") {
                crate::commands::sync_language_from_cache(app.handle());
                let win_clone = settings_win.clone();
                settings_win.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = win_clone.hide();
                    }
                });
            }
            diagnostics::record("setup_complete", "entering event loop");
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            diagnostics::record("exit", "restoring native taskbar");
            SHUTTING_DOWN.store(true, Ordering::Relaxed);
            let _ = app_handle.remove_tray_by_id("zenith-tray");
            cleanup_win32_tray_icon();
            crate::notifications::set_native_toast_suppressed(false);
            crate::notifications::unhook_toast_win_event_hooks();
            crate::converter::shutdown_converter();
            crate::translator::shutdown();
            crate::voice::shutdown();
            crate::lan_drop::shutdown();
            crate::automations::shutdown_local_n8n();
            crate::commands::release_appbars(app_handle);
            set_taskbar_visibility(true, true);
            NATIVE_TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
            set_native_osd_suppressed(false);
        }
    });
}

static WIN32_TRAY_REG: std::sync::Mutex<Option<(isize, u32, isize)>> = std::sync::Mutex::new(None);

fn create_tray_hicon(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    use image::imageops::FilterType;
    use windows::Win32::UI::WindowsAndMessaging::CreateIcon;

    let rgba_img = image::RgbaImage::from_raw(width, height, rgba.to_vec())?;
    let resized = if width != 32 || height != 32 {
        image::imageops::resize(&rgba_img, 32, 32, FilterType::Lanczos3)
    } else {
        rgba_img
    };

    let w = resized.width() as usize;
    let h = resized.height() as usize;
    let mut bgra = Vec::with_capacity(w * h * 4);
    let stride = w.div_ceil(8);
    let mut and_mask = vec![0u8; stride * h];

    for (y, row) in resized.rows().enumerate() {
        for (x, px) in row.enumerate() {
            let [r, g, b, a] = px.0;
            bgra.extend_from_slice(&[b, g, r, a]);
            if a == 0 {
                and_mask[y * stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }

    unsafe {
        CreateIcon(
            None,
            w as i32,
            h as i32,
            1,
            32,
            and_mask.as_ptr(),
            bgra.as_ptr(),
        )
        .ok()
    }
}

fn has_win32_tray_icon(tray_hwnd: isize, tray_id: u32) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};

    if tray_hwnd == 0 {
        return false;
    }
    let id = NOTIFYICONIDENTIFIER {
        cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: HWND(tray_hwnd as *mut std::ffi::c_void),
        uID: tray_id,
        ..Default::default()
    };
    unsafe { Shell_NotifyIconGetRect(&id).is_ok() }
}

fn ensure_win32_tray_icon_on_main(
    tray_hwnd: isize,
    icon_pixels: Option<(&[u8], u32, u32)>,
) -> Result<&'static str, String> {
    use windows::core::w;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, FindWindowW, IsWindow, HICON};

    // Matches tray-icon-0.24.1::counter initial value (1) and WM_USER_TRAYICON (6002).
    const TRAY_INTERNAL_ID: u32 = 1;
    const WM_USER_TRAYICON: u32 = 6002;

    if tray_hwnd == 0 {
        return Err("tray HWND is null".to_string());
    }

    if has_win32_tray_icon(tray_hwnd, TRAY_INTERNAL_ID) {
        return Ok("native");
    }

    let hwnd = HWND(tray_hwnd as *mut std::ffi::c_void);
    let hicon = icon_pixels
        .and_then(|(bytes, w, h)| create_tray_hicon(bytes, w, h))
        .unwrap_or_default();
    let hicon_valid = !hicon.is_invalid();

    let mut tip = [0u16; 128];
    for (dst, src) in tip.iter_mut().zip("Zenith".encode_utf16()) {
        *dst = src;
    }

    let mut flags = NIF_MESSAGE | NIF_TIP;
    if hicon_valid {
        flags |= NIF_ICON;
    }

    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_INTERNAL_ID,
        uFlags: flags,
        uCallbackMessage: WM_USER_TRAYICON,
        hIcon: hicon,
        szTip: tip,
        ..Default::default()
    };

    let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool()
        || unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool();
    if !ok {
        let err = std::io::Error::last_os_error();
        let shell_tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }
            .map(|h| !h.is_invalid())
            .unwrap_or(false);
        let is_win = unsafe { IsWindow(Some(hwnd)) }.as_bool();
        if hicon_valid {
            unsafe {
                let _ = DestroyIcon(hicon);
            }
        }
        return Err(format!(
            "Shell_NotifyIconW failed: {err} (shell_tray={shell_tray}, is_win={is_win}, hicon={hicon_valid}, cb={})",
            nid.cbSize
        ));
    }

    if let Ok(mut guard) = WIN32_TRAY_REG.lock() {
        if let Some((_, _, old_hicon)) = guard.take() {
            if old_hicon != 0 {
                unsafe {
                    let _ = DestroyIcon(HICON(old_hicon as *mut std::ffi::c_void));
                }
            }
        }
        *guard = Some((tray_hwnd, TRAY_INTERNAL_ID, hicon.0 as isize));
    }

    if has_win32_tray_icon(tray_hwnd, TRAY_INTERNAL_ID) {
        Ok("win32_repair")
    } else {
        Err("Shell_NotifyIconGetRect failed after NIM_ADD".to_string())
    }
}

fn tray_hwnd_marker_path() -> std::path::PathBuf {
    std::env::temp_dir().join("zenith-tray-hwnd.txt")
}

fn save_tray_hwnd_marker(tray_hwnd: isize, tray_id: u32) {
    if tray_hwnd == 0 {
        return;
    }
    let _ = std::fs::write(tray_hwnd_marker_path(), format!("{tray_hwnd}:{tray_id}"));
}

fn cleanup_stale_tray_icon_from_marker() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW};
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;

    let path = tray_hwnd_marker_path();
    let Ok(content) = std::fs::read_to_string(&path) else {
        return;
    };
    let _ = std::fs::remove_file(&path);
    let Some((hwnd_s, id_s)) = content.trim().split_once(':') else {
        return;
    };
    let (Ok(hwnd_raw), Ok(tray_id)) = (hwnd_s.parse::<isize>(), id_s.parse::<u32>()) else {
        return;
    };
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
    // Only delete if the previous tray window no longer exists (dead/killed process).
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return;
    }
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: tray_id,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub(crate) fn cleanup_win32_tray_icon() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

    if let Ok(mut guard) = WIN32_TRAY_REG.lock() {
        if let Some((hwnd_raw, tray_id, hicon_raw)) = guard.take() {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: HWND(hwnd_raw as *mut std::ffi::c_void),
                uID: tray_id,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                if hicon_raw != 0 {
                    let _ = DestroyIcon(HICON(hicon_raw as *mut std::ffi::c_void));
                }
            }
        }
    }
    let _ = std::fs::remove_file(tray_hwnd_marker_path());
}
