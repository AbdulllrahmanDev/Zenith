use super::jobs::{
    build_cli_command, extract_missing_engine, push_stderr_tail, terminate_child_and_tree,
    terminate_process_tree, wait_for_cancel,
};
use super::state::{
    infer_output_format, load_converter_state, record_conversion_history, update_converter_state,
};
use super::{
    resolve_converter_paths, ConvertRequest, ConvertedFileItem, ConverterPaths,
    ConverterPresetConfig, ConverterState, WatchRule, WatchRuleStatus, WatchStdoutEvent,
    CONVERTER_SHUTTING_DOWN, MAX_STDERR_LINE_BYTES, MAX_STDERR_TAIL_LINES,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::watch;

// ─── Watch Folders Supervisor ────────────────────────────────────────────────

static WATCH_GENERATION_SEQ: AtomicU64 = AtomicU64::new(1);
static WATCH_HISTORY_SEQ: AtomicU64 = AtomicU64::new(1);
static WATCH_RECONCILE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

struct ActiveWatchEntry {
    generation: u64,
    effective_args: Vec<String>,
    pid: Option<u32>,
    cancel_tx: watch::Sender<bool>,
    running: bool,
    converted_count: u64,
    last_error: Option<String>,
}

#[derive(Default)]
struct WatchManagerState {
    ordered_ids: Vec<String>,
    entries: HashMap<String, ActiveWatchEntry>,
}

static WATCH_MANAGER: OnceLock<Mutex<WatchManagerState>> = OnceLock::new();

fn watch_manager() -> &'static Mutex<WatchManagerState> {
    WATCH_MANAGER.get_or_init(|| Mutex::new(WatchManagerState::default()))
}

fn watch_reconcile_lock() -> &'static tokio::sync::Mutex<()> {
    WATCH_RECONCILE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub(crate) fn drain_active_watch_pids_for_shutdown() -> Vec<u32> {
    let mut pids_to_kill = Vec::new();
    if let Ok(mut mgr) = watch_manager().lock() {
        for entry in mgr.entries.values_mut() {
            entry.running = false;
            let _ = entry.cancel_tx.send(true);
            if let Some(pid) = entry.pid.take() {
                pids_to_kill.push(pid);
            }
        }
    }
    pids_to_kill
}

fn normalize_watch_target_token(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches('.');
    if trimmed.eq_ignore_ascii_case("*audio") {
        "same-audio".to_string()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

pub fn build_watch_args(rule: &WatchRule) -> Vec<String> {
    let mut args = Vec::with_capacity(12);
    args.push("watch".to_string());
    args.push(rule.folder.trim().to_string());

    if let Some(preset) = rule
        .preset_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--preset".to_string());
        args.push(preset.to_string());
    } else {
        let target = normalize_watch_target_token(&rule.target_format);
        if !target.is_empty() {
            args.push("--to".to_string());
            args.push(target);
        }
    }

    let out = rule.output_folder.trim();
    if !out.is_empty() {
        args.push("-o".to_string());
        args.push(out.to_string());
    }
    if rule.recursive {
        args.push("-r".to_string());
    }
    if rule.move_originals {
        args.push("--move-originals".to_string());
    }
    if rule.keep_dates {
        args.push("--keep-dates".to_string());
    }
    args.push("--json".to_string());
    args
}

fn append_preset_override_flags(
    args: &mut Vec<String>,
    preset: &ConverterPresetConfig,
    rule_keep_dates: bool,
) {
    if let Some(quality) = preset.quality {
        args.push("-q".to_string());
        args.push(quality.clamp(1, 100).to_string());
    }
    if let Some(pages) = preset
        .pages
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--pages".to_string());
        args.push(pages.to_string());
    }
    if let Some(every) = preset.split_every.filter(|&n| n > 0) {
        args.push("--split-every".to_string());
        args.push(every.to_string());
    } else if let Some(parts) = preset.split_parts.filter(|&n| n >= 2) {
        args.push("--split-parts".to_string());
        args.push(parts.to_string());
    }
    match preset
        .conflict
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("overwrite") => args.push("--overwrite".to_string()),
        Some("skip") => args.push("--skip".to_string()),
        _ => {}
    }
    if preset.zip == Some(true) {
        args.push("--zip".to_string());
    }
    if let Some(fs) = preset
        .iso_filesystem
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--iso-filesystem".to_string());
        args.push(fs.to_string());
    }
    if let Some(label) = preset
        .iso_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--iso-label".to_string());
        args.push(label.to_string());
    }
    if !rule_keep_dates && preset.keep_dates == Some(true) {
        args.push("--keep-dates".to_string());
    }
}

fn build_watch_args_for_spawn(
    rule: &WatchRule,
    presets: &[ConverterPresetConfig],
) -> Vec<String> {
    let Some(pid) = rule
        .preset_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return build_watch_args(rule);
    };

    let preset_cfg = presets.iter().find(|p| p.id == pid);
    let is_custom_preset = pid.starts_with("custom-");

    if !is_custom_preset && preset_cfg.is_none() {
        return build_watch_args(rule);
    }

    let mut args = Vec::with_capacity(16);
    args.push("watch".to_string());
    args.push(rule.folder.trim().to_string());

    if is_custom_preset {
        let target_raw = preset_cfg
            .map(|p| p.target_format.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&rule.target_format);
        let target = normalize_watch_target_token(target_raw);
        if !target.is_empty() && target != "*" {
            args.push("--to".to_string());
            args.push(target);
        } else {
            args.push("--preset".to_string());
            args.push(pid.to_string());
        }
    } else {
        args.push("--preset".to_string());
        args.push(pid.to_string());
    }

    let out = rule.output_folder.trim();
    if !out.is_empty() {
        args.push("-o".to_string());
        args.push(out.to_string());
    }
    if rule.recursive {
        args.push("-r".to_string());
    }
    if rule.move_originals {
        args.push("--move-originals".to_string());
    }
    if rule.keep_dates {
        args.push("--keep-dates".to_string());
    }
    if let Some(cfg) = preset_cfg {
        append_preset_override_flags(&mut args, cfg, rule.keep_dates);
    }
    args.push("--json".to_string());
    args
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawWatchStdoutLine {
    event: String,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    target: Option<String>,
    #[serde(default, alias = "output_folder")]
    output_folder: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    outputs: Vec<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default, alias = "error_key")]
    error_key: Option<String>,
    #[serde(default, alias = "missing_engine")]
    missing_engine: Option<String>,
    #[serde(default, alias = "needs_engines")]
    needs_engines: Vec<String>,
}

pub fn parse_watch_stdout_line(line: &str) -> Option<WatchStdoutEvent> {
    let trimmed = line.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() || !trimmed.starts_with('{') {
        return None;
    }

    let raw: RawWatchStdoutLine = serde_json::from_str(trimmed).ok()?;
    match raw.event.as_str() {
        "started" => Some(WatchStdoutEvent::Started {
            folder: raw.folder.unwrap_or_default(),
            target: raw.target.or(raw.preset).unwrap_or_default(),
            output_folder: raw.output_folder.unwrap_or_default(),
        }),
        "file" => {
            let source = raw.source?;
            let state = raw.state?;
            let missing_engine = extract_missing_engine(
                raw.missing_engine.as_deref(),
                raw.error_key.as_deref(),
                &raw.needs_engines,
            );
            Some(WatchStdoutEvent::FileDone(ConvertedFileItem {
                source,
                state,
                outputs: raw.outputs,
                error: raw.error,
                error_key: raw.error_key,
                missing_engine,
            }))
        }
        "stopped" => Some(WatchStdoutEvent::Stopped),
        _ => None,
    }
}

fn sanitize_watch_rule(mut rule: WatchRule) -> WatchRule {
    rule.id = rule.id.trim().to_string();
    rule.folder = rule.folder.trim().to_string();
    rule.target_format = rule
        .target_format
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    rule.preset_id = rule
        .preset_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    rule.output_folder = rule.output_folder.trim().to_string();
    rule
}

fn build_watch_statuses_unlocked(mgr: &WatchManagerState) -> Vec<WatchRuleStatus> {
    mgr.ordered_ids
        .iter()
        .filter_map(|id| {
            mgr.entries.get(id).map(|entry| WatchRuleStatus {
                id: id.clone(),
                running: entry.running,
                converted_count: entry.converted_count,
                last_error: entry.last_error.clone(),
            })
        })
        .collect()
}

fn snapshot_watch_statuses() -> Vec<WatchRuleStatus> {
    let Ok(mgr) = watch_manager().lock() else {
        return Vec::new();
    };
    build_watch_statuses_unlocked(&mgr)
}

fn emit_watch_statuses(app: &AppHandle) {
    let statuses = snapshot_watch_statuses();
    let _ = app.emit("converter-watch-status", &statuses);
}

fn update_watch_entry_if_current<F>(rule_id: &str, gen: u64, update: F) -> bool
where
    F: FnOnce(&mut ActiveWatchEntry),
{
    let Ok(mut mgr) = watch_manager().lock() else {
        return false;
    };
    let Some(entry) = mgr.entries.get_mut(rule_id) else {
        return false;
    };
    if entry.generation != gen {
        return false;
    }
    update(entry);
    true
}

fn attach_watch_pid(rule_id: &str, gen: u64, pid: Option<u32>) -> bool {
    let Ok(mut mgr) = watch_manager().lock() else {
        return false;
    };
    if CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire) {
        return false;
    }
    let Some(entry) = mgr.entries.get_mut(rule_id) else {
        return false;
    };
    if entry.generation != gen || *entry.cancel_tx.borrow() {
        return false;
    }
    entry.pid = pid;
    entry.running = true;
    entry.last_error = None;
    true
}

fn spawn_watch_worker(
    app: AppHandle,
    paths: ConverterPaths,
    rule: WatchRule,
    mut child: tokio::process::Child,
    pid: Option<u32>,
    gen: u64,
    mut cancel_rx: watch::Receiver<bool>,
) {
    tauri::async_runtime::spawn(async move {
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let rule_id = rule.id.clone();

        let app_for_stdout = app.clone();
        let paths_for_stdout = paths.clone();
        let rule_for_stdout = rule.clone();
        let rule_id_stdout = rule_id.clone();
        let read_stdout = async move {
            if let Some(out) = stdout {
                let mut reader = BufReader::new(out);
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
                            let Some(ev) = parse_watch_stdout_line(&line) else {
                                continue;
                            };
                            match ev {
                                WatchStdoutEvent::Started { .. } => {
                                    if update_watch_entry_if_current(&rule_id_stdout, gen, |e| {
                                        e.running = true;
                                        e.last_error = None;
                                    }) {
                                        emit_watch_statuses(&app_for_stdout);
                                    }
                                }
                                WatchStdoutEvent::FileDone(item) => {
                                    let is_done = item.state.eq_ignore_ascii_case("done");
                                    let is_failed = item.state.eq_ignore_ascii_case("failed");
                                    let item_err = item.error.clone().or_else(|| {
                                        item.missing_engine
                                            .as_ref()
                                            .map(|eng| format!("Missing optional pack: {eng}"))
                                    });
                                    let changed = update_watch_entry_if_current(
                                        &rule_id_stdout,
                                        gen,
                                        |e| {
                                            if is_done {
                                                e.converted_count =
                                                    e.converted_count.saturating_add(1);
                                                e.last_error = None;
                                            } else if is_failed {
                                                e.last_error = item_err.clone();
                                            }
                                        },
                                    );
                                    if changed {
                                        emit_watch_statuses(&app_for_stdout);
                                    }
                                    let seq = WATCH_HISTORY_SEQ.fetch_add(1, Ordering::Relaxed);
                                    let synthetic_req = ConvertRequest {
                                        job_id: format!("watch-{}-{seq}", rule_for_stdout.id),
                                        inputs: vec![item.source.clone()],
                                        to: rule_for_stdout.target_format.clone(),
                                        preset: rule_for_stdout.preset_id.clone(),
                                        output_dir: (!rule_for_stdout
                                            .output_folder
                                            .trim()
                                            .is_empty())
                                        .then(|| rule_for_stdout.output_folder.clone()),
                                        quality: None,
                                        pages: None,
                                        split_every: None,
                                        split_parts: None,
                                        conflict: None,
                                        overwrite: None,
                                        keep_dates: Some(rule_for_stdout.keep_dates),
                                        zip: None,
                                        iso_filesystem: None,
                                        iso_label: None,
                                        crop: None,
                                    };
                                    let finished_event = if is_done || is_failed {
                                        let target_fmt = infer_output_format(
                                            item.outputs.first().map(String::as_str).unwrap_or(""),
                                            &synthetic_req,
                                        );
                                        let target_label = if target_fmt == "*" {
                                            rule_for_stdout
                                                .preset_id
                                                .clone()
                                                .unwrap_or_else(|| "*".to_string())
                                        } else {
                                            target_fmt.to_ascii_uppercase()
                                        };
                                        Some(serde_json::json!({
                                            "jobId": synthetic_req.job_id,
                                            "status": if is_done { "completed" } else { "failed" },
                                            "targetFormat": target_fmt,
                                            "targetLabel": target_label,
                                            "inputs": [item.source.clone()],
                                            "outputs": if is_done { item.outputs.clone() } else { Vec::<String>::new() },
                                            "error": if is_failed { item_err.clone() } else { None },
                                        }))
                                    } else {
                                        None
                                    };
                                    record_conversion_history(
                                        &app_for_stdout,
                                        &paths_for_stdout,
                                        &synthetic_req,
                                        &[item],
                                    )
                                    .await;
                                    if let Some(payload) = finished_event {
                                        let _ = app_for_stdout.emit("converter-job-finished", payload);
                                    }
                                }
                                WatchStdoutEvent::Stopped => {
                                    if update_watch_entry_if_current(&rule_id_stdout, gen, |e| {
                                        e.running = false;
                                    }) {
                                        emit_watch_statuses(&app_for_stdout);
                                    }
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
        };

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
                            push_stderr_tail(&mut tail, &line);
                        }
                        Err(_) => break,
                    }
                }
            }
            tail.into_iter().collect::<Vec<_>>().join(" | ")
        };

        let io_result = {
            let io_fut = std::pin::pin!(futures_util::future::join(read_stdout, read_stderr));
            let cancel_fut = std::pin::pin!(wait_for_cancel(&mut cancel_rx));
            match futures_util::future::select(io_fut, cancel_fut).await {
                futures_util::future::Either::Left((res, _)) => Some(res),
                futures_util::future::Either::Right((_, _)) => None,
            }
        };

        let Some((_, stderr_tail)) = io_result else {
            terminate_child_and_tree(&mut child, pid).await;
            return;
        };

        let wait_result = {
            let wait_fut = std::pin::pin!(child.wait());
            let cancel_fut = std::pin::pin!(wait_for_cancel(&mut cancel_rx));
            match futures_util::future::select(wait_fut, cancel_fut).await {
                futures_util::future::Either::Left((res, _)) => Some(res),
                futures_util::future::Either::Right((_, _)) => None,
            }
        };

        let Some(status_res) = wait_result else {
            terminate_child_and_tree(&mut child, pid).await;
            return;
        };

        if *cancel_rx.borrow() || CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire) {
            return;
        }

        let err_msg = match status_res {
            Ok(status) if status.success() => None,
            Ok(status) => Some(if !stderr_tail.trim().is_empty() {
                stderr_tail
            } else if let Some(code) = status.code() {
                format!("Watch process exited with code {code}")
            } else {
                "Watch process terminated unexpectedly".to_string()
            }),
            Err(e) => Some(format!("Watch wait failed: {e}")),
        };

        if update_watch_entry_if_current(&rule_id, gen, |e| {
            e.running = false;
            e.pid = None;
            if err_msg.is_some() {
                e.last_error = err_msg.clone();
            }
        }) {
            emit_watch_statuses(&app);
        }
    });
}

pub(crate) async fn reconcile_watches(
    app: AppHandle,
    paths: ConverterPaths,
    state: ConverterState,
) -> Vec<WatchRuleStatus> {
    let _reconcile_guard = watch_reconcile_lock().lock().await;
    let shutting_down = CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire);
    let core_installed = paths.cli_exe.is_file();

    struct PendingSpawn {
        rule: WatchRule,
        args: Vec<String>,
        gen: u64,
        cancel_tx: watch::Sender<bool>,
        cancel_rx: watch::Receiver<bool>,
    }

    let mut pids_to_kill: Vec<u32> = Vec::new();
    let mut pending_spawns: Vec<PendingSpawn> = Vec::new();

    {
        let Ok(mut mgr) = watch_manager().lock() else {
            return Vec::new();
        };

        let next_rules_by_id: HashMap<String, (WatchRule, Vec<String>)> = state
            .watch_rules
            .iter()
            .map(|r| {
                let args = build_watch_args_for_spawn(r, &state.presets);
                (r.id.clone(), (r.clone(), args))
            })
            .collect();

        // Cancel & remove rules that disappeared, became disabled, lost core/folder, or changed config.
        let existing_ids: Vec<String> = mgr.entries.keys().cloned().collect();
        for id in existing_ids {
            let keep = next_rules_by_id
                .get(&id)
                .is_some_and(|(next_rule, next_args)| {
                    let entry = &mgr.entries[&id];
                    !shutting_down
                        && next_rule.enabled
                        && core_installed
                        && Path::new(next_rule.folder.trim()).is_dir()
                        && entry.running
                        && entry.pid.is_some()
                        && entry.effective_args == *next_args
                });

            if !keep {
                if let Some(mut old) = mgr.entries.remove(&id) {
                    let _ = old.cancel_tx.send(true);
                    if let Some(pid) = old.pid.take() {
                        pids_to_kill.push(pid);
                    }
                }
            }
        }

        mgr.ordered_ids = state.watch_rules.iter().map(|r| r.id.clone()).collect();

        for rule in &state.watch_rules {
            if mgr.entries.contains_key(&rule.id) {
                continue;
            }
            let effective_args = next_rules_by_id
                .get(&rule.id)
                .map(|(_, a)| a.clone())
                .unwrap_or_else(|| build_watch_args(rule));
            let (cancel_tx, cancel_rx) = watch::channel(false);

            if shutting_down || !rule.enabled {
                mgr.entries.insert(
                    rule.id.clone(),
                    ActiveWatchEntry {
                        generation: 0,
                        effective_args,
                        pid: None,
                        cancel_tx,
                        running: false,
                        converted_count: 0,
                        last_error: None,
                    },
                );
                continue;
            }

            if !core_installed {
                mgr.entries.insert(
                    rule.id.clone(),
                    ActiveWatchEntry {
                        generation: 0,
                        effective_args,
                        pid: None,
                        cancel_tx,
                        running: false,
                        converted_count: 0,
                        last_error: Some(
                            "Core converter runtime is not installed yet.".to_string(),
                        ),
                    },
                );
                continue;
            }

            if !Path::new(rule.folder.trim()).is_dir() {
                mgr.entries.insert(
                    rule.id.clone(),
                    ActiveWatchEntry {
                        generation: 0,
                        effective_args,
                        pid: None,
                        cancel_tx,
                        running: false,
                        converted_count: 0,
                        last_error: Some(format!(
                            "Watch folder does not exist: {}",
                            rule.folder.trim()
                        )),
                    },
                );
                continue;
            }

            let gen = WATCH_GENERATION_SEQ.fetch_add(1, Ordering::SeqCst);
            mgr.entries.insert(
                rule.id.clone(),
                ActiveWatchEntry {
                    generation: gen,
                    effective_args: effective_args.clone(),
                    pid: None,
                    cancel_tx: cancel_tx.clone(),
                    running: false,
                    converted_count: 0,
                    last_error: None,
                },
            );
            pending_spawns.push(PendingSpawn {
                rule: rule.clone(),
                args: effective_args,
                gen,
                cancel_tx,
                cancel_rx,
            });
        }
    }

    for pid in pids_to_kill {
        terminate_process_tree(pid);
    }

    for item in pending_spawns {
        if CONVERTER_SHUTTING_DOWN.load(Ordering::Acquire) {
            let _ = item.cancel_tx.send(true);
            continue;
        }
        let std_cmd = build_cli_command(&paths.cli_exe, &item.args, &paths);
        let mut cmd = tokio::process::Command::from(std_cmd);
        cmd.kill_on_drop(true);

        match cmd.spawn() {
            Ok(mut child) => {
                let pid = child.id();
                if !attach_watch_pid(&item.rule.id, item.gen, pid) {
                    terminate_child_and_tree(&mut child, pid).await;
                    continue;
                }
                spawn_watch_worker(
                    app.clone(),
                    paths.clone(),
                    item.rule,
                    child,
                    pid,
                    item.gen,
                    item.cancel_rx,
                );
            }
            Err(e) => {
                let _ = update_watch_entry_if_current(&item.rule.id, item.gen, |entry| {
                    entry.running = false;
                    entry.pid = None;
                    entry.last_error = Some(format!("Failed to start watch process: {e}"));
                });
            }
        }
    }

    snapshot_watch_statuses()
}

pub fn start_enabled_watches(app: &AppHandle) {
    let Ok(paths) = resolve_converter_paths(app) else {
        return;
    };
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = tokio::task::spawn_blocking({
            let p = paths.clone();
            move || load_converter_state(&p)
        })
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();

        if state.watch_rules.is_empty() {
            return;
        }
        let statuses = reconcile_watches(app_clone.clone(), paths, state).await;
        let _ = app_clone.emit("converter-watch-status", &statuses);
    });
}

#[tauri::command]
pub async fn converter_save_watch_rules(
    app: AppHandle,
    rules: Vec<WatchRule>,
) -> Result<Vec<WatchRuleStatus>, String> {
    let paths = resolve_converter_paths(&app)?;
    let mut seen_ids = HashSet::new();
    let sanitized: Vec<WatchRule> = rules
        .into_iter()
        .map(sanitize_watch_rule)
        .filter(|r| {
            !r.id.is_empty()
                && !r.folder.is_empty()
                && (!r.target_format.is_empty() || r.preset_id.is_some())
                && seen_ids.insert(r.id.clone())
        })
        .collect();

    let paths_clone = paths.clone();
    let updated = tokio::task::spawn_blocking(move || {
        update_converter_state(&paths_clone, |state| {
            state.watch_rules = sanitized;
        })
    })
    .await
    .map_err(|e| format!("Failed to save watch rules: {e}"))??;

    let _ = app.emit("converter-state-changed", &updated);
    let statuses = reconcile_watches(app.clone(), paths, updated).await;
    let _ = app.emit("converter-watch-status", &statuses);
    Ok(statuses)
}

#[tauri::command]
pub async fn converter_get_watch_statuses() -> Result<Vec<WatchRuleStatus>, String> {
    Ok(snapshot_watch_statuses())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_watch_args_covers_flags_and_custom_output() {
        let rule = WatchRule {
            id: "w1".to_string(),
            folder: r"D:\Inbox".to_string(),
            target_format: "pdf".to_string(),
            preset_id: None,
            output_folder: r"D:\Out".to_string(),
            recursive: true,
            move_originals: true,
            keep_dates: true,
            enabled: true,
        };
        assert_eq!(
            build_watch_args(&rule),
            vec![
                "watch",
                r"D:\Inbox",
                "--to",
                "pdf",
                "-o",
                r"D:\Out",
                "-r",
                "--move-originals",
                "--keep-dates",
                "--json",
            ]
        );

        let preset_rule = WatchRule {
            id: "w2".to_string(),
            folder: r"D:\Photos".to_string(),
            target_format: "*".to_string(),
            preset_id: Some("compress-image".to_string()),
            output_folder: String::new(),
            recursive: false,
            move_originals: false,
            keep_dates: false,
            enabled: true,
        };
        assert_eq!(
            build_watch_args(&preset_rule),
            vec![
                "watch",
                r"D:\Photos",
                "--preset",
                "compress-image",
                "--json",
            ]
        );
    }

    #[test]
    fn parse_watch_stdout_line_parses_started_file_stopped() {
        assert_eq!(
            parse_watch_stdout_line(
                r#"{"event":"started","folder":"D:\\Inbox","preset":"PDF","target":"pdf","outputFolder":"D:\\Out"}"#
            ),
            Some(WatchStdoutEvent::Started {
                folder: r"D:\Inbox".to_string(),
                target: "pdf".to_string(),
                output_folder: r"D:\Out".to_string(),
            })
        );
        assert_eq!(
            parse_watch_stdout_line(
                r#"{"event":"file","source":"a.png","outputs":["a.pdf"],"state":"Done"}"#
            ),
            Some(WatchStdoutEvent::FileDone(ConvertedFileItem {
                source: "a.png".to_string(),
                state: "Done".to_string(),
                outputs: vec!["a.pdf".to_string()],
                error: None,
                error_key: None,
                missing_engine: None,
            }))
        );
        assert_eq!(
            parse_watch_stdout_line(r#"{"event":"stopped"}"#),
            Some(WatchStdoutEvent::Stopped)
        );
        assert_eq!(parse_watch_stdout_line("Watching D:\\Inbox..."), None);
        assert_eq!(parse_watch_stdout_line("   "), None);
        assert_eq!(parse_watch_stdout_line("{not-json"), None);
    }

    #[test]
    fn build_watch_args_for_spawn_resolves_custom_preset_and_overrides() {
        let custom_preset = ConverterPresetConfig {
            id: "custom-1700000".to_string(),
            name: "WebP 75".to_string(),
            target_format: ".WEBP".to_string(),
            quality: Some(75),
            pages: Some("1-3".to_string()),
            split_every: None,
            split_parts: None,
            conflict: Some("overwrite".to_string()),
            keep_dates: Some(true),
            zip: Some(true),
            iso_filesystem: None,
            iso_label: None,
        };
        let rule = WatchRule {
            id: "w-custom".to_string(),
            folder: r"D:\Drop".to_string(),
            target_format: "webp".to_string(),
            preset_id: Some("custom-1700000".to_string()),
            output_folder: r"D:\DropOut".to_string(),
            recursive: true,
            move_originals: false,
            keep_dates: false,
            enabled: true,
        };
        assert_eq!(
            build_watch_args_for_spawn(&rule, &[custom_preset]),
            vec![
                "watch",
                r"D:\Drop",
                "--to",
                "webp",
                "-o",
                r"D:\DropOut",
                "-r",
                "-q",
                "75",
                "--pages",
                "1-3",
                "--overwrite",
                "--zip",
                "--keep-dates",
                "--json",
            ]
        );
    }

    #[test]
    fn parse_watch_stdout_line_handles_missing_engine_and_bom() {
        let line = "\u{feff}{\"event\":\"file\",\"source\":\"clip.mp4\",\"outputs\":[],\"state\":\"Failed\",\"error\":\"No route\",\"errorKey\":\"error.no_route\",\"needsEngines\":[\"ffmpeg\"]}";
        assert_eq!(
            parse_watch_stdout_line(line),
            Some(WatchStdoutEvent::FileDone(ConvertedFileItem {
                source: "clip.mp4".to_string(),
                state: "Failed".to_string(),
                outputs: Vec::new(),
                error: Some("No route".to_string()),
                error_key: Some("error.no_route".to_string()),
                missing_engine: Some("ffmpeg".to_string()),
            }))
        );
    }
}
