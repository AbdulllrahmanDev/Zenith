import { StrictMode, useState, useEffect, useRef, useCallback, useLayoutEffect } from "react";
import { createRoot } from "react-dom/client";
import { motion, AnimatePresence } from "framer-motion";
import { listen, emit } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { useSettingsSync } from "./hooks/useSettingsSync";
import { useTrailingThrottle } from "./hooks/useTrailingThrottle";
import { getVersion } from "@tauri-apps/api/app";
import { reloadIfMirrorWasStale } from "./hooks/settingsMirror";
import { MixerIcon, SpeakerIcon } from "./icons";
import "./Overlay.css";
import { ConverterDonut, type ConverterPhase } from "./components/ConverterDonut";
import { EdgeSurface } from "./components/EdgeSurface";
import { RadialMenu } from "./components/RadialMenu";
import { LanguageProvider, useI18n } from "./i18n";
import { DEFAULT_WHEEL_CONFIG, DEFAULT_WORKSPACES, type RadialWheelConfig } from "./radial/types";
import { initTheme } from "./theme";
import { createRegionSender, measureElements, type RegionRect, type RegionSender } from "./windowRegion";

// ─── App Volume Mixer ───────────────────────────────────────────────────────

interface AudioSession {
	pid: number;
	name: string;
	process_path: string | null;
	volume: number;
	is_muted: boolean;
}

// Sliders can unmount or lose focus while a drag is in progress. Always drop
// their document listeners so an old slider cannot keep sending changes.
function useMouseSliderDrag(onMove: (clientY: number) => void, onEnd?: () => void) {
	const moveRef = useRef(onMove);
	const endRef = useRef(onEnd);
	const cleanupRef = useRef<(() => void) | null>(null);
	moveRef.current = onMove;
	endRef.current = onEnd;

	useEffect(() => () => cleanupRef.current?.(), []);

	return (clientY: number) => {
		cleanupRef.current?.();
		moveRef.current(clientY);
		const handleMove = (event: MouseEvent) => moveRef.current(event.clientY);
		const cleanup = () => {
			document.removeEventListener("mousemove", handleMove);
			document.removeEventListener("mouseup", cleanup);
			window.removeEventListener("blur", cleanup);
			cleanupRef.current = null;
			endRef.current?.();
		};
		cleanupRef.current = cleanup;
		document.addEventListener("mousemove", handleMove);
		document.addEventListener("mouseup", cleanup);
		window.addEventListener("blur", cleanup);
	};
}

function MixerTile({
	session,
	onVolumeChange,
	onMuteToggle,
	draggingRef
}: {
	session: AudioSession;
	onVolumeChange: (pid: number, volume: number) => void;
	onMuteToggle: (pid: number) => void;
	draggingRef: { current: number | null };
}) {
	const { t, dir } = useI18n();
	const [icon, setIcon] = useState<string | null>(null);
	const [showPercentage, setShowPercentage] = useState(false);
	const barRef = useRef<HTMLDivElement>(null);
	const percentageTimeoutRef = useRef<any>(null);
	const lastPercentageRef = useRef<number | null>(null);

	useEffect(() => {
		if (!session.process_path) return;
		let alive = true;
		invoke<string | null>("get_app_icon", {
			path: session.process_path,
			name: session.name,
			hwnd: null
		})
			.then((data) => {
				if (alive) setIcon(data);
			})
			.catch(() => {});
		return () => {
			alive = false;
		};
	}, [session.process_path, session.name]);

	const percentage = Math.round((session.is_muted ? 0 : session.volume) * 100);

	// Flash the percentage in place of the app logo while its volume changes,
	// matching the main notch's action button.
	useEffect(() => {
		const previous = lastPercentageRef.current;
		lastPercentageRef.current = percentage;
		if (previous === null || previous === percentage) return;
		setShowPercentage(true);
		if (percentageTimeoutRef.current) clearTimeout(percentageTimeoutRef.current);
		percentageTimeoutRef.current = setTimeout(() => setShowPercentage(false), 1200);
		return () => {
			if (percentageTimeoutRef.current) clearTimeout(percentageTimeoutRef.current);
		};
	}, [percentage]);

	const volumeFromY = (clientY: number) => {
		if (!barRef.current) return;
		const rect = barRef.current.getBoundingClientRect();
		const relativeY = rect.bottom - clientY;
		onVolumeChange(session.pid, Math.max(0, Math.min(1, relativeY / rect.height)));
	};
	const startDrag = useMouseSliderDrag(volumeFromY, () => {
		draggingRef.current = null;
	});

	const handleMouseDown = (e: React.MouseEvent) => {
		startDrag(e.clientY);
		draggingRef.current = session.pid;
	};

	return (
		<div className="volume-mixer-tile">
			<div
				ref={barRef}
				className="volume-mixer-bar"
				onMouseDown={handleMouseDown}
				onTouchStart={(e) => volumeFromY(e.touches[0].clientY)}
				title={`${session.name} — ${percentage}%`}
				style={{ cursor: "pointer" }}
			>
				<motion.div
					className="volume-mixer-fill"
					initial={false}
					animate={{ height: `${percentage}%` }}
					transition={{ type: "spring", stiffness: 300, damping: 35 }}
				/>
			</div>
			<button
				className={`volume-mixer-action ${session.is_muted ? "muted" : ""} ${
					showPercentage ? "showing-percent" : ""
				}`}
				onClick={() => onMuteToggle(session.pid)}
				title={session.is_muted ? t.overlayUi.unmute : t.overlayUi.mute}
				dir={dir}
			>
				{icon ? (
					<img src={icon} alt="" draggable={false} />
				) : (
					<span className="volume-mixer-action-fallback">
						{session.name.charAt(0).toUpperCase()}
					</span>
				)}
				<span className="volume-mixer-action-pct">{percentage}%</span>
			</button>
		</div>
	);
}

// ─── Volume Notch ───────────────────────────────────────────────────────────

// Mixer panel geometry. The expanded card grows with the number of apps (one
// narrow column each) up to a max, so a single app doesn't open a wide card.
// `MIXER_PANEL_PADDING` must match the horizontal padding on .volume-mixer-list.
const MIXER_COLUMN_WIDTH = 44;
const MIXER_COLUMN_GAP = 4;
const MIXER_PANEL_PADDING = 8;
const MIXER_MAX_COLUMNS = 4;
const MIXER_EMPTY_COLUMNS = 2;
// The widest the mixer panel gets, for the overlay's window region.
const MIXER_MAX_PANEL_WIDTH =
	MIXER_PANEL_PADDING * 2 +
	MIXER_MAX_COLUMNS * MIXER_COLUMN_WIDTH +
	(MIXER_MAX_COLUMNS - 1) * MIXER_COLUMN_GAP;
// A HUD card's size in CSS px before `zenith-scale`; the backend's edge
// hit-testing uses the same 42x196.
const HUD_CARD_WIDTH = 42;
const HUD_CARD_HEIGHT = 196;

// Last fetched session list, so reopening the mixer renders at the right width
// immediately instead of growing out of the empty-state width.
let lastKnownSessions: AudioSession[] = [];

function VolumeNotch({
	volume,
	isMuted,
	onVolumeChange,
	mixerExpanded,
	onMixerExpandedChange
}: {
	volume: number;
	isMuted: boolean;
	onVolumeChange: (vol: number) => void;
	mixerExpanded: boolean;
	onMixerExpandedChange: (expanded: boolean) => void;
}) {
	const { t, dir } = useI18n();
	const percentage = Math.round(volume * 100);
	const barRef = useRef<HTMLDivElement>(null);
	const shellRef = useRef<HTMLDivElement>(null);
	const draggingRef = useRef<number | null>(null);

	const [sessions, setSessions] = useState<AudioSession[]>(lastKnownSessions);
	const [sessionsLoaded, setSessionsLoaded] = useState(false);
	const [sessionsError, setSessionsError] = useState(false);
	const [showPercentage, setShowPercentage] = useState(false);
	const percentageTimeoutRef = useRef<any>(null);

	// Panel width follows the app count (empty state keeps room for the message).
	const mixerColumns =
		sessions.length === 0 ? MIXER_EMPTY_COLUMNS : Math.min(sessions.length, MIXER_MAX_COLUMNS);
	const mixerPanelWidth =
		MIXER_PANEL_PADDING * 2 +
		mixerColumns * MIXER_COLUMN_WIDTH +
		(mixerColumns - 1) * MIXER_COLUMN_GAP;

	// Flash the percentage in place of the icon whenever the volume changes.
	useEffect(() => {
		setShowPercentage(true);
		if (percentageTimeoutRef.current) clearTimeout(percentageTimeoutRef.current);
		percentageTimeoutRef.current = setTimeout(() => setShowPercentage(false), 1200);
		return () => {
			if (percentageTimeoutRef.current) clearTimeout(percentageTimeoutRef.current);
		};
	}, [volume]);

	// A slider drag can end anywhere (including outside the panel); clear the
	// drag marker globally so the polling refresh stops preserving its local value.
	useEffect(() => {
		const clearDrag = () => {
			draggingRef.current = null;
		};
		window.addEventListener("pointerup", clearDrag);
		window.addEventListener("pointercancel", clearDrag);
		return () => {
			window.removeEventListener("pointerup", clearDrag);
			window.removeEventListener("pointercancel", clearDrag);
		};
	}, []);

	const refreshSessions = useCallback(() => {
		invoke<AudioSession[]>("get_audio_sessions")
			.then((list) => {
				lastKnownSessions = list;
				setSessions((prev) => {
					const prevByPid = new Map(prev.map((s) => [s.pid, s]));
					return list.map((session) => {
						if (draggingRef.current === session.pid) {
							const local = prevByPid.get(session.pid);
							if (local) {
								return { ...session, volume: local.volume, is_muted: local.is_muted };
							}
						}
						return session;
					});
				});
				setSessionsLoaded(true);
				setSessionsError(false);
			})
			.catch(() => {
				setSessionsLoaded(true);
				setSessionsError(true);
			});
	}, []);

	useEffect(() => {
		if (!mixerExpanded) return;
		refreshSessions();
		const interval = setInterval(refreshSessions, 2000);
		return () => clearInterval(interval);
	}, [mixerExpanded, refreshSessions]);

	// Report the shell bounds (notch + expanded panel) so the mouse hook keeps
	// the whole card clickable and closes it as soon as the cursor leaves.
	const expandedRef = useRef(mixerExpanded);
	useEffect(() => {
		expandedRef.current = mixerExpanded;
	}, [mixerExpanded]);

	const reportPanelBounds = useCallback(() => {
		if (!expandedRef.current) return;
		const el = shellRef.current;
		if (!el) return;
		const rect = el.getBoundingClientRect();
		invoke("set_volume_mixer_rect", {
			x: rect.x,
			y: rect.y,
			width: rect.width,
			height: rect.height
		}).catch(() => {});
	}, []);

	useLayoutEffect(() => {
		if (!mixerExpanded) return;
		reportPanelBounds();
		const el = shellRef.current;
		const observer = el ? new ResizeObserver(reportPanelBounds) : null;
		if (el && observer) observer.observe(el);
		return () => {
			observer?.disconnect();
			invoke("clear_volume_mixer_rect").catch(() => {});
		};
	}, [mixerExpanded, reportPanelBounds]);

	// Slider drags fire many times per second. Coalesce into one backend call
	// per ~60ms and always flush the final value, so releasing quickly doesn't
	// leave the backend (and the next poll) snapped back to a stale volume.
	const pendingAppVolumes = useRef<Map<number, number>>(new Map());
	const appVolumeFlushRef = useRef<any>(null);

	const flushAppVolumes = useCallback(() => {
		appVolumeFlushRef.current = null;
		const pending = pendingAppVolumes.current;
		pendingAppVolumes.current = new Map();
		pending.forEach((volume, pid) => {
			invoke("set_app_volume", { pid, volume }).catch(() => {});
		});
	}, []);

	const handleAppVolumeChange = useCallback(
		(pid: number, newVol: number) => {
			setSessions((prev) =>
				prev.map((s) =>
					s.pid === pid ? { ...s, volume: newVol, is_muted: newVol === 0 ? s.is_muted : false } : s
				)
			);
			pendingAppVolumes.current.set(pid, newVol);
			if (appVolumeFlushRef.current === null) {
				appVolumeFlushRef.current = setTimeout(flushAppVolumes, 60);
			}
		},
		[flushAppVolumes]
	);

	// Send anything still queued when the panel goes away.
	useEffect(
		() => () => {
			if (appVolumeFlushRef.current !== null) {
				clearTimeout(appVolumeFlushRef.current);
				flushAppVolumes();
			}
		},
		[flushAppVolumes]
	);

	const handleAppMuteToggle = useCallback(
		(pid: number) => {
			const session = sessions.find((s) => s.pid === pid);
			const muted = !(session?.is_muted ?? false);
			setSessions((prev) => prev.map((s) => (s.pid === pid ? { ...s, is_muted: muted } : s)));
			invoke("set_app_mute", { pid, muted }).catch(() => {});
		},
		[sessions]
	);

	const handleBarInteraction = (e: React.MouseEvent | React.TouchEvent) => {
		if (!barRef.current) return;
		const rect = barRef.current.getBoundingClientRect();
		const clientY = "touches" in e ? e.touches[0].clientY : e.clientY;
		const relativeY = rect.bottom - clientY;
		const newVolume = Math.max(0, Math.min(1, relativeY / rect.height));
		onVolumeChange(newVolume);
	};

	const startDrag = useMouseSliderDrag((clientY) => {
			if (!barRef.current) return;
			const rect = barRef.current.getBoundingClientRect();
			const relativeY = rect.bottom - clientY;
			const newVolume = Math.max(0, Math.min(1, relativeY / rect.height));
			onVolumeChange(newVolume);
	});
	const handleMouseDown = (e: React.MouseEvent) => {
		startDrag(e.clientY);
	};

	return (
		<motion.div
			className="volume-notch-wrapper"
			style={{ transformOrigin: "left center" }}
			initial={{ scaleX: 0, scaleY: 0.5, opacity: 0, filter: "blur(12px)", y: "-50%" }}
			animate={{ scaleX: 1, scaleY: 1, opacity: 1, filter: "blur(0px)", y: "-50%" }}
			exit={
				mixerExpanded
					? {
							// Retract the expanded card as one surface. Scaling X would
							// squash the app list into the edge.
							x: -64,
							opacity: 0,
							filter: "blur(8px)",
							y: "-50%",
							transition: { duration: 0.22, ease: [0.32, 0.72, 0, 1] }
						}
					: {
							scaleX: 0,
							scaleY: 0.8,
							opacity: 0,
							filter: "blur(12px)",
							y: "-50%",
							transition: { duration: 0.2, ease: [0.32, 0.72, 0, 1] }
						}
			}
			transition={{ type: "spring", stiffness: 450, damping: 25, mass: 0.7 }}
		>
			<EdgeSurface edge="left" />
			<motion.div
				ref={shellRef}
				className="volume-notch"
				animate={{ width: mixerExpanded ? 42 + mixerPanelWidth : 42 }}
				transition={{ type: "spring", bounce: 0, duration: 0.35 }}
				onAnimationComplete={reportPanelBounds}
			>
				<motion.div
					className="volume-notch-content-group"
					initial={{ opacity: 0, x: -10 }}
					animate={{ opacity: 1, x: 0 }}
					exit={{ opacity: 0, x: -5, transition: { duration: 0.15 } }}
					transition={{ delay: 0.05, duration: 0.2, ease: "easeOut" }}
				>
					<div
						ref={barRef}
						className="volume-notch-bar"
						onMouseDown={handleMouseDown}
						onTouchStart={handleBarInteraction}
						style={{ cursor: "pointer" }}
					>
						<motion.div
							className="volume-notch-fill"
							initial={false}
							animate={{ height: isMuted ? "0%" : `${percentage}%` }}
							transition={{ type: "spring", stiffness: 300, damping: 35 }}
						/>
					</div>
					<button
						className={`volume-notch-action ${mixerExpanded ? "active" : ""} ${
							showPercentage ? "showing-percent" : ""
						}`}
						onClick={(e) => {
							e.stopPropagation();
							onMixerExpandedChange(!mixerExpanded);
						}}
						title={t.overlayUi.appVolumeMixer}
					>
						<span className="volume-notch-action-icon">
							<SpeakerIcon size={16} muted={isMuted} />
						</span>
						<span className="volume-notch-action-mixer">
							<MixerIcon size={16} />
						</span>
						<span className="volume-notch-action-percent">{isMuted ? "0%" : `${percentage}%`}</span>
					</button>
				</motion.div>

				<AnimatePresence>
					{mixerExpanded && (
						<motion.div
							className="volume-mixer-panel"
							style={{ width: mixerPanelWidth }}
							initial={{ opacity: 0 }}
							animate={{ opacity: 1 }}
							exit={{
								opacity: 0,
								x: -18,
								transition: {
									x: { duration: 0.28, ease: [0.32, 0.72, 0, 1] },
									opacity: { duration: 0.18, delay: 0.1 }
								}
							}}
						>
							<div
								className="volume-mixer-list"
								style={{ gridTemplateColumns: `repeat(${mixerColumns}, 1fr)` }}
							>
								{sessions.length === 0 ? (
									<div className="volume-mixer-empty" dir={dir}>
										{!sessionsLoaded
											? t.overlayUi.mixerLoading
											: sessionsError
												? t.overlayUi.mixerError
												: t.overlayUi.mixerEmpty}
									</div>
								) : (
									sessions.map((session) => (
										<MixerTile
											key={session.pid}
											session={session}
											onVolumeChange={handleAppVolumeChange}
											onMuteToggle={handleAppMuteToggle}
											draggingRef={draggingRef}
										/>
									))
								)}
							</div>
						</motion.div>
					)}
				</AnimatePresence>
			</motion.div>
		</motion.div>
	);
}

// ─── Brightness Notch ───────────────────────────────────────────────────────

const SunIcon = ({ brightness }: { brightness: number }) => (
	<motion.div
		className="brightness-icon-container"
		animate={{ rotate: (brightness / 100) * 180 }}
		transition={{ type: "spring", stiffness: 200, damping: 25 }}
	>
		<svg width="20" height="20" viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg">
			<circle cx="12" cy="12" r="5" stroke="currentColor" strokeWidth="2.5" />
			<path
				d="M12 2V4M12 20V22M4.93 4.93L6.34 6.34M17.66 17.66L19.07 19.07M2 12H4M20 12H22M4.93 19.07L6.34 17.66M17.66 6.34L19.07 4.93"
				stroke="currentColor"
				strokeWidth="2.5"
				strokeLinecap="round"
			/>
		</svg>
	</motion.div>
);

function BrightnessNotch({
	brightness,
	onBrightnessChange
}: {
	brightness: number;
	onBrightnessChange: (val: number) => void;
}) {
	const barRef = useRef<HTMLDivElement>(null);

	const handleBarInteraction = (e: React.MouseEvent | React.TouchEvent) => {
		if (!barRef.current) return;
		const rect = barRef.current.getBoundingClientRect();
		const clientY = "touches" in e ? e.touches[0].clientY : e.clientY;
		const relativeY = rect.bottom - clientY;
		const newBrightness = Math.max(0, Math.min(100, (relativeY / rect.height) * 100));
		onBrightnessChange(newBrightness);
	};

	const startDrag = useMouseSliderDrag((clientY) => {
			if (!barRef.current) return;
			const rect = barRef.current.getBoundingClientRect();
			const relativeY = rect.bottom - clientY;
			const newBrightness = Math.max(0, Math.min(100, (relativeY / rect.height) * 100));
			onBrightnessChange(newBrightness);
	});
	const handleMouseDown = (e: React.MouseEvent) => {
		startDrag(e.clientY);
	};

	return (
		<motion.div
			className="brightness-notch-wrapper"
			style={{ transformOrigin: "right center" }}
			initial={{ scaleX: 0, scaleY: 0.5, opacity: 0, filter: "blur(12px)", y: "-50%" }}
			animate={{ scaleX: 1, scaleY: 1, opacity: 1, filter: "blur(0px)", y: "-50%" }}
			exit={{
				scaleX: 0,
				scaleY: 0.8,
				opacity: 0,
				filter: "blur(12px)",
				y: "-50%",
				transition: { duration: 0.2, ease: [0.32, 0.72, 0, 1] }
			}}
			transition={{ type: "spring", stiffness: 450, damping: 25, mass: 0.7 }}
		>
			<div className="brightness-notch">
				<EdgeSurface edge="right" />
				<motion.div
					className="brightness-notch-content-group"
					initial={{ opacity: 0, x: 10 }}
					animate={{ opacity: 1, x: 0 }}
					exit={{ opacity: 0, x: 5, transition: { duration: 0.15 } }}
					transition={{ delay: 0.05, duration: 0.2, ease: "easeOut" }}
				>
					<div
						ref={barRef}
						className="brightness-notch-bar"
						onMouseDown={handleMouseDown}
						onTouchStart={handleBarInteraction}
						style={{ cursor: "pointer" }}
					>
						<motion.div
							className="brightness-notch-fill"
							initial={false}
							animate={{ height: `${brightness}%` }}
							transition={{ type: "spring", stiffness: 300, damping: 35 }}
						/>
					</div>
					<div className="brightness-notch-icon">
						<SunIcon brightness={brightness} />
					</div>
				</motion.div>
			</div>
		</motion.div>
	);
}

// ─── Main Overlay Component ─────────────────────────────────────────────────

function OverlayApp() {
	const { t, dir } = useI18n();
	useEffect(() => {
		return initTheme();
	}, []);

	type Mode = "idle" | "volume" | "brightness" | "splash" | "updating" | "radial" | "converter";
	const [mode, setMode] = useState<Mode>("idle");
	const [updateStatus, setUpdateStatus] = useState<string>("checking");
	const [updateProgress, setUpdateProgress] = useState(0);

	// Mouse Radial Menu State
	const [radialPosition, setRadialPosition] = useState<{
		x: number;
		y: number;
		width?: number;
		height?: number;
	}>({ x: 0, y: 0 });
	const [mouseRadialEnabled, setMouseRadialEnabled] = useState(
		() => localStorage.getItem("zenith-mouse-radial-enabled") !== "false"
	);
	const [mouseTriggerMode, setMouseTriggerMode] = useState<"hold" | "click">(
		() => (localStorage.getItem("zenith-mouse-trigger-mode") === "click" ? "click" : "hold")
	);
	const [mousePlacement, setMousePlacement] = useState<"cursor" | "center">(
		() => (localStorage.getItem("zenith-mouse-placement") === "center" ? "center" : "cursor")
	);
	const [mouseSelectionMode, setMouseSelectionMode] = useState<"area" | "cursor">(
		() => (localStorage.getItem("zenith-mouse-selection-mode") === "cursor" ? "cursor" : "area")
	);
	const [mouseAreaWedges, setMouseAreaWedges] = useState(
		() => localStorage.getItem("zenith-mouse-area-wedges") !== "false"
	);
	const [mouseInstantActivate, setMouseInstantActivate] = useState<"off" | "dwell">(
		() => (localStorage.getItem("zenith-mouse-instant-activate") === "dwell" ? "dwell" : "off")
	);
	const [mouseInstantDwellMs, setMouseInstantDwellMs] = useState(
		() => parseInt(localStorage.getItem("zenith-mouse-instant-dwell-ms") || "220", 10)
	);
	const [mouseInstantSensitivity, setMouseInstantSensitivity] = useState<"low" | "medium" | "high">(
		() => {
			const s = localStorage.getItem("zenith-mouse-instant-sensitivity");
			return s === "low" || s === "high" ? s : "medium";
		}
	);
	const [mouseNumberLaunch, setMouseNumberLaunch] = useState(
		() => localStorage.getItem("zenith-mouse-number-launch") !== "false"
	);
	const [mouseNumberLabels, setMouseNumberLabels] = useState(
		() => localStorage.getItem("zenith-mouse-number-labels") !== "false"
	);
	const [mouseWorkspacePeek, setMouseWorkspacePeek] = useState(
		() => localStorage.getItem("zenith-mouse-workspace-peek") !== "false"
	);
	const [mouseWorkspacePeekStyle, setMouseWorkspacePeekStyle] = useState<"fan" | "ring">(
		() => (localStorage.getItem("zenith-mouse-workspace-peek-style") === "ring" ? "ring" : "fan")
	);
	const [mouseWorkspacePeekDelayMs, setMouseWorkspacePeekDelayMs] = useState(
		() => parseInt(localStorage.getItem("zenith-mouse-workspace-peek-delay-ms") || "220", 10)
	);
	const [mouseSoundEnabled, setMouseSoundEnabled] = useState(
		() => localStorage.getItem("zenith-mouse-sound-enabled") !== "false"
	);
	const [mouseSoundVolume, setMouseSoundVolume] = useState(
		() => parseInt(localStorage.getItem("zenith-mouse-sound-volume") || "70", 10)
	);
	const [mouseWorkspacesJson, setMouseWorkspacesJson] = useState<string>(
		() => localStorage.getItem("zenith-mouse-workspaces") || JSON.stringify(DEFAULT_WORKSPACES)
	);
	const [mouseActiveWorkspaceId, setMouseActiveWorkspaceId] = useState<string>(
		() => localStorage.getItem("zenith-mouse-active-workspace") || "main"
	);
	const [mouseWheelConfig, setMouseWheelConfig] = useState<RadialWheelConfig>(() => ({
		menuRadius: parseInt(
			localStorage.getItem("zenith-mouse-menu-radius") || String(DEFAULT_WHEEL_CONFIG.menuRadius),
			10
		),
		iconSize: parseInt(
			localStorage.getItem("zenith-mouse-icon-size") || String(DEFAULT_WHEEL_CONFIG.iconSize),
			10
		),
		appSpacing: parseInt(
			localStorage.getItem("zenith-mouse-app-spacing") || String(DEFAULT_WHEEL_CONFIG.appSpacing),
			10
		),
		backdropOpacity: parseFloat(
			localStorage.getItem("zenith-mouse-backdrop-opacity") ||
				String(DEFAULT_WHEEL_CONFIG.backdropOpacity)
		),
		hoverColor:
			localStorage.getItem("zenith-mouse-hover-color") || DEFAULT_WHEEL_CONFIG.hoverColor,
		activationThreshold: parseInt(
			localStorage.getItem("zenith-mouse-activation-threshold") ||
				String(DEFAULT_WHEEL_CONFIG.activationThreshold),
			10
		),
		showLabels: localStorage.getItem("zenith-mouse-show-labels") !== "false",
		alwaysShowAppLabels: localStorage.getItem("zenith-mouse-always-show-labels") === "true",
		showWorkspacePill: localStorage.getItem("zenith-mouse-show-workspace-pill") !== "false",
		openSoundId:
			(localStorage.getItem("zenith-mouse-open-sound") as RadialWheelConfig["openSoundId"]) ||
			DEFAULT_WHEEL_CONFIG.openSoundId,
		hoverSoundId:
			(localStorage.getItem("zenith-mouse-hover-sound") as RadialWheelConfig["hoverSoundId"]) ||
			DEFAULT_WHEEL_CONFIG.hoverSoundId
	}));

	// Volume state
	const [volume, setVolume] = useState(0.5);
	const [isMuted, setIsMuted] = useState(false);
	const [mixerExpanded, setMixerExpanded] = useState(false);
	const [volumeOverlayEnabled, setVolumeOverlayEnabled] = useState(
		() => localStorage.getItem("zenith-volume-overlay-enabled") !== "false"
	);
	const [volumeEdgeEnabled, setVolumeEdgeEnabled] = useState(
		() => localStorage.getItem("zenith-volume-edge-enabled") !== "false"
	);

	// Brightness state
	const [brightness, setBrightness] = useState(50);
	const [brightnessOverlayEnabled, setBrightnessOverlayEnabled] = useState(
		() => localStorage.getItem("zenith-brightness-overlay-enabled") !== "false"
	);
	const [brightnessEdgeEnabled, setBrightnessEdgeEnabled] = useState(
		() => localStorage.getItem("zenith-brightness-edge-enabled") !== "false"
	);

	// Shared state
	const [scale, setScale] = useState(() =>
		parseFloat(localStorage.getItem("zenith-scale") || "1.0")
	);
	const timeoutRef = useRef<any>(null);
	const hideWindowTimeoutRef = useRef<any>(null);
	const splashActiveRef = useRef(false);
	const mixerExpandedRef = useRef(false);

	// Converter overlay state (donut + install card lock HUDs until dismissed/started)
	const [converterEnabled, setConverterEnabled] = useState(
		() => localStorage.getItem("zenith-converter-enabled") !== "false"
	);
	const [converterBrowserDrag, setConverterBrowserDrag] = useState(
		() => localStorage.getItem("zenith-converter-browser-drag") !== "false"
	);
	const [converterOutputMode, setConverterOutputMode] = useState<"next-to-source" | "folder">(() =>
		localStorage.getItem("zenith-converter-output-mode") === "folder"
			? "folder"
			: "next-to-source"
	);
	const [converterOutputFolder, setConverterOutputFolder] = useState(
		() => localStorage.getItem("zenith-converter-output-folder") || ""
	);
	const [converterPhase, setConverterPhase] = useState<ConverterPhase>("idle");
	const converterLockRef = useRef(false);
	const converterForceRegionRef = useRef(false);

	const resetHideTimeout = useCallback(() => {
		// Keep the notch pinned while the mixer panel is open; it closes on
		// mouse leave via the edge-hover timeout instead.
		if (mixerExpandedRef.current) return;
		if (timeoutRef.current) clearTimeout(timeoutRef.current);
		timeoutRef.current = setTimeout(() => {
			if (!splashActiveRef.current) {
				setMode((prev) => (prev === "volume" || prev === "brightness" ? "idle" : prev));
			}
		}, 2000);
	}, []);

	// Load scale and radial settings from backend
	useEffect(() => {
		invoke("load_settings")
			.then(async (settings: any) => {
				if (await reloadIfMirrorWasStale(settings)) return;
				if (!settings) return;
				if (settings["zenith-scale"] !== undefined) {
					setScale(parseFloat(settings["zenith-scale"]));
				}
				if (settings["zenith-brightness-overlay-enabled"] !== undefined) {
					setBrightnessOverlayEnabled(String(settings["zenith-brightness-overlay-enabled"]) === "true");
				}
				if (settings["zenith-brightness-edge-enabled"] !== undefined) {
					setBrightnessEdgeEnabled(String(settings["zenith-brightness-edge-enabled"]) !== "false");
				}
				if (settings["zenith-volume-overlay-enabled"] !== undefined) {
					setVolumeOverlayEnabled(String(settings["zenith-volume-overlay-enabled"]) === "true");
				}
				if (settings["zenith-volume-edge-enabled"] !== undefined) {
					setVolumeEdgeEnabled(String(settings["zenith-volume-edge-enabled"]) !== "false");
				}
				if (settings["zenith-mouse-radial-enabled"] !== undefined) {
					setMouseRadialEnabled(settings["zenith-mouse-radial-enabled"] !== "false");
				}
				if (settings["zenith-mouse-trigger-mode"] !== undefined) {
					setMouseTriggerMode(settings["zenith-mouse-trigger-mode"] === "click" ? "click" : "hold");
				}
				if (settings["zenith-mouse-placement"] !== undefined) {
					setMousePlacement(settings["zenith-mouse-placement"] === "center" ? "center" : "cursor");
				}
				if (settings["zenith-mouse-selection-mode"] !== undefined) {
					setMouseSelectionMode(settings["zenith-mouse-selection-mode"] === "cursor" ? "cursor" : "area");
				}
				if (settings["zenith-mouse-area-wedges"] !== undefined) {
					setMouseAreaWedges(settings["zenith-mouse-area-wedges"] !== "false");
				}
				if (settings["zenith-mouse-instant-activate"] !== undefined) {
					setMouseInstantActivate(settings["zenith-mouse-instant-activate"] === "dwell" ? "dwell" : "off");
				}
				if (settings["zenith-mouse-instant-dwell-ms"] !== undefined) {
					setMouseInstantDwellMs(parseInt(settings["zenith-mouse-instant-dwell-ms"], 10) || 220);
				}
				if (settings["zenith-mouse-instant-sensitivity"] !== undefined) {
					const s = settings["zenith-mouse-instant-sensitivity"];
					setMouseInstantSensitivity(s === "low" || s === "high" ? s : "medium");
				}
				if (settings["zenith-mouse-number-launch"] !== undefined) {
					setMouseNumberLaunch(settings["zenith-mouse-number-launch"] !== "false");
				}
				if (settings["zenith-mouse-number-labels"] !== undefined) {
					setMouseNumberLabels(settings["zenith-mouse-number-labels"] !== "false");
				}
				if (settings["zenith-mouse-workspace-peek"] !== undefined) {
					setMouseWorkspacePeek(settings["zenith-mouse-workspace-peek"] !== "false");
				}
				if (settings["zenith-mouse-workspace-peek-style"] !== undefined) {
					setMouseWorkspacePeekStyle(settings["zenith-mouse-workspace-peek-style"] === "ring" ? "ring" : "fan");
				}
				if (settings["zenith-mouse-workspace-peek-delay-ms"] !== undefined) {
					setMouseWorkspacePeekDelayMs(parseInt(settings["zenith-mouse-workspace-peek-delay-ms"], 10) || 220);
				}
				if (settings["zenith-mouse-sound-enabled"] !== undefined) {
					setMouseSoundEnabled(settings["zenith-mouse-sound-enabled"] !== "false");
				}
				if (settings["zenith-mouse-sound-volume"] !== undefined) {
					setMouseSoundVolume(parseInt(settings["zenith-mouse-sound-volume"], 10) || 70);
				}
				if (typeof settings["zenith-mouse-workspaces"] === "string") {
					setMouseWorkspacesJson(settings["zenith-mouse-workspaces"]);
				}
				if (typeof settings["zenith-mouse-active-workspace"] === "string") {
					setMouseActiveWorkspaceId(settings["zenith-mouse-active-workspace"]);
				}
				setMouseWheelConfig((prev) => ({
					...prev,
					...(settings["zenith-mouse-menu-radius"] !== undefined
						? { menuRadius: parseInt(settings["zenith-mouse-menu-radius"], 10) || prev.menuRadius }
						: null),
					...(settings["zenith-mouse-icon-size"] !== undefined
						? { iconSize: parseInt(settings["zenith-mouse-icon-size"], 10) || prev.iconSize }
						: null),
					...(settings["zenith-mouse-app-spacing"] !== undefined
						? { appSpacing: parseInt(settings["zenith-mouse-app-spacing"], 10) || prev.appSpacing }
						: null),
					...(settings["zenith-mouse-backdrop-opacity"] !== undefined
						? { backdropOpacity: parseFloat(settings["zenith-mouse-backdrop-opacity"]) }
						: null),
					...(settings["zenith-mouse-hover-color"] !== undefined
						? { hoverColor: settings["zenith-mouse-hover-color"] }
						: null),
					...(settings["zenith-mouse-activation-threshold"] !== undefined
						? {
								activationThreshold:
									parseInt(settings["zenith-mouse-activation-threshold"], 10) ||
									prev.activationThreshold
							}
						: null),
					...(settings["zenith-mouse-show-labels"] !== undefined
						? { showLabels: settings["zenith-mouse-show-labels"] !== "false" }
						: null),
					...(settings["zenith-mouse-always-show-labels"] !== undefined
						? { alwaysShowAppLabels: settings["zenith-mouse-always-show-labels"] === "true" }
						: null),
					...(settings["zenith-mouse-show-workspace-pill"] !== undefined
						? { showWorkspacePill: settings["zenith-mouse-show-workspace-pill"] !== "false" }
						: null),
					...(settings["zenith-mouse-open-sound"] !== undefined
						? { openSoundId: settings["zenith-mouse-open-sound"] }
						: null),
					...(settings["zenith-mouse-hover-sound"] !== undefined
						? { hoverSoundId: settings["zenith-mouse-hover-sound"] }
						: null)
				}));
				if (settings["zenith-converter-enabled"] !== undefined) {
					setConverterEnabled(settings["zenith-converter-enabled"] !== "false");
				}
				if (settings["zenith-converter-browser-drag"] !== undefined) {
					setConverterBrowserDrag(settings["zenith-converter-browser-drag"] !== "false");
				}
				if (settings["zenith-converter-output-mode"] !== undefined) {
					setConverterOutputMode(
						settings["zenith-converter-output-mode"] === "folder" ? "folder" : "next-to-source"
					);
				}
				if (typeof settings["zenith-converter-output-folder"] === "string") {
					setConverterOutputFolder(settings["zenith-converter-output-folder"]);
				}
			})
			.catch(console.error);
	}, []);

	// Seed the HUD with the live system volume; the system worker's only
	// startup event fires before this webview can register listeners.
	useEffect(() => {
		invoke<{ volume: number; is_muted: boolean }>("get_volume_state")
			.then((state) => {
				setVolume(state.volume);
				setIsMuted(state.is_muted);
			})
			.catch(() => {});
	}, []);

	// ── Splash Detection ──
	useEffect(() => {
		const firstRun = localStorage.getItem("zenith-first-run") === null;
		const storedVersion = localStorage.getItem("zenith-app-version");

		const showSplash = (version?: string) => {
			splashActiveRef.current = true;
			setMode("splash");
			invoke("set_splash_fullscreen", { fullscreen: true });
			if (version) localStorage.setItem("zenith-app-version", version);
			setTimeout(() => emit("splash-done"), 2800);
		};

		// First run or old version without version key — splash immediately
		if (firstRun || storedVersion === null) {
			showSplash();
			// Still try to store the version in the background
			getVersion()
				.then((v) => localStorage.setItem("zenith-app-version", v))
				.catch(() => {});
			return;
		}

		// Has version key — check if it matches
		getVersion()
			.then((currentVersion) => {
				if (storedVersion !== currentVersion) {
					showSplash(currentVersion);
				} else {
					emit("splash-done");
				}
			})
			.catch(() => {
				// Version check failed — let Zenith start
				emit("splash-done");
			});
	}, []);

	const onSplashComplete = useCallback(() => {
		localStorage.setItem("zenith-first-run", "done");
		setTimeout(() => {
			splashActiveRef.current = false;
			setMode("idle");
			invoke("set_splash_fullscreen", { fullscreen: false });
		}, 300);
	}, []);

	const volumeOverlayEnabledRef = useRef(volumeOverlayEnabled);
	volumeOverlayEnabledRef.current = volumeOverlayEnabled;
	const volumeEdgeEnabledRef = useRef(volumeEdgeEnabled);
	volumeEdgeEnabledRef.current = volumeEdgeEnabled;
	const brightnessOverlayEnabledRef = useRef(brightnessOverlayEnabled);
	brightnessOverlayEnabledRef.current = brightnessOverlayEnabled;
	const brightnessEdgeEnabledRef = useRef(brightnessEdgeEnabled);
	brightnessEdgeEnabledRef.current = brightnessEdgeEnabled;
	const mouseRadialEnabledRef = useRef(mouseRadialEnabled);
	mouseRadialEnabledRef.current = mouseRadialEnabled;

	// ── Event Listeners ──
	useEffect(() => {
		let disposed = false;
		const unlisteners: Array<() => void> = [];
		const track = (promise: Promise<() => void>) => {
			promise
				.then((fn) => {
					if (disposed) fn();
					else unlisteners.push(fn);
				})
				.catch(() => {});
		};

		const preventContext = (e: MouseEvent) => e.preventDefault();
		document.addEventListener("contextmenu", preventContext);

		track(
			listen("volume-change", (event: any) => {
				if (splashActiveRef.current || converterLockRef.current || !volumeOverlayEnabledRef.current) return;
				invoke("hide_native_osd");
				const { volume: newVolume, is_muted } = event.payload;
				setVolume(newVolume);
				setIsMuted(is_muted);
				setMode("volume");
				resetHideTimeout();
			})
		);

		track(
			listen<boolean>("volume-edge-hover", (event) => {
				if (
					splashActiveRef.current ||
					converterLockRef.current ||
					!volumeOverlayEnabledRef.current ||
					!volumeEdgeEnabledRef.current
				) {
					return;
				}
				if (event.payload) {
					setMode("volume");
					if (timeoutRef.current) clearTimeout(timeoutRef.current);
				} else {
					if (timeoutRef.current) clearTimeout(timeoutRef.current);
					timeoutRef.current = setTimeout(
						() => setMode((prev) => (prev === "volume" ? "idle" : prev)),
						mixerExpandedRef.current ? 700 : 1500
					);
				}
			})
		);

		track(
			listen("brightness-change", (event: any) => {
				if (splashActiveRef.current || converterLockRef.current || !brightnessOverlayEnabledRef.current) return;
				invoke("hide_native_osd");
				const { brightness: newBrightness } = event.payload;
				setBrightness(newBrightness);
				setMode("brightness");
				resetHideTimeout();
			})
		);

		track(
			listen<boolean>("brightness-edge-hover", (event) => {
				if (
					splashActiveRef.current ||
					converterLockRef.current ||
					!brightnessOverlayEnabledRef.current ||
					!brightnessEdgeEnabledRef.current
				) {
					return;
				}
				if (event.payload) {
					setMode("brightness");
					if (timeoutRef.current) clearTimeout(timeoutRef.current);
				} else {
					if (timeoutRef.current) clearTimeout(timeoutRef.current);
					timeoutRef.current = setTimeout(
						() => setMode((prev) => (prev === "brightness" ? "idle" : prev)),
						1500
					);
				}
			})
		);

		track(
			listen<{ status: string; progress?: number }>("auto-update-status", (event) => {
				const { status, progress } = event.payload;
				setUpdateStatus(status);
				if (progress !== undefined) setUpdateProgress(progress);

				if (status === "checking" || status === "downloading" || status === "installing") {
					if (!splashActiveRef.current) {
						splashActiveRef.current = true;
						setMode("updating");
						invoke("set_splash_fullscreen", { fullscreen: true });
					}
				} else if (status === "done") {
					if (splashActiveRef.current) {
						splashActiveRef.current = false;
						setMode("idle");
						invoke("set_splash_fullscreen", { fullscreen: false });
					}
				}
			})
		);

		track(
			listen<{ x: number; y: number; width?: number; height?: number }>("radial-open", (event) => {
				if (splashActiveRef.current || !mouseRadialEnabledRef.current) return;
				converterLockRef.current = false;
				if (timeoutRef.current) {
					clearTimeout(timeoutRef.current);
					timeoutRef.current = null;
				}
				setRadialPosition({
					x: event.payload.x,
					y: event.payload.y,
					width: event.payload.width,
					height: event.payload.height
				});
				setMode("radial");
			})
		);

		track(
			listen("radial-close", () => {
				setMode((prev) => (prev === "radial" ? "idle" : prev));
				if (hideWindowTimeoutRef.current) {
					clearTimeout(hideWindowTimeoutRef.current);
					hideWindowTimeoutRef.current = null;
				}
			})
		);

		return () => {
			disposed = true;
			for (const unlisten of unlisteners) unlisten();
			document.removeEventListener("contextmenu", preventContext);
		};
	}, [resetHideTimeout]);

	useSettingsSync({
		"zenith-volume-overlay-enabled": setVolumeOverlayEnabled,
		"zenith-volume-edge-enabled": setVolumeEdgeEnabled,
		"zenith-brightness-overlay-enabled": setBrightnessOverlayEnabled,
		"zenith-brightness-edge-enabled": setBrightnessEdgeEnabled,
		"zenith-scale": setScale,
		"zenith-mouse-radial-enabled": setMouseRadialEnabled,
		"zenith-mouse-trigger-mode": (v: unknown) => setMouseTriggerMode(v === "click" ? "click" : "hold"),
		"zenith-mouse-placement": (v: unknown) => setMousePlacement(v === "center" ? "center" : "cursor"),
		"zenith-mouse-selection-mode": (v: unknown) => setMouseSelectionMode(v === "cursor" ? "cursor" : "area"),
		"zenith-mouse-area-wedges": setMouseAreaWedges,
		"zenith-mouse-instant-activate": (v: unknown) => setMouseInstantActivate(v === "dwell" ? "dwell" : "off"),
		"zenith-mouse-instant-dwell-ms": setMouseInstantDwellMs,
		"zenith-mouse-instant-sensitivity": (v: unknown) =>
			setMouseInstantSensitivity(v === "low" || v === "high" ? v : "medium"),
		"zenith-mouse-number-launch": setMouseNumberLaunch,
		"zenith-mouse-number-labels": setMouseNumberLabels,
		"zenith-mouse-workspace-peek": setMouseWorkspacePeek,
		"zenith-mouse-workspace-peek-style": (v: unknown) =>
			setMouseWorkspacePeekStyle(v === "ring" ? "ring" : "fan"),
		"zenith-mouse-workspace-peek-delay-ms": setMouseWorkspacePeekDelayMs,
		"zenith-mouse-sound-enabled": setMouseSoundEnabled,
		"zenith-mouse-sound-volume": setMouseSoundVolume,
		"zenith-mouse-workspaces": (v: unknown) => {
			if (v !== null && v !== undefined) setMouseWorkspacesJson(String(v));
		},
		"zenith-mouse-active-workspace": (v: unknown) => {
			if (v !== null && v !== undefined) setMouseActiveWorkspaceId(String(v));
		},
		"zenith-mouse-menu-radius": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, menuRadius: Number(v) || prev.menuRadius })),
		"zenith-mouse-icon-size": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, iconSize: Number(v) || prev.iconSize })),
		"zenith-mouse-app-spacing": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, appSpacing: Number(v) || prev.appSpacing })),
		"zenith-mouse-backdrop-opacity": (v: unknown) =>
			setMouseWheelConfig((prev) => ({
				...prev,
				backdropOpacity: typeof v === "number" ? v : parseFloat(String(v)) || prev.backdropOpacity
			})),
		"zenith-mouse-hover-color": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, hoverColor: String(v || prev.hoverColor) })),
		"zenith-mouse-activation-threshold": (v: unknown) =>
			setMouseWheelConfig((prev) => ({
				...prev,
				activationThreshold: Number(v) || prev.activationThreshold
			})),
		"zenith-mouse-show-labels": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, showLabels: v !== false && v !== "false" })),
		"zenith-mouse-always-show-labels": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, alwaysShowAppLabels: v === true || v === "true" })),
		"zenith-mouse-show-workspace-pill": (v: unknown) =>
			setMouseWheelConfig((prev) => ({ ...prev, showWorkspacePill: v !== false && v !== "false" })),
		"zenith-mouse-open-sound": (v: unknown) =>
			setMouseWheelConfig((prev) => ({
				...prev,
				openSoundId: String(v || prev.openSoundId) as RadialWheelConfig["openSoundId"]
			})),
		"zenith-mouse-hover-sound": (v: unknown) =>
			setMouseWheelConfig((prev) => ({
				...prev,
				hoverSoundId: String(v || prev.hoverSoundId) as RadialWheelConfig["hoverSoundId"]
			})),
		"zenith-converter-enabled": setConverterEnabled,
		"zenith-converter-browser-drag": setConverterBrowserDrag,
		"zenith-converter-output-mode": (v: unknown) =>
			setConverterOutputMode(v === "folder" ? "folder" : "next-to-source"),
		"zenith-converter-output-folder": (v: unknown) =>
			setConverterOutputFolder(v !== null && v !== undefined ? String(v) : "")
	});

	// Side effects: reset overlay mode to idle when overlay is disabled
	useEffect(() => {
		if (splashActiveRef.current) return;
		if (!volumeOverlayEnabled && mode === "volume") setMode("idle");
	}, [volumeOverlayEnabled, mode]);

	useEffect(() => {
		if (splashActiveRef.current) return;
		if (!brightnessOverlayEnabled && mode === "brightness") setMode("idle");
	}, [brightnessOverlayEnabled, mode]);

	// ── Window Visibility Management ──
	useEffect(() => {
		const syncWindow = async () => {
			try {
				if (hideWindowTimeoutRef.current) {
					clearTimeout(hideWindowTimeoutRef.current);
					hideWindowTimeoutRef.current = null;
				}

				if (mode === "idle") {
					// Window is clipped to empty region via sendOverlayRegion([])
					// Keeping it shown at OS level prevents Windows 11 titlebar flicker
				} else if (mode === "radial" || mode === "converter") {
					// Rust `show_overlay_for_radial` / `show_overlay_for_converter` already
					// positioned the window on the target monitor and cleared WS_EX_TRANSPARENT.
				} else {
					// Position the window first
					await invoke("sync_overlay_position");
				}
			} catch (e) {
				console.error("Window management error:", e);
			}
		};

		// Don't manage window visibility during splash — Rust handles it
		if (mode !== "splash" && !splashActiveRef.current) {
			syncWindow();
		}

		return () => {
			if (hideWindowTimeoutRef.current) clearTimeout(hideWindowTimeoutRef.current);
		};
	}, [mode]);

	// ── Volume Controls ──
	const sendVolume = useTrailingThrottle((newVol: number) => {
		invoke("set_volume", { volume: newVol }).catch(() => {});
	}, 50);
	const handleVolumeChange = useCallback(
		(newVol: number) => {
			setVolume(newVol);
			setIsMuted(newVol === 0);
			setMode("volume");
			resetHideTimeout();
			sendVolume(newVol);
		},
		[resetHideTimeout, sendVolume]
	);

	const handleMixerExpandedChange = useCallback(
		(expanded: boolean) => {
			mixerExpandedRef.current = expanded;
			setMixerExpanded(expanded);
			if (expanded) {
				// Cancel a hide that was scheduled before the mixer opened (e.g.
				// the edge-hover timeout) so opening it can't close it mid-click.
				if (timeoutRef.current) {
					clearTimeout(timeoutRef.current);
					timeoutRef.current = null;
				}
			} else {
				resetHideTimeout();
			}
		},
		[resetHideTimeout]
	);

	// Collapse the mixer only after the notch's exit animation finishes (see
	// onExitComplete on AnimatePresence) so an open panel retracts as one
	// surface. Splash/update modes unmount the overlay without an exit, so
	// reset there instead; otherwise the mixer would reopen expanded.
	const collapseMixer = useCallback(() => {
		mixerExpandedRef.current = false;
		setMixerExpanded(false);
	}, []);

	useEffect(() => {
		if ((mode === "splash" || mode === "updating") && mixerExpanded) {
			collapseMixer();
		}
	}, [mode, mixerExpanded, collapseMixer]);

	// ── Brightness Controls ──
	const sendBrightness = useTrailingThrottle((newBrightness: number) => {
		invoke("set_brightness", { brightness: Math.round(newBrightness) }).catch(() => {});
	}, 50);
	const handleBrightnessChange = useCallback(
		(newBrightness: number) => {
			setBrightness(newBrightness);
			setMode("brightness");
			resetHideTimeout();
			sendBrightness(newBrightness);
		},
		[resetHideTimeout, sendBrightness]
	);

	const isLeft = mode === "volume";

	const sendOverlayRegionRef = useRef<RegionSender | null>(null);
	const getOverlayRegionSender = useCallback((): RegionSender => {
		if (!sendOverlayRegionRef.current) {
			sendOverlayRegionRef.current = createRegionSender((rects) => {
				invoke("set_window_region", { rects }).catch(() => {});
			});
		}
		return sendOverlayRegionRef.current;
	}, []);
	useEffect(() => {
		getOverlayRegionSender();
		return () => {
			sendOverlayRegionRef.current?.dispose();
			sendOverlayRegionRef.current = null;
		};
	}, [getOverlayRegionSender]);

	// Clip the full-screen overlay to what it draws (see window_region.rs).
	// The splashes cover the screen. Idle mode sends empty rects (holding any
	// closing HUD animation until holdMs expires); edge hover is tracked in
	// Rust via GetCursorPos so idle windows need no hit-test region.
	const computeOverlayRegionRects = useCallback((): RegionRect[] => {
		const width = window.innerWidth;
		const height = window.innerHeight;
		if (
			mode === "splash" ||
			mode === "updating" ||
			mode === "radial" ||
			converterPhase === "donut" ||
			converterPhase === "crop"
		) {
			return [{ x: 0, y: 0, width, height }];
		}
		if (mode === "idle" && converterPhase === "idle") {
			return [];
		}
		const pad = 24 * scale;
		const cardWidth = HUD_CARD_WIDTH * scale;
		const cardHeight = HUD_CARD_HEIGHT * scale;
		const leftWidth =
			(mixerExpanded ? HUD_CARD_WIDTH + MIXER_MAX_PANEL_WIDTH : HUD_CARD_WIDTH) * scale;
		const zone = (x: number, w: number): RegionRect => ({
			x,
			y: (height - cardHeight) / 2 - pad,
			width: w,
			height: cardHeight + pad * 2
		});
		const rects: RegionRect[] = [];
		if (mode === "volume") {
			rects.push(zone(0, leftWidth + pad));
		} else if (mode === "brightness") {
			rects.push(zone(width - cardWidth - pad, cardWidth + pad));
		}
		rects.push(
			...measureElements([
				[".volume-notch-wrapper", 24],
				[".volume-mixer-panel", 24],
				[".brightness-notch-wrapper", 24],
				[".converter-progress-ring", 24],
				[".converter-install-card", 24],
				[".converter-crop-modal", 24]
			])
		);
		return rects;
	}, [mode, converterPhase, scale, mixerExpanded]);

	const handleConverterPhaseChange = useCallback((nextPhase: ConverterPhase) => {
		setConverterPhase(nextPhase);
		const isLocked =
			nextPhase === "donut" ||
			nextPhase === "checking" ||
			nextPhase === "install" ||
			nextPhase === "crop";
		if (converterLockRef.current && !isLocked) {
			converterForceRegionRef.current = true;
		}
		converterLockRef.current = isLocked;
		if (isLocked) {
			if (timeoutRef.current) {
				clearTimeout(timeoutRef.current);
				timeoutRef.current = null;
			}
			setMode((prev) => (prev === "splash" || prev === "updating" ? prev : "converter"));
		} else {
			setMode((prev) => (prev === "converter" ? "idle" : prev));
		}
	}, []);

	const handleConverterRegionInvalidate = useCallback(
		(force = false) => {
			getOverlayRegionSender()(computeOverlayRegionRects(), force);
		},
		[computeOverlayRegionRects, getOverlayRegionSender]
	);

	useEffect(() => {
		let rafId: number | null = null;
		let pendingForce = converterForceRegionRef.current;
		converterForceRegionRef.current = false;

		const flush = () => {
			rafId = null;
			const force = pendingForce;
			pendingForce = false;
			getOverlayRegionSender()(computeOverlayRegionRects(), force);
		};

		const schedule = () => {
			if (rafId !== null) cancelAnimationFrame(rafId);
			rafId = requestAnimationFrame(flush);
		};

		schedule();
		window.addEventListener("resize", schedule);
		return () => {
			window.removeEventListener("resize", schedule);
			if (rafId !== null) {
				cancelAnimationFrame(rafId);
				if (pendingForce) converterForceRegionRef.current = true;
			}
		};
	}, [mode, converterPhase, scale, mixerExpanded, computeOverlayRegionRects, getOverlayRegionSender]);

	return (
		<div className="overlay-container">
			{/* Splash Screen */}
			<AnimatePresence>
				{mode === "splash" && (
					<motion.div
						className="splash-screen"
						initial={{ opacity: 1 }}
						exit={{ opacity: 0 }}
						transition={{ duration: 0.3 }}
					>
						<motion.img
							src="/zenith-white-no-bg-nosmile.svg"
							className="splash-logo"
							draggable={false}
							initial={{ scale: 0, opacity: 0, rotate: 0 }}
							animate={{
								scale: [0, 1.1, 1, 1.2, 1, 1, 0.2],
								opacity: [0, 1, 1, 1, 1, 1, 0],
								rotate: [0, 0, 0, 0, 0, 540, 1080]
							}}
							transition={{
								duration: 3.2,
								times: [0, 0.17, 0.3, 0.43, 0.56, 0.78, 1],
								ease: ["easeOut", "easeInOut", "easeInOut", "easeInOut", "linear", "linear"]
							}}
							onAnimationComplete={onSplashComplete}
						/>
					</motion.div>
				)}
			</AnimatePresence>

			{/* Auto-Update Splash */}
			<AnimatePresence>
				{mode === "updating" && (
					<motion.div
						className="update-splash"
						dir={dir}
						initial={{ opacity: 0 }}
						animate={{ opacity: 1 }}
						exit={{ opacity: 0 }}
						transition={{ duration: 0.25 }}
					>
						<div className="update-splash-card">
							<img src="/zenith-white-no-bg-nosmile.svg" className="update-splash-logo" alt="Zenith" draggable={false} />
							<p className="update-splash-text">
								{updateStatus === "checking" && t.overlayUi.checkingUpdates}
								{updateStatus === "downloading" && t.overlayUi.downloadingUpdate(updateProgress)}
								{updateStatus === "installing" && t.overlayUi.installingUpdate}
							</p>
							{updateStatus === "downloading" && (
								<div className="update-progress-bar">
									<div className="update-progress-fill" style={{ width: `${updateProgress}%` }} />
								</div>
							)}
						</div>
					</motion.div>
				)}
			</AnimatePresence>

			{/* Mouse Radial Wheel Launcher */}
			{mode === "radial" && (
				<RadialMenu
					openX={radialPosition.x}
					openY={radialPosition.y}
					viewportWidth={radialPosition.width}
					viewportHeight={radialPosition.height}
					workspacesJson={mouseWorkspacesJson}
					activeWorkspaceId={mouseActiveWorkspaceId}
					wheelConfig={mouseWheelConfig}
					onClose={() => {
						setMode("idle");
						invoke("close_radial_menu").catch(() => {});
					}}
					onLaunchVolumeMixer={() => {
						setMode("volume");
						handleMixerExpandedChange(true);
					}}
					triggerMode={mouseTriggerMode}
					placement={mousePlacement}
					selectionMode={mouseSelectionMode}
					areaWedges={mouseAreaWedges}
					instantActivate={mouseInstantActivate}
					instantDwellMs={mouseInstantDwellMs}
					instantSensitivity={mouseInstantSensitivity}
					numberLaunch={mouseNumberLaunch}
					numberLabels={mouseNumberLabels}
					workspacePeek={mouseWorkspacePeek}
					workspacePeekStyle={mouseWorkspacePeekStyle}
					workspacePeekDelayMs={mouseWorkspacePeekDelayMs}
					soundEnabled={mouseSoundEnabled}
					soundVolume={mouseSoundVolume}
				/>
			)}

			{/* Drag-to-Donut File Converter Overlay */}
			<ConverterDonut
				enabled={converterEnabled}
				browserDragEnabled={converterBrowserDrag}
				outputMode={converterOutputMode}
				outputFolder={converterOutputFolder}
				suppressed={mode === "splash" || mode === "updating" || mode === "radial"}
				onPhaseChange={handleConverterPhaseChange}
				onRegionInvalidate={handleConverterRegionInvalidate}
			/>

			{/* Volume / Brightness Overlay */}
			{mode !== "splash" && mode !== "updating" && mode !== "radial" && mode !== "converter" && (
				<div
					style={{
						zoom: scale,
						height: "100%",
						display: "flex",
						alignItems: "center",
						justifyContent: isLeft ? "flex-start" : "flex-end",
						width: "100%"
					}}
				>
					<AnimatePresence
						mode="wait"
						onExitComplete={() => {
							if (mixerExpandedRef.current) collapseMixer();
						}}
					>
						{mode === "volume" && (
							<VolumeNotch
								volume={volume}
								isMuted={isMuted}
								onVolumeChange={handleVolumeChange}
								mixerExpanded={mixerExpanded}
								onMixerExpandedChange={handleMixerExpandedChange}
								key="volume-island"
							/>
						)}
						{mode === "brightness" && (
							<BrightnessNotch
								brightness={brightness}
								onBrightnessChange={handleBrightnessChange}
								key="brightness-island"
							/>
						)}
					</AnimatePresence>
				</div>
			)}
		</div>
	);
}

createRoot(document.getElementById("root")!).render(
	<StrictMode>
		<LanguageProvider>
			<OverlayApp />
		</LanguageProvider>
	</StrictMode>
);
