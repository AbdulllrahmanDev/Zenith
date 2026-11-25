import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { CropConfirmItem } from "../components/ConverterCropModal";
import { useI18n } from "../i18n";
import { clampWheelCenter } from "../radial/radialDrag";
import { computeRadialLayout } from "../radial/radialLayout";
import { sectorIndexForDelta } from "../radial/radialSectors";
import {
	cleanErrorMessage,
	computeAimAtPoint,
	extractBaseName,
	formatBrowserFetchError,
	isBrowserAssetUrl,
	parentDirectory,
	readZenithAccentHex,
	resolveMatchInputs,
	type ConverterPhase,
	type ConverterProgressPayload,
	type CropBatch,
	type CropBatchGroupState,
	type CropSessionState,
	type DonutDropPayload,
	type DonutOpenPayload,
	type InstallPromptState,
	type JobState,
	type WheelSession
} from "./donutHelpers";
import {
	buildConvertRequestFromOption,
	buildCustomMatcherInputs,
	DEFAULT_PRESET_CATALOG,
	matchFormatsForPaths,
	normalizeConverterPathKey
} from "./formats";
import type {
	ConverterRuntimeStatus,
	ConverterState,
	ConvertJobResult,
	CoreInstallProgressEvent,
	CropBox,
	EngineInstallProgressEvent,
	EnginePackInfo,
	TargetOption
} from "./types";

export interface UseConverterSessionParams {
	enabled: boolean;
	browserDragEnabled: boolean;
	outputMode: "next-to-source" | "folder";
	outputFolder: string;
	suppressed: boolean;
	onPhaseChange?: (phase: ConverterPhase) => void;
	onRegionInvalidate?: (force?: boolean) => void;
}

export function useConverterSession({
	enabled,
	browserDragEnabled,
	outputMode,
	outputFolder,
	suppressed,
	onPhaseChange,
	onRegionInvalidate
}: UseConverterSessionParams) {
	const { t, dir } = useI18n();
	const c = t.converter;

	const [wheelSession, setWheelSession] = useState<WheelSession | null>(null);
	const [cropSession, setCropSession] = useState<CropSessionState | null>(null);
	const [checkingJob, setCheckingJob] = useState<JobState | null>(null);
	const [checkingVisible, setCheckingVisible] = useState(false);
	const [installPrompt, setInstallPrompt] = useState<InstallPromptState | null>(null);
	const [jobState, setJobState] = useState<JobState | null>(null);

	const [activeIndex, setActiveIndex] = useState<number | null>(null);
	const [isCenterActive, setIsCenterActive] = useState(false);
	const [revealed, setRevealed] = useState(false);
	const [ringHovered, setRingHovered] = useState(false);

	const [viewportSize, setViewportSize] = useState(() => ({
		width: typeof window !== "undefined" ? window.innerWidth || 1920 : 1920,
		height: typeof window !== "undefined" ? window.innerHeight || 1080 : 1080
	}));
	const [themeSnap, setThemeSnap] = useState(() => readZenithAccentHex());

	const installCardRef = useRef<HTMLDivElement | null>(null);
	const progressRingRef = useRef<HTMLDivElement | null>(null);

	const sessionGenRef = useRef(0);
	const jobSeqRef = useRef(0);
	const activeJobIdRef = useRef<string | null>(null);
	const cancelledJobIdsRef = useRef<Set<string>>(new Set());
	const cancelledCropGroupsRef = useRef<Set<string>>(new Set());
	const activeCropGroupProgressRef = useRef<{
		cropGroupId: string;
		totalInputs: number;
		completedInputs: number;
		currentBatchInputs: number;
	} | null>(null);
	const emittedJobIdsRef = useRef<Set<string>>(new Set());
	const fileProgressRef = useRef<Map<string, number>>(new Map());
	const converterStateRef = useRef<ConverterState | null>(null);
	const lastPointerRef = useRef<{ x: number; y: number } | null>(null);
	const autoDismissTimerRef = useRef<number | null>(null);
	const checkingTimerRef = useRef<number | null>(null);
	const wheelNoticeTimerRef = useRef<number | null>(null);

	const enabledRef = useRef(enabled);
	enabledRef.current = enabled;
	const browserDragEnabledRef = useRef(browserDragEnabled);
	browserDragEnabledRef.current = browserDragEnabled;
	const suppressedRef = useRef(suppressed);
	suppressedRef.current = suppressed;
	const outputModeRef = useRef(outputMode);
	outputModeRef.current = outputMode;
	const outputFolderRef = useRef(outputFolder);
	outputFolderRef.current = outputFolder;
	const onRegionInvalidateRef = useRef(onRegionInvalidate);
	onRegionInvalidateRef.current = onRegionInvalidate;

	const refreshThemeSnap = useCallback(() => {
		setThemeSnap(readZenithAccentHex());
	}, []);

	const releaseOverlayLock = useCallback(async () => {
		await invoke("converter_set_overlay_open", { open: false }).catch(() => {});
		requestAnimationFrame(() => {
			onRegionInvalidateRef.current?.(true);
		});
	}, []);

	const phase: ConverterPhase = wheelSession
		? "donut"
		: cropSession
			? "crop"
			: checkingJob
				? "checking"
				: installPrompt
					? "install"
					: jobState
						? "progress"
						: "idle";

	useEffect(() => {
		onPhaseChange?.(phase);
	}, [phase, onPhaseChange]);

	useEffect(() => {
		const onResize = () => {
			setViewportSize({
				width: window.innerWidth || 1920,
				height: window.innerHeight || 1080
			});
		};
		window.addEventListener("resize", onResize);
		return () => window.removeEventListener("resize", onResize);
	}, []);

	useEffect(() => {
		let disposed = false;
		const unsubs: Array<() => void> = [];
		for (const evt of ["settings-changed", "settings-external-changed", "system-accent-changed"]) {
			listen(evt, () => {
				if (!disposed) refreshThemeSnap();
			})
				.then((fn) => {
					if (disposed) fn();
					else unsubs.push(fn);
				})
				.catch(() => {});
		}
		return () => {
			disposed = true;
			for (const fn of unsubs) fn();
		};
	}, [refreshThemeSnap]);

	useEffect(() => {
		let cancelled = false;
		let unlistenState: (() => void) | undefined;
		invoke<ConverterState>("converter_get_state")
			.then((st) => {
				if (!cancelled) converterStateRef.current = st;
			})
			.catch(() => {});

		listen<ConverterState>("converter-state-changed", (ev) => {
			if (!cancelled) converterStateRef.current = ev.payload;
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlistenState = fn;
			})
			.catch(() => {});

		return () => {
			cancelled = true;
			unlistenState?.();
		};
	}, []);

	const clearCheckingState = useCallback(() => {
		if (checkingTimerRef.current !== null) {
			window.clearTimeout(checkingTimerRef.current);
			checkingTimerRef.current = null;
		}
		setCheckingJob(null);
		setCheckingVisible(false);
	}, []);

	useEffect(() => {
		if (typeof ResizeObserver === "undefined") return;
		const observer = new ResizeObserver(() => {
			onRegionInvalidateRef.current?.();
		});
		if (installCardRef.current) observer.observe(installCardRef.current);
		if (progressRingRef.current) observer.observe(progressRingRef.current);
		return () => observer.disconnect();
	}, [installPrompt, jobState, checkingVisible, checkingJob]);

	useEffect(() => {
		if (!suppressed) return;
		if (wheelSession || cropSession || checkingJob || installPrompt) {
			sessionGenRef.current += 1;
			clearCheckingState();
			setWheelSession(null);
			setCropSession(null);
			setInstallPrompt(null);
			setActiveIndex(null);
			setIsCenterActive(false);
			void releaseOverlayLock();
		}
	}, [
		suppressed,
		wheelSession,
		cropSession,
		checkingJob,
		installPrompt,
		clearCheckingState,
		releaseOverlayLock
	]);

	const currentSlices = useMemo(() => {
		if (!wheelSession) return [];
		return wheelSession.side === 0 ? wheelSession.sides.primary : wheelSession.sides.secondary;
	}, [wheelSession]);

	const { actualMenuRadius, actualIconSize } = useMemo(
		() =>
			computeRadialLayout({
				numberOfApps: Math.max(currentSlices.length, 1),
				iconSizePx: 58,
				minGap: 16,
				menuRadius: 138,
				activationThreshold: 56,
				viewportSize
			}),
		[currentSlices.length, viewportSize]
	);

	const hubDiameter = useMemo(
		() =>
			Math.max(
				76,
				Math.min(92, Math.round((actualMenuRadius - actualIconSize / 2 - 10) * 2))
			) & ~1,
		[actualMenuRadius, actualIconSize]
	);

	const deadZoneRadius = useMemo(
		() => Math.max(46, Math.round(hubDiameter / 2) + 8),
		[hubDiameter]
	);

	const centerPos = useMemo(() => {
		if (!wheelSession) return { x: 0, y: 0 };
		return clampWheelCenter(
			{ x: wheelSession.openX, y: wheelSession.openY },
			viewportSize,
			actualMenuRadius + actualIconSize / 2 + 28
		);
	}, [wheelSession, viewportSize, actualMenuRadius, actualIconSize]);

	useLayoutEffect(() => {
		if (!wheelSession) {
			setRevealed(false);
			return;
		}
		setRevealed(false);
		const raf = requestAnimationFrame(() => {
			setRevealed(true);
		});
		return () => cancelAnimationFrame(raf);
	}, [wheelSession?.openX, wheelSession?.openY, wheelSession?.side, wheelSession?.flipKey]);

	const stateRef = useRef({
		wheelSession,
		cropSession,
		checkingJob,
		installPrompt,
		currentSlices,
		centerPos,
		deadZoneRadius,
		activeIndex,
		isCenterActive
	});
	useLayoutEffect(() => {
		stateRef.current = {
			wheelSession,
			cropSession,
			checkingJob,
			installPrompt,
			currentSlices,
			centerPos,
			deadZoneRadius,
			activeIndex,
			isCenterActive
		};
	});

	const clearWheelNotice = useCallback(() => {
		if (wheelNoticeTimerRef.current !== null) {
			window.clearTimeout(wheelNoticeTimerRef.current);
			wheelNoticeTimerRef.current = null;
		}
	}, []);

	const showWheelDropNotice = useCallback(
		(message: string) => {
			clearWheelNotice();
			setWheelSession((prev) => (prev ? { ...prev, notice: message } : null));
			wheelNoticeTimerRef.current = window.setTimeout(() => {
				wheelNoticeTimerRef.current = null;
				setWheelSession((prev) => (prev ? { ...prev, notice: null } : null));
			}, 2200);
		},
		[clearWheelNotice]
	);

	const dismissWheelOrInstall = useCallback(() => {
		sessionGenRef.current += 1;
		clearCheckingState();
		clearWheelNotice();
		setWheelSession(null);
		setCropSession(null);
		setInstallPrompt(null);
		setActiveIndex(null);
		setIsCenterActive(false);
		void releaseOverlayLock();
	}, [clearCheckingState, clearWheelNotice, releaseOverlayLock]);

	const flipSide = useCallback(() => {
		const ws = stateRef.current.wheelSession;
		if (!ws || ws.sides.secondary.length === 0) return;
		const nextSide: 0 | 1 = ws.side === 0 ? 1 : 0;
		const nextSlices = nextSide === 0 ? ws.sides.primary : ws.sides.secondary;

		setWheelSession((prev) =>
			prev
				? {
						...prev,
						side: nextSide,
						flipKey: prev.flipKey + 1
					}
				: null
		);

		const ptr = lastPointerRef.current;
		if (ptr && nextSlices.length > 0) {
			const { centerPos: center, deadZoneRadius: deadZone } = stateRef.current;
			const dx = ptr.x - center.x;
			const dy = ptr.y - center.y;
			if (dx * dx + dy * dy < deadZone * deadZone) {
				setIsCenterActive(true);
				setActiveIndex(null);
			} else {
				setIsCenterActive(false);
				setActiveIndex(sectorIndexForDelta(dx, dy, nextSlices.length));
			}
		} else {
			setActiveIndex(null);
		}
	}, []);

	const openMissingEnginePrompt = useCallback(
		async (
			engineId: string,
			option: TargetOption,
			inputs: string[],
			dropPoint: { x: number; y: number },
			needsCore = false,
			gen?: number,
			crop?: CropBox | null,
			cropBatchGroup?: CropBatchGroupState
		) => {
			const checkGen = gen ?? sessionGenRef.current;
			setJobState(null);
			const engines = await invoke<EnginePackInfo[]>("converter_list_engines").catch(() => []);
			if (sessionGenRef.current !== checkGen) return;

			const pack =
				engines.find((e) => e.id.toLowerCase() === engineId.toLowerCase()) ?? null;

			invoke("converter_set_overlay_open", { open: true }).catch(() => {});
			setInstallPrompt({
				option,
				inputs,
				dropPoint,
				crop: crop ?? null,
				cropBatchGroup,
				needsCore,
				engineId,
				enginePack: pack,
				installing: false,
				coreProgress: null,
				engineProgress: null,
				error: null
			});
		},
		[]
	);

	const openMissingCorePrompt = useCallback(
		async (
			option: TargetOption,
			inputs: string[],
			dropPoint: { x: number; y: number },
			gen?: number,
			crop?: CropBox | null,
			cropBatchGroup?: CropBatchGroupState
		) => {
			const checkGen = gen ?? sessionGenRef.current;
			setJobState(null);
			const requiredEngine = option.requiredEngine?.trim() || null;
			const engines = requiredEngine
				? await invoke<EnginePackInfo[]>("converter_list_engines").catch(() => [])
				: [];
			if (sessionGenRef.current !== checkGen) return;

			const pack = requiredEngine
				? engines.find((e) => e.id.toLowerCase() === requiredEngine.toLowerCase()) ?? null
				: null;

			invoke("converter_set_overlay_open", { open: true }).catch(() => {});
			setInstallPrompt({
				option,
				inputs,
				dropPoint,
				crop: crop ?? null,
				cropBatchGroup,
				needsCore: true,
				engineId: requiredEngine,
				enginePack: pack,
				installing: false,
				coreProgress: null,
				engineProgress: null,
				error: null
			});
		},
		[]
	);

	const emitJobFinished = useCallback(
		(
			jobId: string,
			status: "completed" | "failed" | "cancelled",
			option: TargetOption,
			inputs: string[],
			outputs: string[],
			error?: string | null
		) => {
			if (emittedJobIdsRef.current.has(jobId)) return;
			emittedJobIdsRef.current.add(jobId);
			if (emittedJobIdsRef.current.size > 64) {
				const oldest = emittedJobIdsRef.current.values().next().value;
				if (oldest !== undefined) emittedJobIdsRef.current.delete(oldest);
			}
			emit("converter-job-finished", {
				jobId,
				status,
				targetFormat: option.format,
				targetLabel: option.label,
				inputs,
				outputs,
				...(error ? { error } : null)
			}).catch(() => {});
		},
		[]
	);

	const runConversionJob = useCallback(
		async (
			option: TargetOption,
			inputs: string[],
			dropPoint: { x: number; y: number },
			gen: number,
			crop?: CropBox | null,
			cropBatchGroup?: CropBatchGroupState
		): Promise<{ ok: boolean; outputs: string[] }> => {
			if (
				sessionGenRef.current !== gen ||
				(cropBatchGroup && cancelledCropGroupsRef.current.has(cropBatchGroup.cropGroupId))
			) {
				return { ok: false, outputs: [] };
			}
			const jobId = `conv-${Date.now()}-${++jobSeqRef.current}`;
			activeJobIdRef.current = jobId;
			fileProgressRef.current = new Map(
				inputs.map((p) => [normalizeConverterPathKey(p), 0])
			);

			if (cropBatchGroup) {
				activeCropGroupProgressRef.current = {
					cropGroupId: cropBatchGroup.cropGroupId,
					totalInputs: cropBatchGroup.totalInputs,
					completedInputs: cropBatchGroup.completedInputs,
					currentBatchInputs: inputs.length
				};
			} else {
				activeCropGroupProgressRef.current = null;
			}

			const initialFraction = cropBatchGroup
				? cropBatchGroup.completedInputs / Math.max(1, cropBatchGroup.totalInputs)
				: 0;
			const displayInputs = cropBatchGroup ? cropBatchGroup.allInputs : inputs;
			const priorOutputs = cropBatchGroup ? cropBatchGroup.accumulatedOutputs : [];

			setJobState({
				jobId,
				cropGroupId: cropBatchGroup?.cropGroupId,
				option,
				inputs: displayInputs,
				dropPoint,
				status: "converting",
				fraction: initialFraction,
				outputs: priorOutputs,
				error: null
			});

			const outDir =
				outputModeRef.current === "folder" && outputFolderRef.current.trim().length > 0
					? outputFolderRef.current.trim()
					: null;

			const { presetsById } = buildCustomMatcherInputs(converterStateRef.current);
			const req = buildConvertRequestFromOption({
				jobId,
				inputs,
				option,
				outputDir: outDir,
				presetsById,
				crop
			});

			try {
				const result = await invoke<ConvertJobResult>("converter_convert", { req });
				if (
					activeJobIdRef.current !== jobId ||
					cancelledJobIdsRef.current.has(jobId) ||
					(cropBatchGroup &&
						cancelledCropGroupsRef.current.has(cropBatchGroup.cropGroupId))
				) {
					return { ok: false, outputs: [] };
				}

				const outputs = result.files.flatMap((f) => f.outputs ?? []);
				const missingEngine =
					result.missing_engine ||
					result.files.find((f) => Boolean(f.missing_engine))?.missing_engine ||
					null;

				if (missingEngine && outputs.length === 0) {
					activeCropGroupProgressRef.current = null;
					await openMissingEnginePrompt(
						missingEngine,
						option,
						inputs,
						dropPoint,
						false,
						gen,
						crop,
						cropBatchGroup
					);
					return { ok: false, outputs: [] };
				}

				const failedFile = result.files.find((f) => f.state.toLowerCase() === "failed");
				if (failedFile && outputs.length === 0) {
					activeCropGroupProgressRef.current = null;
					const errMsg = cleanErrorMessage(failedFile.error || c.donut.failedTitle);
					setJobState((prev) =>
						prev && prev.jobId === jobId
							? { ...prev, status: "error", error: errMsg }
							: prev
					);
					emitJobFinished(
						cropBatchGroup?.cropGroupId ?? jobId,
						"failed",
						option,
						displayInputs,
						priorOutputs,
						errMsg
					);
					return { ok: false, outputs: [] };
				}

				const combinedOutputs = [...priorOutputs, ...outputs];
				if (cropBatchGroup && !cropBatchGroup.isLast) {
					const nextFraction =
						(cropBatchGroup.completedInputs + inputs.length) /
						Math.max(1, cropBatchGroup.totalInputs);
					setJobState((prev) =>
						prev && prev.jobId === jobId
							? { ...prev, fraction: nextFraction, outputs: combinedOutputs }
							: prev
					);
					return { ok: true, outputs: combinedOutputs };
				}

				activeCropGroupProgressRef.current = null;
				setJobState((prev) =>
					prev && prev.jobId === jobId
						? { ...prev, status: "done", fraction: 1, outputs: combinedOutputs, error: null }
						: prev
				);
				emitJobFinished(
					cropBatchGroup?.cropGroupId ?? jobId,
					"completed",
					option,
					displayInputs,
					combinedOutputs
				);
				return { ok: true, outputs: combinedOutputs };
			} catch (err) {
				if (
					activeJobIdRef.current !== jobId ||
					cancelledJobIdsRef.current.has(jobId) ||
					(cropBatchGroup &&
						cancelledCropGroupsRef.current.has(cropBatchGroup.cropGroupId))
				) {
					return { ok: false, outputs: [] };
				}
				const raw = err instanceof Error ? err.message : String(err);

				if (raw === "CANCELLED" || raw.startsWith("CANCELLED")) {
					activeCropGroupProgressRef.current = null;
					setJobState((prev) =>
						prev && prev.jobId === jobId
							? { ...prev, status: "cancelled", error: null }
							: prev
					);
					emitJobFinished(
						cropBatchGroup?.cropGroupId ?? jobId,
						"cancelled",
						option,
						displayInputs,
						[]
					);
					return { ok: false, outputs: [] };
				}

				if (raw.startsWith("MISSING_ENGINE:")) {
					const engineId = raw.slice("MISSING_ENGINE:".length).trim();
					if (engineId) {
						activeCropGroupProgressRef.current = null;
						await openMissingEnginePrompt(
							engineId,
							option,
							inputs,
							dropPoint,
							false,
							gen,
							crop,
							cropBatchGroup
						);
						return { ok: false, outputs: [] };
					}
				}

				if (raw.startsWith("CORE_NOT_INSTALLED")) {
					activeCropGroupProgressRef.current = null;
					await openMissingCorePrompt(
						option,
						inputs,
						dropPoint,
						gen,
						crop,
						cropBatchGroup
					);
					return { ok: false, outputs: [] };
				}

				activeCropGroupProgressRef.current = null;
				const clean = cleanErrorMessage(raw);
				setJobState((prev) =>
					prev && prev.jobId === jobId
						? { ...prev, status: "error", error: clean }
						: prev
				);
				emitJobFinished(
					cropBatchGroup?.cropGroupId ?? jobId,
					"failed",
					option,
					displayInputs,
					priorOutputs,
					clean
				);
				return { ok: false, outputs: [] };
			}
		},
		[c.donut.failedTitle, emitJobFinished, openMissingCorePrompt, openMissingEnginePrompt]
	);

	const runPreflightAndConvert = useCallback(
		async (
			option: TargetOption,
			inputs: string[],
			dropPoint: { x: number; y: number },
			myGen: number,
			crop?: CropBox | null,
			cropBatchGroup?: CropBatchGroupState
		): Promise<{ ok: boolean; outputs: string[] }> => {
			clearCheckingState();
			setCheckingJob({
				jobId: `checking-${myGen}`,
				cropGroupId: cropBatchGroup?.cropGroupId,
				option,
				inputs: cropBatchGroup ? cropBatchGroup.allInputs : inputs,
				dropPoint,
				status: "checking",
				fraction: 0,
				outputs: [],
				error: null
			});
			checkingTimerRef.current = window.setTimeout(() => {
				checkingTimerRef.current = null;
				if (sessionGenRef.current === myGen) {
					setCheckingVisible(true);
				}
			}, 120);

			const [statusRes, enginesRes] = await Promise.allSettled([
				invoke<ConverterRuntimeStatus>("converter_status"),
				invoke<EnginePackInfo[]>("converter_list_engines")
			]);
			if (sessionGenRef.current !== myGen) return { ok: false, outputs: [] };

			const coreInstalled =
				statusRes.status === "fulfilled" ? statusRes.value.core_installed : true;
			const engines = enginesRes.status === "fulfilled" ? enginesRes.value : [];
			const requiredEngine = option.requiredEngine?.trim() || null;
			const enginePack = requiredEngine
				? engines.find((e) => e.id.toLowerCase() === requiredEngine.toLowerCase()) ?? null
				: null;
			const needsEngine = Boolean(
				requiredEngine &&
					(enginesRes.status === "fulfilled"
						? !enginePack || enginePack.status === "notinstalled"
						: !coreInstalled)
			);

			clearCheckingState();

			if (!coreInstalled || needsEngine) {
				setJobState(null);
				invoke("converter_set_overlay_open", { open: true }).catch(() => {});
				setInstallPrompt({
					option,
					inputs,
					dropPoint,
					crop: crop ?? null,
					cropBatchGroup,
					needsCore: !coreInstalled,
					engineId: needsEngine ? requiredEngine : null,
					enginePack,
					installing: false,
					coreProgress: null,
					engineProgress: null,
					error: null
				});
				return { ok: false, outputs: [] };
			}

			await releaseOverlayLock();
			return runConversionJob(option, inputs, dropPoint, myGen, crop, cropBatchGroup);
		},
		[clearCheckingState, releaseOverlayLock, runConversionJob]
	);

	const commitSlice = useCallback(
		async (
			option: TargetOption,
			inputs: string[],
			dropPoint: { x: number; y: number },
			isBrowserSession = false
		) => {
			if (inputs.length === 0 || (isBrowserSession && !browserDragEnabledRef.current)) {
				dismissWheelOrInstall();
				return;
			}
			const myGen = ++sessionGenRef.current;
			setWheelSession(null);
			setActiveIndex(null);
			setIsCenterActive(false);

			let resolvedInputs = inputs;
			const hasBrowserUrls = inputs.some(isBrowserAssetUrl);
			if (hasBrowserUrls) {
				if (!browserDragEnabledRef.current) {
					await releaseOverlayLock();
					return;
				}
				clearCheckingState();
				setInstallPrompt(null);
				const fetchJobId = `fetch-${Date.now()}-${++jobSeqRef.current}`;
				activeJobIdRef.current = fetchJobId;
				const displayInputs = inputs.map((item) => extractBaseName(item));
				setJobState({
					jobId: fetchJobId,
					option,
					inputs: displayInputs,
					dropPoint,
					status: "downloading",
					fraction: 0,
					outputs: [],
					error: null
				});
				await releaseOverlayLock();
				if (sessionGenRef.current !== myGen) return;

				const fetchedPaths: string[] = [];
				try {
					for (let i = 0; i < inputs.length; i += 1) {
						const item = inputs[i];
						if (isBrowserAssetUrl(item)) {
							const localPath = await invoke<string>("converter_fetch_browser_asset", {
								url: item
							});
							if (sessionGenRef.current !== myGen) return;
							fetchedPaths.push(localPath);
						} else {
							fetchedPaths.push(item);
						}
						if (inputs.length > 1) {
							setJobState((prev) =>
								prev && prev.jobId === fetchJobId && prev.status === "downloading"
									? { ...prev, fraction: (i + 1) / inputs.length }
									: prev
							);
						}
					}
				} catch (err) {
					if (sessionGenRef.current !== myGen) return;
					const errMsg = formatBrowserFetchError(err, c.donut);
					setJobState((prev) =>
						prev && prev.jobId === fetchJobId
							? { ...prev, status: "error", error: errMsg }
							: prev
					);
					emitJobFinished(fetchJobId, "failed", option, displayInputs, [], errMsg);
					return;
				}
				if (sessionGenRef.current !== myGen) return;
				if (activeJobIdRef.current === fetchJobId) {
					activeJobIdRef.current = null;
				}
				resolvedInputs = fetchedPaths;
			}

			if (option.actionKind === "crop") {
				clearCheckingState();
				setInstallPrompt(null);
				setJobState((prev) => (prev && prev.status === "converting" ? prev : null));
				invoke("converter_set_overlay_open", { open: true }).catch(() => {});
				setCropSession({ option, inputs: resolvedInputs, dropPoint });
				return;
			}

			await runPreflightAndConvert(option, resolvedInputs, dropPoint, myGen);
		},
		[
			c.donut,
			clearCheckingState,
			dismissWheelOrInstall,
			emitJobFinished,
			releaseOverlayLock,
			runPreflightAndConvert
		]
	);

	const runCropBatches = useCallback(
		async (
			batches: CropBatch[],
			dropPoint: { x: number; y: number },
			gen: number,
			resumeState?: {
				cropGroupId: string;
				allInputs: string[];
				totalInputs: number;
				completedInputs: number;
				accumulatedOutputs: string[];
				skipPreflightOnFirst?: boolean;
			}
		) => {
			const cropGroupId =
				resumeState?.cropGroupId ?? `cropgrp-${Date.now()}-${++jobSeqRef.current}`;
			const allInputs = resumeState?.allInputs ?? batches.flatMap((b) => b.inputs);
			const totalInputs = resumeState?.totalInputs ?? allInputs.length;
			let completedInputs = resumeState?.completedInputs ?? 0;
			let accumulatedOutputs = resumeState?.accumulatedOutputs ?? [];

			for (let i = 0; i < batches.length; i += 1) {
				if (
					sessionGenRef.current !== gen ||
					cancelledCropGroupsRef.current.has(cropGroupId)
				) {
					activeCropGroupProgressRef.current = null;
					return;
				}
				const batch = batches[i];
				const groupState: CropBatchGroupState = {
					cropGroupId,
					allInputs,
					totalInputs,
					completedInputs,
					accumulatedOutputs,
					remainingBatches: batches.slice(i + 1),
					isLast: i === batches.length - 1
				};
				const res =
					i === 0 && !resumeState?.skipPreflightOnFirst
						? await runPreflightAndConvert(
								batch.option,
								batch.inputs,
								dropPoint,
								gen,
								batch.crop,
								groupState
							)
						: await runConversionJob(
								batch.option,
								batch.inputs,
								dropPoint,
								gen,
								batch.crop,
								groupState
							);
				if (!res.ok) return;
				completedInputs += batch.inputs.length;
				accumulatedOutputs = res.outputs;
			}
		},
		[runConversionJob, runPreflightAndConvert]
	);

	const handleCropConfirm = useCallback(
		async (items: CropConfirmItem[]) => {
			const cs = stateRef.current.cropSession;
			setCropSession(null);
			if (!cs || items.length === 0) {
				await releaseOverlayLock();
				return;
			}

			const myGen = ++sessionGenRef.current;
			const batches: CropBatch[] = [];
			for (const item of items) {
				const fmt = item.format.trim().replace(/^\./, "").toLowerCase() || "png";
				const prev = batches[batches.length - 1];
				if (
					prev &&
					prev.option.format === fmt &&
					prev.crop.x === item.crop.x &&
					prev.crop.y === item.crop.y &&
					prev.crop.width === item.crop.width &&
					prev.crop.height === item.crop.height &&
					prev.crop.ref_width === item.crop.ref_width &&
					prev.crop.ref_height === item.crop.ref_height
				) {
					prev.inputs.push(item.path);
				} else {
					const catalogOpt = DEFAULT_PRESET_CATALOG[`to-${fmt}`];
					const option: TargetOption = catalogOpt
						? { ...catalogOpt, label: fmt.toUpperCase() }
						: {
								format: fmt,
								label: fmt.toUpperCase(),
								category: "image"
							};
					batches.push({
						option,
						inputs: [item.path],
						crop: item.crop
					});
				}
			}

			await runCropBatches(batches, cs.dropPoint, myGen);
		},
		[releaseOverlayLock, runCropBatches]
	);

	const handleCropCancel = useCallback(() => {
		sessionGenRef.current += 1;
		setCropSession(null);
		void releaseOverlayLock();
	}, [releaseOverlayLock]);

	const handleConfirmInstall = useCallback(async () => {
		const prompt = stateRef.current.installPrompt;
		if (!prompt || prompt.installing) return;

		const myGen = sessionGenRef.current;
		setInstallPrompt((prev) =>
			prev
				? { ...prev, installing: true, error: null, coreProgress: null, engineProgress: null }
				: null
		);

		try {
			if (prompt.needsCore) {
				const status = await invoke<ConverterRuntimeStatus>("converter_ensure_core");
				if (sessionGenRef.current !== myGen) return;
				if (!status.core_installed) {
					throw new Error(c.runtime.missingTitle);
				}
			}

			if (prompt.engineId) {
				const engines = await invoke<EnginePackInfo[]>("converter_list_engines").catch(
					() => [] as EnginePackInfo[]
				);
				if (sessionGenRef.current !== myGen) return;

				const currentPack =
					engines.find((e) => e.id.toLowerCase() === prompt.engineId!.toLowerCase()) ??
					prompt.enginePack;

				if (!currentPack || currentPack.status === "notinstalled") {
					if (currentPack && !currentPack.downloadable) {
						throw new Error(currentPack.unavailable_reason || c.donut.unavailablePack);
					}
					await invoke<EnginePackInfo>("converter_install_engine", {
						id: prompt.engineId
					});
					if (sessionGenRef.current !== myGen) return;
				}
			}

			setInstallPrompt(null);
			await releaseOverlayLock();
			const group = prompt.cropBatchGroup;
			if (group && prompt.crop) {
				const resumeBatches: CropBatch[] = [
					{ option: prompt.option, inputs: prompt.inputs, crop: prompt.crop },
					...group.remainingBatches
				];
				await runCropBatches(resumeBatches, prompt.dropPoint, myGen, {
					cropGroupId: group.cropGroupId,
					allInputs: group.allInputs,
					totalInputs: group.totalInputs,
					completedInputs: group.completedInputs,
					accumulatedOutputs: group.accumulatedOutputs,
					skipPreflightOnFirst: true
				});
			} else {
				await runConversionJob(
					prompt.option,
					prompt.inputs,
					prompt.dropPoint,
					myGen,
					prompt.crop
				);
			}
		} catch (err) {
			if (sessionGenRef.current !== myGen) return;
			const msg = cleanErrorMessage(err);
			setInstallPrompt((prev) =>
				prev ? { ...prev, installing: false, error: msg } : null
			);
		}
	}, [
		c.donut.unavailablePack,
		c.runtime.missingTitle,
		releaseOverlayLock,
		runConversionJob,
		runCropBatches
	]);

	const commitWheelAction = useCallback(
		(option: TargetOption, ws: WheelSession, point: { x: number; y: number }) => {
			const inputs = ws.paths.length > 0 ? ws.paths : ws.urls;
			if (inputs.length === 0 && ws.virtualNames.length > 0) {
				showWheelDropNotice(c.donut.dropToExtractHint);
				return;
			}
			clearWheelNotice();
			void commitSlice(option, inputs, point, ws.isBrowserDrag);
		},
		[c.donut.dropToExtractHint, clearWheelNotice, commitSlice, showWheelDropNotice]
	);

	// Tauri event listeners for drag lifecycle + install/conversion progress.
	useEffect(() => {
		let disposed = false;
		const unsubs: Array<() => void> = [];
		const track = (p: Promise<() => void>) => {
			p.then((fn) => {
				if (disposed) fn();
				else unsubs.push(fn);
			}).catch(() => {});
		};

		track(
			listen<DonutOpenPayload>("converter-donut-open", (ev) => {
				if (disposed) return;
				if ((!enabledRef.current && !ev.payload.fromCli) || suppressedRef.current) {
					void releaseOverlayLock();
					return;
				}
				const { x, y, paths, virtualNames, urls, isBrowserDrag, fromCli } = ev.payload;
				const realPaths = paths ?? [];
				const vNames = virtualNames ?? [];
				const rawUrls = urls ?? [];
				const isBrowser =
					Boolean(isBrowserDrag) ||
					(realPaths.length === 0 && vNames.length === 0 && rawUrls.length > 0);
				if (isBrowser && !browserDragEnabledRef.current) {
					void releaseOverlayLock();
					return;
				}

				const existingWs = stateRef.current.wheelSession;
				if (fromCli && existingWs?.fromCli && realPaths.length > 0) {
					const merged = [...existingWs.paths];
					const seen = new Set(merged.map((p) => normalizeConverterPathKey(p)));
					let added = false;
					for (const p of realPaths) {
						const key = normalizeConverterPathKey(p);
						if (key && !seen.has(key)) {
							seen.add(key);
							merged.push(p);
							added = true;
						}
					}
					if (added) {
						const { profiles, extraPresets } = buildCustomMatcherInputs(
							converterStateRef.current
						);
						const nextSides = matchFormatsForPaths(merged, profiles, extraPresets);
						const nextSide: 0 | 1 =
							existingWs.side === 1 && nextSides.secondary.length === 0
								? 0
								: existingWs.side;
						const nextSlices =
							nextSide === 0 ? nextSides.primary : nextSides.secondary;
						setActiveIndex((idx) =>
							idx !== null && idx >= nextSlices.length ? null : idx
						);
						setWheelSession((prev) =>
							prev?.fromCli
								? {
										...prev,
										paths: merged,
										sides: nextSides,
										side: nextSide,
										notice: null
									}
								: prev
						);
					}
					return;
				}

				const matchInputs = resolveMatchInputs(realPaths, vNames, rawUrls, isBrowser);
				if (matchInputs.length === 0) {
					void releaseOverlayLock();
					return;
				}

				sessionGenRef.current += 1;
				clearCheckingState();
				clearWheelNotice();
				refreshThemeSnap();
				const { profiles, extraPresets } = buildCustomMatcherInputs(converterStateRef.current);
				const sides = matchFormatsForPaths(matchInputs, profiles, extraPresets);
				lastPointerRef.current = { x, y };

				setCropSession(null);
				setInstallPrompt(null);
				setJobState((prev) => (prev && prev.status === "converting" ? prev : null));
				setWheelSession({
					openX: x,
					openY: y,
					paths: realPaths,
					virtualNames: vNames,
					urls: rawUrls,
					isBrowserDrag: Boolean(isBrowserDrag),
					fromCli: Boolean(fromCli),
					sides,
					side: 0,
					flipKey: 0,
					notice: null
				});
				setActiveIndex(null);
				setIsCenterActive(true);
			})
		);

		track(
			listen<{ x: number; y: number }>("converter-donut-drag-move", (ev) => {
				if (disposed || !stateRef.current.wheelSession) return;
				const pt = { x: ev.payload.x, y: ev.payload.y };
				lastPointerRef.current = pt;
				const { currentSlices: slices, centerPos: center, deadZoneRadius: deadZone } =
					stateRef.current;
				const aim = computeAimAtPoint(pt, slices, center, deadZone);
				if (aim.isCenter) {
					if (stateRef.current.activeIndex !== null) setActiveIndex(null);
					if (!stateRef.current.isCenterActive) setIsCenterActive(true);
				} else {
					if (stateRef.current.isCenterActive) setIsCenterActive(false);
					if (stateRef.current.activeIndex !== aim.index) setActiveIndex(aim.index);
				}
			})
		);

		track(
			listen<DonutDropPayload>("converter-donut-drop", (ev) => {
				if (disposed) return;
				const ws = stateRef.current.wheelSession;
				if (!ws) {
					if (!stateRef.current.cropSession) {
						void releaseOverlayLock();
					}
					return;
				}
				const dropPt = { x: ev.payload.x, y: ev.payload.y };
				lastPointerRef.current = dropPt;
				const { currentSlices: slices, centerPos: center, deadZoneRadius: deadZone } =
					stateRef.current;
				const aim = computeAimAtPoint(dropPt, slices, center, deadZone);
				if (aim.isCenter || aim.index === null || !slices[aim.index]) {
					dismissWheelOrInstall();
					return;
				}

				const chosen = slices[aim.index];
				const inputs =
					ev.payload.paths && ev.payload.paths.length > 0
						? ev.payload.paths
						: ev.payload.urls && ev.payload.urls.length > 0
							? ev.payload.urls
							: ws.paths.length > 0
								? ws.paths
								: ws.urls;

				if (inputs.length === 0) {
					dismissWheelOrInstall();
					return;
				}

				clearWheelNotice();
				void commitSlice(
					chosen,
					inputs,
					dropPt,
					Boolean(ev.payload.isBrowserDrag || ws.isBrowserDrag)
				);
			})
		);

		track(
			listen("converter-donut-close", () => {
				if (disposed) return;
				if (
					stateRef.current.wheelSession ||
					stateRef.current.cropSession ||
					stateRef.current.checkingJob ||
					stateRef.current.installPrompt
				) {
					sessionGenRef.current += 1;
					clearCheckingState();
					clearWheelNotice();
					setWheelSession(null);
					setCropSession(null);
					setInstallPrompt(null);
					setActiveIndex(null);
					setIsCenterActive(false);
				}
				requestAnimationFrame(() => {
					onRegionInvalidateRef.current?.(true);
				});
			})
		);

		track(
			listen<ConverterProgressPayload>("converter-progress", (ev) => {
				if (disposed) return;
				const p = ev.payload;
				if (!activeJobIdRef.current || p.job_id !== activeJobIdRef.current) return;

				const sourceKey = normalizeConverterPathKey(p.source);
				if (p.kind === "progress" && typeof p.fraction === "number") {
					fileProgressRef.current.set(sourceKey, Math.max(0, Math.min(1, p.fraction)));
				} else if (p.kind === "file") {
					fileProgressRef.current.set(sourceKey, 1);
				}

				const vals = Array.from(fileProgressRef.current.values());
				const avg =
					vals.length > 0
						? vals.reduce((acc, v) => acc + v, 0) / vals.length
						: Math.max(0, Math.min(1, p.fraction ?? 0));
				const groupMeta = activeCropGroupProgressRef.current;
				const overallFraction = groupMeta
					? (groupMeta.completedInputs + avg * groupMeta.currentBatchInputs) /
						Math.max(1, groupMeta.totalInputs)
					: avg;

				setJobState((prev) =>
					prev && prev.jobId === p.job_id && prev.status === "converting"
						? { ...prev, fraction: Math.max(prev.fraction, overallFraction) }
						: prev
				);
			})
		);

		track(
			listen<CoreInstallProgressEvent>("converter-core-progress", (ev) => {
				if (disposed) return;
				setInstallPrompt((prev) =>
					prev && prev.installing ? { ...prev, coreProgress: ev.payload } : prev
				);
			})
		);

		track(
			listen<EngineInstallProgressEvent>("converter-engine-progress", (ev) => {
				if (disposed) return;
				setInstallPrompt((prev) =>
					prev && prev.installing && (!prev.engineId || ev.payload.id === prev.engineId)
						? { ...prev, engineProgress: ev.payload }
						: prev
				);
			})
		);

		return () => {
			disposed = true;
			if (checkingTimerRef.current !== null) {
				window.clearTimeout(checkingTimerRef.current);
				checkingTimerRef.current = null;
			}
			clearWheelNotice();
			for (const fn of unsubs) fn();
		};
	}, [
		clearCheckingState,
		clearWheelNotice,
		commitSlice,
		dismissWheelOrInstall,
		refreshThemeSnap,
		releaseOverlayLock
	]);

	// Auto-dismiss Progress Ring after completion / error / cancellation.
	// Never stall the done checkmark circle on hover so it disappears right away.
	useEffect(() => {
		if (autoDismissTimerRef.current !== null) {
			window.clearTimeout(autoDismissTimerRef.current);
			autoDismissTimerRef.current = null;
		}
		if (
			!jobState ||
			jobState.status === "converting" ||
			jobState.status === "checking" ||
			jobState.status === "downloading" ||
			(ringHovered && jobState.status !== "done")
		) {
			return;
		}
		const delay = jobState.status === "done" ? 850 : 1200;
		const finishedId = jobState.jobId;
		autoDismissTimerRef.current = window.setTimeout(() => {
			autoDismissTimerRef.current = null;
			setJobState((prev) => (prev && prev.jobId === finishedId ? null : prev));
			if (activeJobIdRef.current === finishedId) {
				activeJobIdRef.current = null;
			}
		}, delay);
		return () => {
			if (autoDismissTimerRef.current !== null) {
				window.clearTimeout(autoDismissTimerRef.current);
				autoDismissTimerRef.current = null;
			}
		};
	}, [jobState?.jobId, jobState?.status, ringHovered]);

	const handleCancelJob = useCallback(() => {
		if (!jobState) return;
		const id = jobState.jobId;
		if (jobState.status === "downloading") {
			sessionGenRef.current += 1;
			setJobState((prev) =>
				prev && prev.jobId === id ? { ...prev, status: "cancelled", error: null } : prev
			);
			emitJobFinished(id, "cancelled", jobState.option, jobState.inputs, []);
		} else if (jobState.status === "converting") {
			if (jobState.cropGroupId) {
				cancelledCropGroupsRef.current.add(jobState.cropGroupId);
				if (cancelledCropGroupsRef.current.size > 64) {
					const oldestGroup = cancelledCropGroupsRef.current.values().next().value;
					if (oldestGroup !== undefined) cancelledCropGroupsRef.current.delete(oldestGroup);
				}
				activeCropGroupProgressRef.current = null;
			}
			cancelledJobIdsRef.current.add(id);
			if (cancelledJobIdsRef.current.size > 64) {
				const oldest = cancelledJobIdsRef.current.values().next().value;
				if (oldest !== undefined) cancelledJobIdsRef.current.delete(oldest);
			}
			invoke("converter_cancel", { jobId: id }).catch(() => {});
			setJobState((prev) =>
				prev && prev.jobId === id ? { ...prev, status: "cancelled", error: null } : prev
			);
			emitJobFinished(
				jobState.cropGroupId ?? id,
				"cancelled",
				jobState.option,
				jobState.inputs,
				[]
			);
		} else {
			setJobState(null);
			if (activeJobIdRef.current === id) {
				activeJobIdRef.current = null;
			}
		}
	}, [emitJobFinished, jobState]);

	const handleRevealOutput = useCallback(() => {
		if (!jobState || jobState.status !== "done") return;
		const target = jobState.outputs[0] ?? jobState.inputs[0];
		if (!target) return;
		revealItemInDir(target).catch(() => {
			const dirPath = parentDirectory(target);
			invoke("shelf_open", { path: dirPath }).catch(() => {});
		});
	}, [jobState]);

	const reportProgressBounds = useCallback(() => {
		const el = progressRingRef.current;
		if (!el) return;
		const rect = el.getBoundingClientRect();
		if (rect.width > 0 && rect.height > 0) {
			invoke("converter_set_progress_rect", {
				x: rect.left,
				y: rect.top,
				width: rect.width,
				height: rect.height
			}).catch(() => {});
		}
	}, []);

	const activeRingJob =
		!wheelSession && !cropSession && !installPrompt
			? checkingVisible && checkingJob
				? checkingJob
				: jobState
			: null;

	const progressRingShown = Boolean(activeRingJob && !suppressed);

	return {
		t,
		c,
		dir,
		wheelSession,
		cropSession,
		checkingJob,
		installPrompt,
		activeRingJob,
		progressRingShown,
		activeIndex,
		setActiveIndex,
		isCenterActive,
		setIsCenterActive,
		revealed,
		setRingHovered,
		viewportSize,
		themeSnap,
		currentSlices,
		actualMenuRadius,
		actualIconSize,
		hubDiameter,
		deadZoneRadius,
		centerPos,
		installCardRef,
		progressRingRef,
		lastPointerRef,
		onRegionInvalidateRef,
		dismissWheelOrInstall,
		flipSide,
		commitWheelAction,
		handleCropConfirm,
		handleCropCancel,
		handleConfirmInstall,
		handleCancelJob,
		handleRevealOutput,
		reportProgressBounds
	};
}
