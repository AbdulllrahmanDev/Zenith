# Zenith Stability, Cleanup & Architecture Refactoring Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate notch/dock/hook hangs and freezes, fix production/built-version glitches, remove unused files/assets/commands (including `sehaz.space` announcements), and modularize oversized Rust and TypeScript files for readability and maintainability.

**Architecture:** Fix stability and correctness first across Rust (`services`, `commands`, `utils`, `main`, `tasks`, `ai_chat`, `translator/automation`) and Frontend (`App`, `Dock`, `Overlay`, `windowRegion`, `settingsMirror`, `useWeather`, `useSettings`), prune dead code and ~11.6 MB of unused `public/` assets, and then decompose the largest Rust and frontend monoliths into single-responsibility modules/hooks/components while preserving all active IPC contracts and `settings.json` keys.

**Tech Stack:** Tauri v2, Rust (Windows 0.61 crate, Tokio, Win32 APIs), React 19, TypeScript, Vite, Bun 1.4.4.

## Global Constraints

- Windows-only Tauri v2 app (Rust backend + React 19/TypeScript frontend; Bun is the package manager; never create `package-lock.json`).
- Every exit/restart path MUST restore the native Windows taskbar and unregister AppBars.
- Never break `settings.json` schema (`zenith-*` flat string keys) or `generate_handler!` IPC compatibility for active frontend calls.
- Remove `https://zenith.sehaz.space/announcements.json` and `useAnnouncement` completely (user confirmed).
- Required verification gates:
  - Frontend tasks: `bun run build` (`tsc && vite build`) AND `bun test` (all tests passing, 0 failures).
  - Rust tasks: `cargo clippy --locked --all-targets` (0 warnings) AND `cargo test --locked` (all tests passing, 0 failures) inside `src-tauri/`.

## Review Focus

- Low-level Windows hooks (`WH_MOUSE_LL`, `WH_KEYBOARD_LL`, `SetWinEventHook`) must never hold mutexes, run `EnumWindows`, call `SendInput`, or perform disk `sync_all()` inside the hook callback.
- AppBar mutexes (`MAIN_APPBAR_LOCK`, `DOCK_APPBAR_LOCK`) must not be held across `window.show()`/`hide()` or cross-thread main-thread dispatches, and Tokio workers must use `spawn_blocking` for Win32/disk operations.
- Atomic JSON writes must never `remove_file` before `rename`/`MoveFileExW` replacement.
- `windowRegion` updates must be coalesced and bounded so spring animations cannot flood `SetWindowRgn` or leak `matchMedia` listeners.
- `settingsMirror` must never trigger startup `location.reload()` loops on local-only keys such as `zenith-last-resolved-location`.

---

### Task 1: Fix Rust Main-Thread Stalls, Hook Freezes, AppBar Deadlocks & Blocking Commands
**Files:** `src-tauri/src/services.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/utils.rs`, `src-tauri/src/main.rs`, `src-tauri/src/tasks.rs`, `src-tauri/src/ai_chat.rs`
- [ ] **Step 1:** Fix `taskbar_event_proc` (`services.rs:648-670`): return early when `id_object != 0 || id_child != 0`, remove `|| any_native_taskbar_visible()` fallback, and dispatch `set_taskbar_visibility(false, false)` via a debounced background worker.
- [ ] **Step 2:** Fix `mouse_hook_proc` (`services.rs:3879-4134`): mirror mouse-hook settings into lock-free atomics updated on init and `save_setting`; offload `is_start_menu_open()`, `get_foreground_process_name()`, `inject_synthetic_mouse()`, and spawned actions onto a dedicated bounded `std::sync::mpsc` worker thread; reuse `MH_CACHED_MON_POS`/`MH_CACHED_MON_SIZE` in `process_mouse_position`; coalesce `focus_event_proc`/`thumbnail_capture_proc` on a worker instead of spawning a raw OS thread per event.
- [ ] **Step 3:** Move `WH_KEYBOARD_LL` (`services.rs:43-74, 166-234`) onto a dedicated OS thread with message loop, reading `dock_win_number_enabled` from `AtomicBool` and dispatching `send_start_menu_mask()` / Win+1-9 actions to a worker.
- [ ] **Step 4:** Release `MAIN_APPBAR_LOCK`/`DOCK_APPBAR_LOCK` before `window.show()`/`hide()`, and wrap `reconcile_main_appbar`/`register_dock_appbar`/`reposition_all_windows` calls from Tokio contexts (`ScaleFactorChanged`, `WM_DISPLAYCHANGE`, `WM_POWERBROADCAST`, `TaskbarCreated`) in `tokio::task::spawn_blocking`.
- [ ] **Step 5:** Fix `setup_settings_watcher` (`commands.rs:4635-4682`) by adding `FILE_FLAG_OVERLAPPED` to `CreateFileW` and honoring `SHUTTING_DOWN`.
- [ ] **Step 6:** Convert blocking disk/IPC `#[tauri::command]` handlers (`save_setting`, `load_settings`, `settings_file_readable`, `save_pinned_apps`, `reset_settings`, `tasks_*`, `ai_chat_*`, `translator_copy_text`, `get_network_speed`, `get_disk_space`) to `pub async fn` with `tauri::async_runtime::spawn_blocking` (including `load_store`/`mutate_store` inside `tasks_sync_now`), preserving exact IPC signatures.
- [ ] **Step 7:** Add unit tests for taskbar event filtering (`should_handle_taskbar_event`) and atomic mouse/keyboard hook settings cache; run `cargo clippy --locked --all-targets` and `cargo test --locked`; commit.

### Task 2: Fix Rust Shutdown Paths, Production Panics, Non-Atomic JSON Writes & Win32 Hygiene
**Files:** `src-tauri/src/main.rs`, `src-tauri/src/utils.rs`, `src-tauri/src/tasks.rs`, `src-tauri/src/ai_chat.rs`, `src-tauri/src/converter.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/services.rs`, `src-tauri/src/translator/automation.rs`
- [ ] **Step 1:** Set `SHUTTING_DOWN` and release AppBars + restore taskbar in `RunEvent::Exit` and `ctrl_handler`; check `SHUTTING_DOWN` in background loops (`setup_audio_visualization`, `setup_system_worker`, `setup_settings_watcher`, `open_system_tray`), unhook stored `SetWinEventHook` handles on shutdown, and signal single-instance/converter-handoff events before closing handles.
- [ ] **Step 2:** Guard reachable `.unwrap()` panics (`ICON_CACHE.get()` in `commands.rs:2176`, `path.file_stem()` in `services.rs:4683`, `window.hwnd()` in `services.rs:4770`, and `.lock().unwrap_or_else(|e| e.into_inner())` on shared caches).
- [ ] **Step 3:** Implement safe replacement in `utils::atomic_write_file` (`MoveFileExW` with `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`, never calling `remove_file` first) and replace duplicate `write_json_atomic` in `tasks.rs`, `ai_chat.rs`, and `converter.rs`. Add unit tests for atomic write preservation.
- [ ] **Step 4:** Fix Win32 resource hygiene (`SetLayeredWindowAttributes` before clearing `WS_EX_LAYERED`, `DeleteObject(rgn)` if `SetWindowRgn` fails, `GlobalFree` on clipboard failure, `RegisterClassExW`/`CreateWindowExW` matching `DefWindowProcW`, `CREATE_NO_WINDOW` on `--taskbar-watchdog`, and clippy `as_chunks_mut::<4>().0` in `utils.rs:1575`).
- [ ] **Step 5:** Run `cargo clippy --locked --all-targets` and `cargo test --locked`; commit.

### Task 3: Fix Frontend Freezes, Hangs, Production Glitches, Remove `sehaz.space` & Fix Failing Tests
**Files:** `src/hooks/settingsMirror.ts`, `src/windowRegion.ts`, `src/windowRegion.test.ts`, `src/App.tsx`, `src/Dock.tsx`, `src/Overlay.tsx`, `src/Settings.tsx`, `src/Settings.css`, `src/settings/useSettings.ts`, `src/hooks/useWeather.ts`, `src/utils/prayerSchedule.ts`, `scripts/prayerSchedule.test.ts`, delete `src/hooks/useAnnouncement.ts`
- [ ] **Step 1:** Delete `src/hooks/useAnnouncement.ts` and remove all `sehaz.space` / announcement imports, hooks, UI, and CSS from `App.tsx`, `Settings.tsx`, `Settings.css`.
- [ ] **Step 2:** Add `"zenith-last-resolved-location"` to `LOCAL_ONLY_KEYS` in `src/hooks/settingsMirror.ts`.
- [ ] **Step 3:** Cap/coalesce `held` rects in `src/windowRegion.ts` + add `dispose()` for `matchMedia`; throttle/coalesce `ResizeObserver` region updates in `App.tsx`; update `src/windowRegion.test.ts`.
- [ ] **Step 4:** Add explicit dependency arrays to the unbounded `useEffect` hooks in `Dock.tsx:938-970` and `Overlay.tsx:1333-1337`.
- [ ] **Step 5:** Gate telemetry/battery/window/monitor polling by visibility and widget enablement; replace 200ms toast countdown intervals in `App.tsx` with CSS animations; gate `Dock.tsx` thumbnail capture by `dockPreviewEnabled` and hovered HWND keys; deduplicate in-flight `fetchIcon` requests and clean up retry timers; fix `AddAppPopup` `null` icon loop.
- [ ] **Step 6:** Fix production bugs & leaks: boolean coercion in `App.tsx:1482-1484` & `Overlay.tsx:1097-1102, 1141-1142`, hydrate edge toggles + stable ref-backed listeners in `Overlay.tsx`, fix `useWeather.ts` (`0°` check, setting keys, single startup fetch), fix `initBattery`/`waitForSplash`/`listen` cleanups, pure `setMediaInfo`, `interactionState` dep arrays, city-search `AbortController`, and non-reloading error handling in `useSettings.ts`.
- [ ] **Step 7:** Fix the 2 failing tests in `scripts/prayerSchedule.test.ts` (`cacheKeyFor` auto mode vs `prayerSchedule.ts`, `HijriDateInfo` assertion).
- [ ] **Step 8:** Run `bun run build` and `bun test`; commit.

### Task 4: Remove Unused Files, ~11.6 MB Unused Assets, Unused Tauri Commands & Duplicate Rust Helpers
**Files:** `src/radial/RovylLogo.tsx`, `src/radial/iconMap.tsx`, `src/assets/react.svg`, `public/*`, `src-tauri/src/commands.rs`, `src-tauri/src/main.rs`, `src-tauri/src/services.rs`, `src-tauri/src/utils.rs`, `src-tauri/src/converter.rs`, `src-tauri/src/tasks.rs`, `src-tauri/src/ai_chat.rs`
- [ ] **Step 1:** Verify unreferenced status via grep, then delete `src/radial/RovylLogo.tsx`, `src/radial/iconMap.tsx`, `src/assets/react.svg`, and the unused `public/` assets (`bloom-*`, `images/prayers/*.jpg`, `images/rovyl/*.png`, `zenith-color-*.png`, `zenith-white-no-bg-nosmile-*.png`, `zenith.png`, `tauri.svg`).
- [ ] **Step 2:** Remove `#[tauri::command]` from `get_windows_accent_color`, verify and remove the 12 unused IPC commands from `generate_handler!` and dead wrappers, clean up dead `#[allow(dead_code)]` items, and consolidate duplicate `process_image_path`/`get_now_ms`/`open_ms_settings_uri` helpers.
- [ ] **Step 3:** Run `bun run build`, `bun test`, `cargo clippy --locked --all-targets`, and `cargo test --locked`; commit.

### Task 5: Modularize Rust `utils.rs` and `commands.rs`
**Files:** `src-tauri/src/utils/{mod,taskbar,settings_io,win32_window,win32_process}.rs`, `src-tauri/src/commands/{mod,window_mgmt,apps_icons,settings,system_controls,metrics,integrations}.rs`
- [ ] **Step 1:** Split `utils.rs` into `src-tauri/src/utils/` submodules with clean re-exports in `mod.rs`.
- [ ] **Step 2:** Split `commands.rs` into `src-tauri/src/commands/` submodules with clean re-exports in `mod.rs` keeping `generate_handler!` intact.
- [ ] **Step 3:** Run `cargo clippy --locked --all-targets` and `cargo test --locked`; commit.

### Task 6: Modularize Rust `services.rs`
**Files:** `src-tauri/src/services/{mod,keyboard_hook,mouse_hook,win_events,appbar,display_monitor,media_audio,brightness,app_scanner}.rs`
- [ ] **Step 1:** Split `services.rs` into `src-tauri/src/services/` submodules with clean re-exports in `mod.rs`.
- [ ] **Step 2:** Run `cargo clippy --locked --all-targets` and `cargo test --locked`; commit.

### Task 7: Modularize Rust `converter.rs`
**Files:** `src-tauri/src/converter/{mod,state,jobs,watches,engines,browser_drop,ole_drop,explorer_menu}.rs`
- [ ] **Step 1:** Split `converter.rs` into `src-tauri/src/converter/` submodules with clean re-exports in `mod.rs`.
- [ ] **Step 2:** Run `cargo clippy --locked --all-targets` and `cargo test --locked`; commit.

### Task 8: Modularize Frontend Notch (`src/App.tsx`)
**Files:** `src/App.tsx`, `src/notch/hooks/*`, `src/notch/components/*`
- [ ] **Step 1:** Extract domain hooks (`useNotchSettings`, `useNotchVisibility`, `useNotchRegion`, `useSystemTelemetry`, `useMediaState`, `useNotchTimer`, `useNotchShelf`, `useNotchToasts`) and components (`NotchStatusBar`, `NotchMediaPanel`, `Visualizer`, `NotchCommandCenter`, `NotchCalendarPanel`, `NotchShelfPanel`, `NotchActivityBubbles`, `NotchIcons`).
- [ ] **Step 2:** Run `bun run build` and `bun test`; commit.

### Task 9: Modularize Frontend Dock (`src/Dock.tsx`) & Overlay (`src/Overlay.tsx`)
**Files:** `src/Dock.tsx`, `src/dock/**`, `src/Overlay.tsx`, `src/overlay/**`
- [ ] **Step 1:** Extract `src/dock/hooks/*` and `src/dock/components/*` (unifying pinned/unpinned JSX into `DockItem.tsx`).
- [ ] **Step 2:** Extract `src/overlay/hooks/*` and `src/overlay/components/*`.
- [ ] **Step 3:** Run `bun run build` and `bun test`; commit.

### Task 10: Modularize Frontend Settings (`useSettings.ts`, `ConverterTab.tsx`, `MouseTab.tsx`) & `ConverterDonut.tsx`
**Files:** `src/settings/useSettings.ts`, `src/settings/store/*`, `src/settings/converter/*`, `src/settings/mouse/*`, `src/components/ConverterDonut.tsx`, `src/components/converter/*`, `src/converter/*`
- [ ] **Step 1:** Split `useSettings.ts` into `useSettingPersistence.ts` + domain hooks.
- [ ] **Step 2:** Split `ConverterDonut.tsx`, `ConverterTab.tsx`, and `MouseTab.tsx` into their respective hooks and subcomponents.
- [ ] **Step 3:** Run `bun run build`, `bun test`, `cargo clippy --locked --all-targets`, and `cargo test --locked`; commit.
