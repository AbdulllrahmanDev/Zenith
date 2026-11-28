# Zenith Architecture & Code Cleanliness Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Improve Zenith's stability, maintainability, and performance by eliminating panic-prone locks/unwraps and event listener leaks, unifying frontend settings via React 19 `useSyncExternalStore`, and modularizing oversized files without breaking existing behavior.

**Architecture:** Domain-based module decomposition in Rust (matching `src-tauri/src/translator/`), RAII Win32 helpers (`ComGuard`, `lock_recover`) in `utils.rs`, and a key-scoped external store in TypeScript to eliminate whole-tree settings re-renders.

**Tech Stack:** Tauri v2 (`2.11`), Rust (Windows `0.61`), React 19 (`19.3`), TypeScript (`5.9`), Bun (`1.4`).

## Global Constraints
- Package manager is Bun (`bun install --frozen-lockfile` in CI; never create root `package-lock.json`).
- Verification gates after every task: `bun run build`, `cargo clippy --locked --all-targets`, and `cargo test --locked` (0 errors, 0 warnings).
- Preserve all `#[tauri::command]` names, `zenith-*` settings keys, taskbar restoration paths, and in-progress voice feature files (`voice.rs`, `VoiceNotchBar.tsx`).

## Review Focus
1. Poisoned `Mutex` recovery (`lock_recover`) in `voice.rs` and `services.rs` without panicking.
2. `ComGuard` never calls `CoUninitialize` when `CoInitializeEx` fails with `RPC_E_CHANGED_MODE`.
3. Tauri `listen()` cleanup cancels cleanly even if a React component unmounts before the `listen` Promise resolves.
4. `useSyncExternalStore` `getSnapshot()` returns stable primitives/references (`Object.is`) to avoid infinite re-renders.
5. All Tauri event names and `generate_handler!` commands remain identical across module splits.

---

### Task 1: Rust Panic & COM Safety (`ComGuard`, `CREATE_NO_WINDOW`, Poison-Safe Locks)
- **Files:** `src-tauri/src/utils.rs`, `src-tauri/src/battery.rs`, `src-tauri/src/voice.rs`, `src-tauri/src/services.rs`, `src-tauri/src/converter.rs`, `src-tauri/src/translator/local_runtime.rs`, `src-tauri/src/commands.rs`
- [x] Move `ComGuard` and its tests to `utils.rs`; add `CREATE_NO_WINDOW` and `lock_recover` (+ poison-recovery unit test).
- [x] Deduplicate `CREATE_NO_WINDOW` in `converter.rs`, `voice.rs`, `translator/local_runtime.rs`.
- [x] Replace all production `.lock().unwrap()` in `voice.rs` (7) and `services.rs` (6), plus `hwnd().unwrap()` and `file_stem().unwrap()` in `services.rs`.
- [x] Reuse `ComGuard::new_mta()` in `battery.rs` and `commands.rs::get_volume_state`.
- [x] Verify: `cargo clippy --locked --all-targets` and `cargo test --locked`.

---

### Task 2: Frontend Tauri v2 Event Listener Hygiene & Strict Typing
- **Files:** `src/hooks/useTauriEvent.ts`, `src/App.tsx`, `src/hooks/useSettingsSync.ts`, `src/hooks/useWeather.ts`, `src/Overlay.tsx`
- [x] Create `src/hooks/useTauriEvent.ts` with `handlerRef` and `cancelled` Promise-cleanup guard.
- [x] Fix leaked `voice-state` and `voice-level` listeners in `src/App.tsx`.
- [x] Replace `any` with `unknown` and explicit interfaces in `useSettingsSync.ts`, `useWeather.ts`, `Overlay.tsx`, and `App.tsx`.
- [x] Verify: `bun run build`.

---

### Task 3: Unified Settings Store via React 19 `useSyncExternalStore`
- **Files:** `src/settings/settingsStore.ts`, `src/settings/settingsStore.test.ts`, `src/settings/useSettings.ts`
- [x] Build `settingsStore.ts` with a single `settings-changed` + `settings-external-changed` subscription and per-key listener sets.
- [x] Migrate first batch of 9 keys (`OverlaysTab`, `GeneralTab`, `AppearanceTab` toggles/threshold) and add unit tests (`settingsStore.test.ts`).
- [ ] Migrate remaining tabs (`Dock`, `Notch`, `Ai`, `Mouse`, `Converter`) in follow-up batches.
- [x] Verify: `bun test src/settings/settingsStore.test.ts` and `bun run build`.

---

### Task 4: Modularize `converter.rs` into `src-tauri/src/converter/`
- **Files:** `src-tauri/src/converter/{mod.rs, types.rs, cli.rs, state.rs, watch.rs, engines.rs, overlay.rs, drop_target.rs, tests.rs}`
- [x] Split DTOs, CLI runner, atomic state, watch folders, GitHub engine downloader, overlay guard, COM `IDropTarget`, and unit tests into submodules with re-exports in `converter/mod.rs`.
- [x] Verify: `cargo clippy --locked --all-targets && cargo test --locked`.

---

### Task 5: Decompose `App.tsx` and `commands.rs` by Domain
- **Files:** `src/hooks/useVoiceNotch.ts`, `src-tauri/src/commands/{mod.rs, window.rs, apps.rs, overlay.rs, audio.rs, system.rs, integrations.rs}`
- [x] Extract voice notch hook (`useVoiceNotch.ts`) from `App.tsx`.
- [x] Split `commands.rs` into domain submodules with re-exports in `commands/mod.rs`.
- [x] Verify: `bun run build && cargo clippy --locked --all-targets && cargo test --locked`.
