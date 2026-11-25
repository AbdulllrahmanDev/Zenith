import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
	buildConvertRequestFromOption,
	buildCustomMatcherInputs,
	DEFAULT_PRESET_CATALOG,
	DEFAULT_TOOLBAR_PROFILES,
	matchFormatsForPaths,
	normalizeConverterPathKey
} from "../../converter/formats";
import type {
	ConverterPresetConfig,
	ConverterRuntimeStatus,
	ConverterState,
	ConvertJobResult,
	CoreInstallProgressEvent,
	EngineInstallProgressEvent,
	EnginePackInfo,
	TargetOption,
	ToolbarProfileState,
	WatchRule,
	WatchRuleStatus
} from "../../converter/types";
import { useI18n } from "../../i18n";
import {
	arraysEqual,
	buildDraftForPresetId,
	cleanErrorMessage,
	createEmptyWatchDraft,
	EMPTY_CONVERTER_STATE,
	isWatchSupportedPresetId,
	type ConverterOutputMode,
	type ConverterProgressPayload,
	type ConverterSubTab,
	type DropJobState,
	type PendingDropInstall
} from "./converterHelpers";

export interface UseConverterTabStateParams {
	converterOutputMode: ConverterOutputMode;
	converterOutputFolder: string;
	handleConverterOutputFolderChange: (v: string) => void;
	converterExplorerMenu: boolean;
}

export function useConverterTabState({
	converterOutputMode,
	converterOutputFolder,
	handleConverterOutputFolderChange,
	converterExplorerMenu
}: UseConverterTabStateParams) {
	const { t, dir } = useI18n();
	const c = t.converter;
	const [subTab, setSubTab] = useState<ConverterSubTab>("general");

	const [runtimeStatus, setRuntimeStatus] = useState<ConverterRuntimeStatus | null>(null);
	const [statusChecking, setStatusChecking] = useState(true);
	const [statusError, setStatusError] = useState<string | null>(null);
	const [coreProgress, setCoreProgress] = useState<CoreInstallProgressEvent | null>(null);
	const [coreActionRunning, setCoreActionRunning] = useState(false);
	const [coreError, setCoreError] = useState<string | null>(null);

	const [engines, setEngines] = useState<EnginePackInfo[]>([]);
	const [enginesLoading, setEnginesLoading] = useState(true);
	const [enginesError, setEnginesError] = useState<string | null>(null);
	const [activeEngineOp, setActiveEngineOp] = useState<Record<string, "installing" | "removing">>({});
	const [engineProgress, setEngineProgress] = useState<Record<string, EngineInstallProgressEvent>>({});
	const [packErrors, setPackErrors] = useState<Record<string, string>>({});

	const [converterState, setConverterState] = useState<ConverterState>(EMPTY_CONVERTER_STATE);
	const [stateError, setStateError] = useState<string | null>(null);
	const [profileSaveStatus, setProfileSaveStatus] = useState<"idle" | "saving" | "saved">("idle");
	const saveStatusTimerRef = useRef<number | null>(null);

	const [selectedProfileId, setSelectedProfileId] = useState<string>(
		DEFAULT_TOOLBAR_PROFILES[0]?.id ?? "images"
	);
	const [addSliceSelection, setAddSliceSelection] = useState<{ primary: string; secondary: string }>({
		primary: "",
		secondary: ""
	});

	const [selectedPresetId, setSelectedPresetId] = useState<string>("to-jpg");
	const [isCreatingPreset, setIsCreatingPreset] = useState(false);
	const [presetDraft, setPresetDraft] = useState<ConverterPresetConfig>(() =>
		buildDraftForPresetId("to-jpg", [])
	);
	const [presetSplitMode, setPresetSplitMode] = useState<"none" | "every" | "parts">("none");
	const [presetSplitInput, setPresetSplitInput] = useState<string>("5");
	const [presetError, setPresetError] = useState<string | null>(null);
	const [presetSavedFlash, setPresetSavedFlash] = useState(false);
	const presetSavedTimerRef = useRef<number | null>(null);
	const initialStateLoadedRef = useRef(false);
	const selectedPresetIdRef = useRef(selectedPresetId);
	selectedPresetIdRef.current = selectedPresetId;

	const [queuedFiles, setQueuedFiles] = useState<string[]>([]);
	const [isDropOver, setIsDropOver] = useState(false);
	const [dropJob, setDropJob] = useState<DropJobState | null>(null);
	const [pendingDropInstall, setPendingDropInstall] = useState<PendingDropInstall | null>(null);
	const [historyError, setHistoryError] = useState<string | null>(null);
	const [clearingHistory, setClearingHistory] = useState(false);

	const [explorerMenuBusy, setExplorerMenuBusy] = useState(false);
	const [explorerMenuError, setExplorerMenuError] = useState<string | null>(null);

	const [watchStatuses, setWatchStatuses] = useState<Record<string, WatchRuleStatus>>({});
	const [watchSaving, setWatchSaving] = useState(false);
	const [watchError, setWatchError] = useState<string | null>(null);
	const [watchEditorOpen, setWatchEditorOpen] = useState(false);
	const [watchEditingId, setWatchEditingId] = useState<string | null>(null);
	const [watchDraft, setWatchDraft] = useState<WatchRule>(createEmptyWatchDraft);
	const [watchTargetMode, setWatchTargetMode] = useState<"preset" | "custom">("preset");
	const [watchCustomFormat, setWatchCustomFormat] = useState<string>("");

	const dropJobSeqRef = useRef(0);
	const activeDropJobIdRef = useRef<string | null>(null);
	const dropFileProgressRef = useRef<Map<string, number>>(new Map());

	const refreshStatusAndPacks = useCallback(async () => {
		setStatusChecking(true);
		setStatusError(null);
		setEnginesLoading(true);
		setEnginesError(null);
		const [statusRes, enginesRes] = await Promise.allSettled([
			invoke<ConverterRuntimeStatus>("converter_status"),
			invoke<EnginePackInfo[]>("converter_list_engines")
		]);

		if (statusRes.status === "fulfilled") {
			setRuntimeStatus(statusRes.value);
		} else {
			setStatusError(cleanErrorMessage(statusRes.reason));
		}
		if (enginesRes.status === "fulfilled") {
			setEngines(enginesRes.value);
		} else {
			setEnginesError(cleanErrorMessage(enginesRes.reason));
		}
		setStatusChecking(false);
		setEnginesLoading(false);
	}, []);

	const syncSplitStateFromDraft = useCallback((draft: ConverterPresetConfig) => {
		if (draft.split_every && draft.split_every > 0) {
			setPresetSplitMode("every");
			setPresetSplitInput(String(draft.split_every));
		} else if (draft.split_parts && draft.split_parts >= 2) {
			setPresetSplitMode("parts");
			setPresetSplitInput(String(draft.split_parts));
		} else {
			setPresetSplitMode("none");
			setPresetSplitInput("5");
		}
	}, []);

	const loadState = useCallback(async () => {
		try {
			const st = await invoke<ConverterState>("converter_get_state");
			setConverterState(st);
			setStateError(null);
			if (!initialStateLoadedRef.current) {
				initialStateLoadedRef.current = true;
				const initialDraft = buildDraftForPresetId(selectedPresetIdRef.current, st.presets);
				setPresetDraft(initialDraft);
				syncSplitStateFromDraft(initialDraft);
			}
		} catch (e) {
			setStateError(cleanErrorMessage(e));
		}
	}, [syncSplitStateFromDraft]);

	useEffect(() => {
		let cancelled = false;
		let unlistenCore: (() => void) | undefined;
		let unlistenEngine: (() => void) | undefined;
		let unlistenState: (() => void) | undefined;
		let unlistenWatch: (() => void) | undefined;

		void refreshStatusAndPacks();
		void loadState();
		invoke<WatchRuleStatus[]>("converter_get_watch_statuses")
			.then((list) => {
				if (cancelled) return;
				const next: Record<string, WatchRuleStatus> = {};
				for (const item of list) next[item.id] = item;
				setWatchStatuses(next);
			})
			.catch(() => {});

		listen<CoreInstallProgressEvent>("converter-core-progress", (ev) => {
			if (cancelled) return;
			setCoreProgress(ev.payload);
			if (ev.payload.stage === "error") {
				setCoreError(cleanErrorMessage(ev.payload.message));
			}
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlistenCore = fn;
			})
			.catch(() => {});

		listen<EngineInstallProgressEvent>("converter-engine-progress", (ev) => {
			if (cancelled) return;
			setEngineProgress((prev) => ({
				...prev,
				[ev.payload.id]: ev.payload
			}));
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlistenEngine = fn;
			})
			.catch(() => {});

		listen<ConverterState>("converter-state-changed", (ev) => {
			if (cancelled) return;
			setConverterState(ev.payload);
			setStateError(null);
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlistenState = fn;
			})
			.catch(() => {});

		listen<WatchRuleStatus[]>("converter-watch-status", (ev) => {
			if (cancelled) return;
			const next: Record<string, WatchRuleStatus> = {};
			for (const item of ev.payload) {
				next[item.id] = item;
			}
			setWatchStatuses(next);
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlistenWatch = fn;
			})
			.catch(() => {});

		return () => {
			cancelled = true;
			if (saveStatusTimerRef.current !== null) {
				window.clearTimeout(saveStatusTimerRef.current);
			}
			if (presetSavedTimerRef.current !== null) {
				window.clearTimeout(presetSavedTimerRef.current);
			}
			unlistenCore?.();
			unlistenEngine?.();
			unlistenState?.();
			unlistenWatch?.();
		};
	}, [loadState, refreshStatusAndPacks]);

	useEffect(() => {
		if (subTab !== "history") {
			setIsDropOver(false);
			return;
		}
		let cancelled = false;
		let unlistenDrop: (() => void) | undefined;

		getCurrentWebview()
			.onDragDropEvent((ev) => {
				if (cancelled) return;
				if (ev.payload.type === "enter" || ev.payload.type === "over") {
					setIsDropOver(true);
				} else if (ev.payload.type === "leave") {
					setIsDropOver(false);
				} else if (ev.payload.type === "drop") {
					setIsDropOver(false);
					const dropped = ev.payload.paths ?? [];
					if (dropped.length > 0) {
						setQueuedFiles((prev) => {
							const merged = [...prev];
							for (const p of dropped) {
								if (p && !merged.includes(p)) {
									merged.push(p);
								}
							}
							return merged;
						});
						setPendingDropInstall(null);
					}
				}
			})
			.then((fn) => {
				if (cancelled) fn();
				else unlistenDrop = fn;
			})
			.catch(() => {});

		return () => {
			cancelled = true;
			unlistenDrop?.();
		};
	}, [subTab]);

	useEffect(() => {
		if (!dropJob || dropJob.status !== "converting") return;
		let cancelled = false;
		let unlistenProg: (() => void) | undefined;

		listen<ConverterProgressPayload>("converter-progress", (ev) => {
			if (cancelled) return;
			const p = ev.payload;
			if (!activeDropJobIdRef.current || p.job_id !== activeDropJobIdRef.current) return;

			const sourceKey = normalizeConverterPathKey(p.source);
			if (p.kind === "progress" && typeof p.fraction === "number") {
				dropFileProgressRef.current.set(sourceKey, Math.max(0, Math.min(1, p.fraction)));
			} else if (p.kind === "file") {
				dropFileProgressRef.current.set(sourceKey, 1);
			}

			const vals = Array.from(dropFileProgressRef.current.values());
			const avg =
				vals.length > 0
					? vals.reduce((acc, v) => acc + v, 0) / vals.length
					: Math.max(0, Math.min(1, p.fraction ?? 0));

			setDropJob((prev) =>
				prev && prev.jobId === p.job_id && prev.status === "converting"
					? { ...prev, fraction: avg }
					: prev
			);
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlistenProg = fn;
			})
			.catch(() => {});

		return () => {
			cancelled = true;
			unlistenProg?.();
		};
	}, [dropJob?.jobId, dropJob?.status]);

	const customMatcherInputs = useMemo(
		() => buildCustomMatcherInputs(converterState),
		[converterState]
	);

	const mergedProfiles = useMemo<ToolbarProfileState[]>(() => {
		return DEFAULT_TOOLBAR_PROFILES.map((def) => {
			const saved = converterState.profiles.find(
				(sp) => sp.id === def.id || sp.category === def.category
			);
			if (saved) {
				return {
					id: def.id,
					category: def.category,
					label: saved.label || def.label,
					primary_ids: [...saved.primary_ids],
					secondary_ids: [...saved.secondary_ids]
				};
			}
			return {
				id: def.id,
				category: def.category,
				label: def.label,
				primary_ids: [...def.primaryIds],
				secondary_ids: [...def.secondaryIds]
			};
		});
	}, [converterState.profiles]);

	const customizedProfileIds = useMemo(() => {
		const set = new Set<string>();
		for (const def of DEFAULT_TOOLBAR_PROFILES) {
			const saved = converterState.profiles.find(
				(sp) => sp.id === def.id || sp.category === def.category
			);
			if (
				saved &&
				(!arraysEqual(saved.primary_ids, def.primaryIds) ||
					!arraysEqual(saved.secondary_ids, def.secondaryIds))
			) {
				set.add(def.id);
			}
		}
		return set;
	}, [converterState.profiles]);

	const activeProfile = useMemo(
		() => mergedProfiles.find((p) => p.id === selectedProfileId) ?? mergedProfiles[0],
		[mergedProfiles, selectedProfileId]
	);

	useEffect(() => {
		setAddSliceSelection({ primary: "", secondary: "" });
	}, [selectedProfileId]);

	const dropZoneDonutSides = useMemo(() => {
		if (queuedFiles.length === 0) return null;
		return matchFormatsForPaths(
			queuedFiles,
			customMatcherInputs.profiles,
			customMatcherInputs.extraPresets
		);
	}, [queuedFiles, customMatcherInputs]);

	const handleBrowseOutputFolder = async () => {
		try {
			const { open: openDialog } = await import("@tauri-apps/plugin-dialog");
			const selected = await openDialog({
				title: c.browseFolderTitle,
				directory: true,
				multiple: false
			});
			if (typeof selected === "string" && selected.trim()) {
				handleConverterOutputFolderChange(selected);
			}
		} catch (e) {
			console.error("Failed to pick converter output folder:", e);
		}
	};

	const handleEnsureCore = async (): Promise<{ ok: boolean; error?: string }> => {
		if (coreActionRunning || runtimeStatus?.installing) {
			return { ok: false, error: c.runtime.installingTitle };
		}
		setCoreActionRunning(true);
		setCoreError(null);
		setStatusError(null);
		setCoreProgress(null);
		try {
			const status = await invoke<ConverterRuntimeStatus>("converter_ensure_core");
			setRuntimeStatus(status);
			await refreshStatusAndPacks();
			return status.core_installed
				? { ok: true }
				: { ok: false, error: c.runtime.missingTitle };
		} catch (e) {
			const msg = cleanErrorMessage(e);
			setCoreError(msg);
			return { ok: false, error: msg };
		} finally {
			setCoreActionRunning(false);
		}
	};

	const handleInstallPack = async (id: string): Promise<{ ok: boolean; error?: string }> => {
		if (activeEngineOp[id]) return { ok: false, error: c.packs.installing };
		setPackErrors((prev) => {
			const next = { ...prev };
			delete next[id];
			return next;
		});
		setActiveEngineOp((prev) => ({ ...prev, [id]: "installing" }));

		try {
			if (!runtimeStatus?.core_installed) {
				const coreResult = await handleEnsureCore();
				if (!coreResult.ok) {
					if (coreResult.error) {
						setPackErrors((prev) => ({ ...prev, [id]: coreResult.error! }));
					}
					return { ok: false, error: coreResult.error };
				}
			}
			const updated = await invoke<EnginePackInfo>("converter_install_engine", { id });
			setEngines((prev) => {
				const exists = prev.some((p) => p.id === updated.id);
				return exists ? prev.map((p) => (p.id === updated.id ? updated : p)) : [...prev, updated];
			});
			return { ok: true };
		} catch (e) {
			const msg = cleanErrorMessage(e);
			setPackErrors((prev) => ({ ...prev, [id]: msg }));
			return { ok: false, error: msg };
		} finally {
			setActiveEngineOp((prev) => {
				const next = { ...prev };
				delete next[id];
				return next;
			});
			setEngineProgress((prev) => {
				const next = { ...prev };
				delete next[id];
				return next;
			});
		}
	};

	const handleRemovePack = async (id: string) => {
		if (activeEngineOp[id]) return;
		setPackErrors((prev) => {
			const next = { ...prev };
			delete next[id];
			return next;
		});
		setActiveEngineOp((prev) => ({ ...prev, [id]: "removing" }));

		try {
			const updated = await invoke<EnginePackInfo>("converter_remove_engine", { id });
			setEngines((prev) => prev.map((p) => (p.id === updated.id ? updated : p)));
		} catch (e) {
			setPackErrors((prev) => ({ ...prev, [id]: cleanErrorMessage(e) }));
		} finally {
			setActiveEngineOp((prev) => {
				const next = { ...prev };
				delete next[id];
				return next;
			});
		}
	};

	const persistMergedProfiles = useCallback(async (nextAllProfiles: ToolbarProfileState[]) => {
		const customizedOnly = nextAllProfiles.filter((profile) => {
			const def = DEFAULT_TOOLBAR_PROFILES.find(
				(d) => d.id === profile.id || d.category === profile.category
			);
			if (!def) return true;
			return (
				!arraysEqual(profile.primary_ids, def.primaryIds) ||
				!arraysEqual(profile.secondary_ids, def.secondaryIds)
			);
		});

		setProfileSaveStatus("saving");
		setStateError(null);
		if (saveStatusTimerRef.current !== null) {
			window.clearTimeout(saveStatusTimerRef.current);
			saveStatusTimerRef.current = null;
		}
		try {
			const updated = await invoke<ConverterState>("converter_save_profiles", {
				profiles: customizedOnly
			});
			setConverterState(updated);
			setProfileSaveStatus("saved");
			saveStatusTimerRef.current = window.setTimeout(() => {
				saveStatusTimerRef.current = null;
				setProfileSaveStatus("idle");
			}, 1600);
		} catch (e) {
			setStateError(cleanErrorMessage(e));
			setProfileSaveStatus("idle");
		}
	}, []);

	const updateActiveProfileSlices = useCallback(
		(face: "primary" | "secondary", updater: (ids: string[]) => string[]) => {
			if (!activeProfile) return;
			const nextProfiles = mergedProfiles.map((p) => {
				if (p.id !== activeProfile.id) return p;
				return {
					...p,
					primary_ids: face === "primary" ? updater(p.primary_ids) : p.primary_ids,
					secondary_ids: face === "secondary" ? updater(p.secondary_ids) : p.secondary_ids
				};
			});
			void persistMergedProfiles(nextProfiles);
		},
		[activeProfile, mergedProfiles, persistMergedProfiles]
	);

	const handleMoveSlice = (face: "primary" | "secondary", fromIdx: number, toIdx: number) => {
		updateActiveProfileSlices(face, (ids) => {
			if (toIdx < 0 || toIdx >= ids.length || fromIdx === toIdx) return ids;
			const copy = [...ids];
			const [item] = copy.splice(fromIdx, 1);
			copy.splice(toIdx, 0, item);
			return copy;
		});
	};

	const handleRemoveSlice = (face: "primary" | "secondary", index: number) => {
		updateActiveProfileSlices(face, (ids) => ids.filter((_, i) => i !== index));
	};

	const handleAddSlice = (face: "primary" | "secondary", sliceIdOverride?: string) => {
		const targetId = (sliceIdOverride ?? addSliceSelection[face]).trim();
		if (!targetId) return;
		updateActiveProfileSlices(face, (ids) => (ids.includes(targetId) ? ids : [...ids, targetId]));
		if (!sliceIdOverride) {
			setAddSliceSelection((prev) => ({ ...prev, [face]: "" }));
		}
	};

	const handleResetCategoryProfile = () => {
		if (!activeProfile) return;
		const def = DEFAULT_TOOLBAR_PROFILES.find(
			(d) => d.id === activeProfile.id || d.category === activeProfile.category
		);
		if (!def) return;
		const nextProfiles = mergedProfiles.map((p) =>
			p.id === activeProfile.id
				? {
						...p,
						primary_ids: [...def.primaryIds],
						secondary_ids: [...def.secondaryIds]
					}
				: p
		);
		void persistMergedProfiles(nextProfiles);
	};

	const handleResetAllProfiles = () => {
		const defaults: ToolbarProfileState[] = DEFAULT_TOOLBAR_PROFILES.map((d) => ({
			id: d.id,
			category: d.category,
			label: d.label,
			primary_ids: [...d.primaryIds],
			secondary_ids: [...d.secondaryIds]
		}));
		void persistMergedProfiles(defaults);
	};

	const handleSelectPresetForEdit = (id: string) => {
		const nextDraft = buildDraftForPresetId(id, converterState.presets);
		setIsCreatingPreset(false);
		setSelectedPresetId(id);
		setPresetDraft(nextDraft);
		syncSplitStateFromDraft(nextDraft);
		setPresetError(null);
		setPresetSavedFlash(false);
	};

	const handleNewPreset = () => {
		const freshId = `custom-${Date.now()}`;
		const freshDraft: ConverterPresetConfig = {
			id: freshId,
			name: "",
			target_format: "webp",
			quality: 85,
			pages: null,
			split_every: null,
			split_parts: null,
			conflict: "rename",
			keep_dates: false,
			zip: false,
			iso_filesystem: null,
			iso_label: null
		};
		setIsCreatingPreset(true);
		setSelectedPresetId(freshId);
		setPresetDraft(freshDraft);
		syncSplitStateFromDraft(freshDraft);
		setPresetError(null);
		setPresetSavedFlash(false);
	};

	const savePresetList = useCallback(async (nextPresets: ConverterPresetConfig[]) => {
		const updated = await invoke<ConverterState>("converter_save_presets", {
			presets: nextPresets
		});
		setConverterState(updated);
		return updated;
	}, []);

	const watchTargetGroups = useMemo(() => {
		const savedIds = new Set<string>();
		const savedOptions: {
			id: string;
			label: string;
			targetFormat: string;
			isBuiltInOverride: boolean;
		}[] = [];
		for (const p of converterState.presets) {
			const id = p.id.trim();
			const fmt = p.target_format.trim().replace(/^\./, "").toLowerCase();
			if (!id || !fmt || !isWatchSupportedPresetId(id)) continue;
			savedIds.add(id);
			const builtIn = DEFAULT_PRESET_CATALOG[id];
			const isBuiltInOverride = Boolean(builtIn && fmt !== builtIn.format.toLowerCase());
			savedOptions.push({
				id,
				label: `${p.name.trim() || builtIn?.label || id} (${fmt === "*" ? "*" : fmt.toUpperCase()})`,
				targetFormat: fmt,
				isBuiltInOverride
			});
		}

		const builtInOptions: { id: string; label: string; targetFormat: string }[] = [];
		for (const [id, opt] of Object.entries(DEFAULT_PRESET_CATALOG)) {
			if (savedIds.has(id) || !isWatchSupportedPresetId(id)) continue;
			const fmtLabel =
				opt.format === "*"
					? "*"
					: opt.format === "*audio"
						? "AUDIO"
						: opt.format.toUpperCase();
			builtInOptions.push({
				id,
				label:
					opt.label.toUpperCase() === fmtLabel
						? opt.label
						: `${opt.label} (${fmtLabel})`,
				targetFormat: opt.format
			});
		}

		return { savedOptions, builtInOptions };
	}, [converterState.presets]);

	const applyWatchStatuses = (list: WatchRuleStatus[]) => {
		const next: Record<string, WatchRuleStatus> = {};
		for (const item of list) {
			next[item.id] = item;
		}
		setWatchStatuses(next);
	};

	const persistWatchRules = useCallback(async (nextRules: WatchRule[]): Promise<boolean> => {
		setWatchSaving(true);
		setWatchError(null);
		try {
			const statuses = await invoke<WatchRuleStatus[]>("converter_save_watch_rules", {
				rules: nextRules
			});
			applyWatchStatuses(statuses);
			setConverterState((prev) => ({ ...prev, watch_rules: nextRules }));
			return true;
		} catch (e) {
			setWatchError(cleanErrorMessage(e));
			return false;
		} finally {
			setWatchSaving(false);
		}
	}, []);

	const handleSavePreset = async (): Promise<ConverterPresetConfig | null> => {
		const cleanFmt = presetDraft.target_format.trim().replace(/^\./, "").toLowerCase();
		if (!cleanFmt) {
			setPresetError(c.presets.validationFormatRequired);
			return null;
		}
		const cleanName = presetDraft.name.trim() || cleanFmt.toUpperCase();
		const isIso = cleanFmt === "iso";
		const parsedSplitNum = Number.parseInt(presetSplitInput, 10);
		const splitEvery =
			presetSplitMode === "every"
				? Math.max(1, Number.isFinite(parsedSplitNum) ? parsedSplitNum : 5)
				: null;
		const splitParts =
			presetSplitMode === "parts"
				? Math.max(2, Number.isFinite(parsedSplitNum) ? parsedSplitNum : 2)
				: null;

		const toSave: ConverterPresetConfig = {
			...presetDraft,
			name: cleanName,
			target_format: cleanFmt,
			quality:
				presetDraft.quality !== null && presetDraft.quality !== undefined
					? Math.max(1, Math.min(100, Math.round(presetDraft.quality)))
					: null,
			pages: presetDraft.pages?.trim() || null,
			split_every: splitEvery,
			split_parts: splitParts,
			conflict: presetDraft.conflict || "rename",
			keep_dates: Boolean(presetDraft.keep_dates),
			zip: Boolean(presetDraft.zip),
			iso_filesystem: isIso ? presetDraft.iso_filesystem || null : null,
			iso_label: isIso ? presetDraft.iso_label?.trim() || null : null
		};

		setPresetError(null);
		try {
			const exists = converterState.presets.some((p) => p.id === toSave.id);
			const nextPresets = exists
				? converterState.presets.map((p) => (p.id === toSave.id ? toSave : p))
				: [...converterState.presets, toSave];
			await savePresetList(nextPresets);
			setIsCreatingPreset(false);
			setSelectedPresetId(toSave.id);
			setPresetDraft(toSave);
			syncSplitStateFromDraft(toSave);
			setPresetSavedFlash(true);
			if (presetSavedTimerRef.current !== null) {
				window.clearTimeout(presetSavedTimerRef.current);
			}
			presetSavedTimerRef.current = window.setTimeout(() => {
				presetSavedTimerRef.current = null;
				setPresetSavedFlash(false);
			}, 1800);
			return toSave;
		} catch (e) {
			setPresetError(cleanErrorMessage(e));
			return null;
		}
	};

	const handleDeleteOrResetPreset = async () => {
		const id = presetDraft.id;
		const isSaved = converterState.presets.some((p) => p.id === id);
		if (!isSaved) {
			if (isCreatingPreset) {
				handleSelectPresetForEdit("to-jpg");
			}
			return;
		}
		setPresetError(null);
		try {
			const nextPresets = converterState.presets.filter((p) => p.id !== id);
			await savePresetList(nextPresets);

			const isBuiltIn = Boolean(DEFAULT_PRESET_CATALOG[id]);
			if (!isBuiltIn) {
				const hasRef = mergedProfiles.some(
					(p) => p.primary_ids.includes(id) || p.secondary_ids.includes(id)
				);
				if (hasRef) {
					const cleanedProfiles = mergedProfiles.map((p) => ({
						...p,
						primary_ids: p.primary_ids.filter((x) => x !== id),
						secondary_ids: p.secondary_ids.filter((x) => x !== id)
					}));
					await persistMergedProfiles(cleanedProfiles);
				}
				const hasWatchRef = converterState.watch_rules.some((r) => r.preset_id === id);
				if (hasWatchRef) {
					const fallbackFmt = presetDraft.target_format
						.trim()
						.replace(/^\./, "")
						.toLowerCase();
					const cleanedWatchRules = converterState.watch_rules.map((r) =>
						r.preset_id === id
							? {
									...r,
									preset_id: null,
									target_format: r.target_format.trim() || fallbackFmt
								}
							: r
					);
					await persistWatchRules(cleanedWatchRules);
				}
				setWatchDraft((prev) =>
					prev.preset_id === id ? { ...prev, preset_id: null } : prev
				);
				handleSelectPresetForEdit("to-jpg");
			} else {
				const resetDraft = buildDraftForPresetId(id, nextPresets);
				setPresetDraft(resetDraft);
				syncSplitStateFromDraft(resetDraft);
			}
		} catch (e) {
			setPresetError(cleanErrorMessage(e));
		}
	};

	const handleAddPresetToFace = async (face: "primary" | "secondary") => {
		const saved = await handleSavePreset();
		if (saved) {
			handleAddSlice(face, saved.id);
		}
	};

	const handleBrowseDropZoneFiles = async () => {
		try {
			const { open: openDialog } = await import("@tauri-apps/plugin-dialog");
			const selected = await openDialog({
				multiple: true
			});
			const picked = Array.isArray(selected) ? selected : [];
			if (picked.length > 0) {
				setQueuedFiles((prev) => {
					const merged = [...prev];
					for (const p of picked) {
						if (p && !merged.includes(p)) merged.push(p);
					}
					return merged;
				});
				setPendingDropInstall(null);
			}
		} catch (e) {
			setHistoryError(cleanErrorMessage(e));
		}
	};

	const executeDropConversion = useCallback(
		async (option: TargetOption, inputs: string[]) => {
			if (inputs.length === 0) return;
			const jobId = `settings-${Date.now()}-${++dropJobSeqRef.current}`;
			activeDropJobIdRef.current = jobId;
			dropFileProgressRef.current = new Map(
				inputs.map((p) => [normalizeConverterPathKey(p), 0])
			);
			setPendingDropInstall(null);
			setHistoryError(null);
			setDropJob({
				jobId,
				targetLabel: option.label,
				status: "converting",
				fraction: 0,
				outputs: [],
				error: null
			});

			const outDir =
				converterOutputMode === "folder" && converterOutputFolder.trim().length > 0
					? converterOutputFolder.trim()
					: null;

			const req = buildConvertRequestFromOption({
				jobId,
				inputs,
				option,
				outputDir: outDir,
				presetsById: customMatcherInputs.presetsById
			});

			try {
				const result = await invoke<ConvertJobResult>("converter_convert", { req });
				if (activeDropJobIdRef.current !== jobId) return;

				const outputs = result.files.flatMap((f) => f.outputs ?? []);
				const missingEngine =
					result.missing_engine ||
					result.files.find((f) => Boolean(f.missing_engine))?.missing_engine ||
					null;

				if (missingEngine && outputs.length === 0) {
					const latestEngines = await invoke<EnginePackInfo[]>("converter_list_engines").catch(
						() => engines
					);
					if (activeDropJobIdRef.current !== jobId) return;
					activeDropJobIdRef.current = null;
					const pack =
						latestEngines.find((e) => e.id.toLowerCase() === missingEngine.toLowerCase()) ??
						null;
					setDropJob(null);
					setPendingDropInstall({
						option,
						inputs,
						needsCore: false,
						engineId: missingEngine,
						enginePack: pack,
						installing: false,
						error: null
					});
					return;
				}

				const failedFile = result.files.find((f) => f.state.toLowerCase() === "failed");
				if (failedFile && outputs.length === 0) {
					activeDropJobIdRef.current = null;
					const errMsg = cleanErrorMessage(failedFile.error || c.donut.failedTitle);
					setDropJob({
						jobId,
						targetLabel: option.label,
						status: "error",
						fraction: 0,
						outputs,
						error: errMsg
					});
					emit("converter-job-finished", {
						jobId,
						status: "failed",
						targetFormat: option.format,
						targetLabel: option.label,
						inputs,
						outputs,
						error: errMsg
					}).catch(() => {});
					return;
				}

				activeDropJobIdRef.current = null;
				setDropJob({
					jobId,
					targetLabel: option.label,
					status: "done",
					fraction: 1,
					outputs,
					error: null
				});
				emit("converter-job-finished", {
					jobId,
					status: "completed",
					targetFormat: option.format,
					targetLabel: option.label,
					inputs,
					outputs
				}).catch(() => {});
			} catch (err) {
				if (activeDropJobIdRef.current !== jobId) return;
				activeDropJobIdRef.current = null;
				const raw = err instanceof Error ? err.message : String(err);
				if (raw === "CANCELLED" || raw.startsWith("CANCELLED")) {
					setDropJob({
						jobId,
						targetLabel: option.label,
						status: "cancelled",
						fraction: 0,
						outputs: [],
						error: null
					});
					return;
				}
				if (raw.startsWith("CORE_NOT_INSTALLED")) {
					const requiredEngine = option.requiredEngine?.trim() || null;
					const pack = requiredEngine
						? engines.find((e) => e.id.toLowerCase() === requiredEngine.toLowerCase()) ?? null
						: null;
					setDropJob(null);
					setPendingDropInstall({
						option,
						inputs,
						needsCore: true,
						engineId: requiredEngine,
						enginePack: pack,
						installing: false,
						error: null
					});
					return;
				}
				if (raw.startsWith("MISSING_ENGINE:")) {
					const missingId = raw.slice("MISSING_ENGINE:".length).trim();
					const pack =
						engines.find((e) => e.id.toLowerCase() === missingId.toLowerCase()) ?? null;
					setDropJob(null);
					setPendingDropInstall({
						option,
						inputs,
						needsCore: false,
						engineId: missingId,
						enginePack: pack,
						installing: false,
						error: null
					});
					return;
				}
				const errMsg = cleanErrorMessage(raw);
				setDropJob({
					jobId,
					targetLabel: option.label,
					status: "error",
					fraction: 0,
					outputs: [],
					error: errMsg
				});
				emit("converter-job-finished", {
					jobId,
					status: "failed",
					targetFormat: option.format,
					targetLabel: option.label,
					inputs,
					outputs: [],
					error: errMsg
				}).catch(() => {});
			}
		},
		[
			c.donut.failedTitle,
			converterOutputFolder,
			converterOutputMode,
			customMatcherInputs.presetsById,
			engines
		]
	);

	const handleDropTargetClick = async (option: TargetOption) => {
		if (queuedFiles.length === 0 || dropJob?.status === "converting") return;

		const [statusRes, enginesRes] = await Promise.allSettled([
			invoke<ConverterRuntimeStatus>("converter_status"),
			invoke<EnginePackInfo[]>("converter_list_engines")
		]);

		const coreInstalled =
			statusRes.status === "fulfilled"
				? statusRes.value.core_installed
				: Boolean(runtimeStatus?.core_installed);
		const latestEngines = enginesRes.status === "fulfilled" ? enginesRes.value : engines;
		if (enginesRes.status === "fulfilled") {
			setEngines(latestEngines);
		}
		if (statusRes.status === "fulfilled") {
			setRuntimeStatus(statusRes.value);
		}

		const requiredEngine = option.requiredEngine?.trim() || null;
		const enginePack = requiredEngine
			? latestEngines.find((e) => e.id.toLowerCase() === requiredEngine.toLowerCase()) ?? null
			: null;
		const needsEngine = Boolean(
			requiredEngine &&
				(enginesRes.status === "fulfilled"
					? !enginePack || enginePack.status === "notinstalled"
					: !coreInstalled)
		);

		if (!coreInstalled || needsEngine) {
			setDropJob(null);
			setPendingDropInstall({
				option,
				inputs: [...queuedFiles],
				needsCore: !coreInstalled,
				engineId: needsEngine ? requiredEngine : null,
				enginePack,
				installing: false,
				error: null
			});
			return;
		}

		await executeDropConversion(option, [...queuedFiles]);
	};

	const handleConfirmDropInstall = async () => {
		if (!pendingDropInstall || pendingDropInstall.installing) return;
		const current = pendingDropInstall;
		setPendingDropInstall((prev) => (prev ? { ...prev, installing: true, error: null } : null));

		try {
			if (current.needsCore) {
				const coreRes = await handleEnsureCore();
				if (!coreRes.ok) {
					throw new Error(coreRes.error || c.runtime.missingTitle);
				}
			}
			if (current.engineId) {
				const packRes = await handleInstallPack(current.engineId);
				if (!packRes.ok) {
					throw new Error(packRes.error || c.donut.unavailablePack);
				}
			}
			await executeDropConversion(current.option, current.inputs);
		} catch (e) {
			setPendingDropInstall((prev) =>
				prev ? { ...prev, installing: false, error: cleanErrorMessage(e) } : null
			);
		}
	};

	const cancelActiveDropJobIfRunning = () => {
		const activeId = activeDropJobIdRef.current;
		activeDropJobIdRef.current = null;
		dropFileProgressRef.current.clear();
		if (dropJob?.status === "converting" && activeId) {
			void invoke("converter_cancel", { jobId: activeId }).catch(() => {});
		}
	};

	const handleCancelDropJob = async () => {
		if (!dropJob || dropJob.status !== "converting") return;
		const id = dropJob.jobId;
		activeDropJobIdRef.current = null;
		dropFileProgressRef.current.clear();
		await invoke("converter_cancel", { jobId: id }).catch(() => {});
		setDropJob((prev) => (prev && prev.jobId === id ? { ...prev, status: "cancelled" } : prev));
	};

	const handleOpenOutput = async (path: string, revealInFolder: boolean) => {
		if (!path.trim()) return;
		setHistoryError(null);
		try {
			await invoke("converter_open_output", { path, revealInFolder });
		} catch (e) {
			setHistoryError(cleanErrorMessage(e));
		}
	};

	const handleClearHistory = async () => {
		if (clearingHistory || converterState.recent.length === 0) return;
		setClearingHistory(true);
		setHistoryError(null);
		try {
			const updated = await invoke<ConverterState>("converter_clear_history");
			setConverterState(updated);
		} catch (e) {
			setHistoryError(cleanErrorMessage(e));
		} finally {
			setClearingHistory(false);
		}
	};

	const handleToggleExplorerMenu = async () => {
		if (explorerMenuBusy) return;
		const next = !converterExplorerMenu;
		setExplorerMenuBusy(true);
		setExplorerMenuError(null);
		try {
			const applied = await invoke<boolean>("converter_toggle_explorer_menu", {
				enabled: next
			});
			try {
				localStorage.setItem("zenith-converter-explorer-menu", String(applied));
			} catch {
				// Ignore localStorage failures.
			}
		} catch (e) {
			setExplorerMenuError(cleanErrorMessage(e));
		} finally {
			setExplorerMenuBusy(false);
		}
	};

	const handleOpenNewWatchForm = () => {
		setWatchDraft(createEmptyWatchDraft());
		setWatchEditingId(null);
		setWatchTargetMode("preset");
		setWatchCustomFormat("");
		setWatchError(null);
		setWatchEditorOpen(true);
	};

	const handleEditWatchRule = (rule: WatchRule) => {
		const hasPreset = Boolean(
			rule.preset_id &&
				(watchTargetGroups.savedOptions.some((o) => o.id === rule.preset_id) ||
					watchTargetGroups.builtInOptions.some((o) => o.id === rule.preset_id))
		);
		setWatchDraft({ ...rule });
		setWatchEditingId(rule.id);
		setWatchTargetMode(hasPreset ? "preset" : "custom");
		setWatchCustomFormat(hasPreset ? "" : rule.target_format);
		setWatchError(null);
		setWatchEditorOpen(true);
	};

	const handleBrowseWatchFolder = async (field: "folder" | "output_folder") => {
		try {
			const { open: openDialog } = await import("@tauri-apps/plugin-dialog");
			const selected = await openDialog({
				directory: true,
				multiple: false
			});
			if (typeof selected === "string" && selected.trim()) {
				setWatchDraft((prev) => ({
					...prev,
					[field]: selected.trim()
				}));
			}
		} catch (e) {
			setWatchError(cleanErrorMessage(e));
		}
	};

	const handleSaveWatchDraft = async () => {
		if (watchSaving) return;
		const folder = watchDraft.folder.trim();
		if (!folder) {
			setWatchError(c.history.watchValidationFolder);
			return;
		}

		let targetFormat = watchDraft.target_format.trim().replace(/^\./, "").toLowerCase();
		let presetId: string | null = watchDraft.preset_id?.trim() || null;

		if (watchTargetMode === "custom") {
			targetFormat = watchCustomFormat.trim().replace(/^\./, "").toLowerCase();
			presetId = null;
			if (!targetFormat) {
				setWatchError(c.history.watchValidationTarget);
				return;
			}
		} else {
			if (!presetId && !targetFormat) {
				setWatchError(c.history.watchValidationTarget);
				return;
			}
			if (presetId) {
				const savedOpt = watchTargetGroups.savedOptions.find((o) => o.id === presetId);
				if (savedOpt?.isBuiltInOverride) {
					targetFormat = savedOpt.targetFormat;
					presetId = null;
				}
			}
		}

		const nextRule: WatchRule = {
			...watchDraft,
			folder,
			target_format: targetFormat,
			preset_id: presetId,
			output_folder: watchDraft.output_folder.trim()
		};

		const existing = converterState.watch_rules;
		const nextRules = watchEditingId
			? existing.map((r) => (r.id === watchEditingId ? nextRule : r))
			: [...existing, nextRule];

		const ok = await persistWatchRules(nextRules);
		if (ok) {
			setWatchEditorOpen(false);
			setWatchEditingId(null);
		}
	};

	const handleToggleWatchRule = async (ruleId: string) => {
		if (watchSaving) return;
		const nextRules = converterState.watch_rules.map((r) =>
			r.id === ruleId ? { ...r, enabled: !r.enabled } : r
		);
		await persistWatchRules(nextRules);
	};

	const handleDeleteWatchRule = async (ruleId: string) => {
		if (watchSaving) return;
		const nextRules = converterState.watch_rules.filter((r) => r.id !== ruleId);
		const ok = await persistWatchRules(nextRules);
		if (ok && watchEditingId === ruleId) {
			setWatchEditorOpen(false);
			setWatchEditingId(null);
		}
	};

	return {
		t,
		c,
		dir,
		subTab,
		setSubTab,
		runtimeStatus,
		statusChecking,
		statusError,
		coreProgress,
		coreActionRunning,
		coreError,
		engines,
		enginesLoading,
		enginesError,
		activeEngineOp,
		engineProgress,
		packErrors,
		converterState,
		stateError,
		profileSaveStatus,
		selectedProfileId,
		setSelectedProfileId,
		addSliceSelection,
		selectedPresetId,
		isCreatingPreset,
		presetDraft,
		setPresetDraft,
		presetSplitMode,
		setPresetSplitMode,
		presetSplitInput,
		setPresetSplitInput,
		presetError,
		presetSavedFlash,
		queuedFiles,
		setQueuedFiles,
		isDropOver,
		setIsDropOver,
		dropJob,
		setDropJob,
		pendingDropInstall,
		setPendingDropInstall,
		historyError,
		clearingHistory,
		explorerMenuBusy,
		explorerMenuError,
		watchStatuses,
		watchSaving,
		watchError,
		setWatchError,
		watchEditorOpen,
		setWatchEditorOpen,
		watchEditingId,
		setWatchEditingId,
		watchDraft,
		setWatchDraft,
		watchTargetMode,
		setWatchTargetMode,
		watchCustomFormat,
		setWatchCustomFormat,
		customMatcherInputs,
		mergedProfiles,
		customizedProfileIds,
		activeProfile,
		dropZoneDonutSides,
		watchTargetGroups,
		refreshStatusAndPacks,
		handleBrowseOutputFolder,
		handleEnsureCore,
		handleInstallPack,
		handleRemovePack,
		handleMoveSlice,
		handleRemoveSlice,
		handleAddSlice,
		handleResetCategoryProfile,
		handleResetAllProfiles,
		handleSelectPresetForEdit,
		handleNewPreset,
		handleSavePreset,
		handleDeleteOrResetPreset,
		handleAddPresetToFace,
		handleBrowseDropZoneFiles,
		handleDropTargetClick,
		handleConfirmDropInstall,
		cancelActiveDropJobIfRunning,
		handleCancelDropJob,
		handleOpenOutput,
		handleClearHistory,
		handleToggleExplorerMenu,
		handleOpenNewWatchForm,
		handleEditWatchRule,
		handleBrowseWatchFolder,
		handleSaveWatchDraft,
		handleToggleWatchRule,
		handleDeleteWatchRule
	};
}
