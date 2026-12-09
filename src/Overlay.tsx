import { StrictMode, useState, useEffect, useRef, useCallback, useLayoutEffect, useMemo } from "react";
import { createRoot } from "react-dom/client";
import { motion, AnimatePresence } from "framer-motion";
import { listen, emit } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import {
	hydrateSettingsFromBackend,
	subscribeTauriSettingsSync,
	useSetting
} from "./settings/settingsStore";
import { useTrailingThrottle } from "./hooks/useTrailingThrottle";
import { getVersion } from "@tauri-apps/api/app";
import { MixerIcon, SpeakerIcon } from "./icons";
import "./Overlay.css";
import { ConverterDonut, type ConverterPhase } from "./components/ConverterDonut";
import { EdgeSurface } from "./components/EdgeSurface";
import { RadialMenu } from "./components/RadialMenu";
import { LanguageProvider, useI18n } from "./i18n";
import { type RadialWheelConfig } from "./radial/types";
import { initTheme } from "./theme";
import { createRegionSender, measureElements, type RegionRect } from "./windowRegion";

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
	const percentageTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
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
	onMixerExpandedChange,
	canSwitchToMic,
	onSwitchToMic,
	side = "left"
}: {
	volume: number;
	isMuted: boolean;
	onVolumeChange: (vol: number) => void;
	mixerExpanded: boolean;
	onMixerExpandedChange: (expanded: boolean) => void;
	canSwitchToMic?: boolean;
	onSwitchToMic?: () => void;
	side?: "left" | "right";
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
	const percentageTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);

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
	const appVolumeFlushRef = useRef<ReturnType<typeof setTimeout> | null>(null);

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
			className={`volume-notch-wrapper overlay-side-${side}`}
			style={{ transformOrigin: `${side} center` }}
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
			<EdgeSurface edge={side} />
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
					{canSwitchToMic && onSwitchToMic && (
						<button
							className="hud-mode-flip-btn"
							onClick={(e) => {
								e.stopPropagation();
								onSwitchToMic();
							}}
							title={t.overlayUi.switchToMic}
						>
							<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
								<path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z" />
								<path d="M19 10v2a7 7 0 0 1-14 0v-2" />
								<line x1="12" y1="19" x2="12" y2="22" />
							</svg>
						</button>
					)}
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
	onBrightnessChange,
	canSwitchToWarmth,
	onSwitchToWarmth,
	side = "right"
}: {
	brightness: number;
	onBrightnessChange: (val: number) => void;
	canSwitchToWarmth?: boolean;
	onSwitchToWarmth?: () => void;
	side?: "left" | "right";
}) {
	const { t } = useI18n();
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
			className={`brightness-notch-wrapper overlay-side-${side}`}
			style={{ transformOrigin: `${side} center` }}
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
				<EdgeSurface edge={side} />
				<motion.div
					className="brightness-notch-content-group"
					initial={{ opacity: 0, x: 10 }}
					animate={{ opacity: 1, x: 0 }}
					exit={{ opacity: 0, x: 5, transition: { duration: 0.15 } }}
					transition={{ delay: 0.05, duration: 0.2, ease: "easeOut" }}
				>
					{canSwitchToWarmth && onSwitchToWarmth && (
						<button
							className="hud-mode-flip-btn"
							onClick={(e) => {
								e.stopPropagation();
								onSwitchToWarmth();
							}}
							title={t.overlayUi.switchToWarmth}
						>
							<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
								<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z" />
							</svg>
						</button>
					)}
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

// ─── Mic Notch (Left Edge, Monochrome) ──────────────────────────────────────

function MicNotch({
	volume,
	isMuted,
	onMicVolumeChange,
	onMicMuteToggle,
	canSwitchToVolume,
	onSwitchToVolume,
	side = "left"
}: {
	volume: number;
	isMuted: boolean;
	onMicVolumeChange: (vol: number) => void;
	onMicMuteToggle: () => void;
	canSwitchToVolume?: boolean;
	onSwitchToVolume?: () => void;
	side?: "left" | "right";
}) {
	const { t } = useI18n();
	const percentage = Math.round(volume * 100);
	const barRef = useRef<HTMLDivElement>(null);
	const [showPercentage, setShowPercentage] = useState(false);
	const percentageTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const lastPctRef = useRef<number | null>(null);

	useEffect(() => {
		const prev = lastPctRef.current;
		lastPctRef.current = percentage;
		if (prev === null || prev === percentage) return;
		setShowPercentage(true);
		if (percentageTimeoutRef.current) clearTimeout(percentageTimeoutRef.current);
		percentageTimeoutRef.current = setTimeout(() => setShowPercentage(false), 1200);
		return () => {
			if (percentageTimeoutRef.current) clearTimeout(percentageTimeoutRef.current);
		};
	}, [percentage]);

	const handleBarInteraction = (e: React.MouseEvent | React.TouchEvent) => {
		if (!barRef.current) return;
		const rect = barRef.current.getBoundingClientRect();
		const clientY = "touches" in e ? e.touches[0].clientY : e.clientY;
		const relativeY = rect.bottom - clientY;
		onMicVolumeChange(Math.max(0, Math.min(1, relativeY / rect.height)));
	};

	const startDrag = useMouseSliderDrag((clientY) => {
		if (!barRef.current) return;
		const rect = barRef.current.getBoundingClientRect();
		const relativeY = rect.bottom - clientY;
		onMicVolumeChange(Math.max(0, Math.min(1, relativeY / rect.height)));
	});

	return (
		<motion.div
			className={`mic-notch-wrapper overlay-side-${side}`}
			style={{ transformOrigin: `${side} center` }}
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
			<EdgeSurface edge={side} />
			<div className="mic-notch">
				<motion.div
					className="mic-notch-content-group"
					initial={{ opacity: 0, x: -10 }}
					animate={{ opacity: 1, x: 0 }}
					exit={{ opacity: 0, x: -5, transition: { duration: 0.15 } }}
					transition={{ delay: 0.05, duration: 0.2, ease: "easeOut" }}
				>
					{canSwitchToVolume && onSwitchToVolume && (
						<button
							className="hud-mode-flip-btn"
							onClick={(e) => {
								e.stopPropagation();
								onSwitchToVolume();
							}}
							title={t.overlayUi.switchToVolume}
						>
							<SpeakerIcon size={13} muted={false} />
						</button>
					)}
					<div
						ref={barRef}
						className="mic-notch-bar"
						onMouseDown={(e) => startDrag(e.clientY)}
						onTouchStart={handleBarInteraction}
						style={{ cursor: "pointer" }}
					>
						<motion.div
							className="mic-notch-fill"
							initial={false}
							animate={{ height: isMuted ? "0%" : `${percentage}%` }}
							transition={{ type: "spring", stiffness: 300, damping: 35 }}
						/>
					</div>
					<button
						className={`mic-notch-action ${isMuted ? "muted" : ""} ${
							showPercentage ? "showing-percent" : ""
						}`}
						onClick={(e) => {
							e.stopPropagation();
							onMicMuteToggle();
						}}
						title={isMuted ? t.overlayUi.micUnmute : t.overlayUi.micMute}
					>
						<span className="mic-notch-action-icon">
							{isMuted ? (
								<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
									<line x1="2" y1="2" x2="22" y2="22" />
									<path d="M18.89 13.23A7.12 7.12 0 0 0 19 12v-2" />
									<path d="M5 10v2a7 7 0 0 0 12 5" />
									<path d="M15 9.34V5a3 3 0 0 0-5.68-1.33" />
									<path d="M9 9v3a3 3 0 0 0 5.12 2.12" />
									<line x1="12" y1="19" x2="12" y2="22" />
								</svg>
							) : (
								<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
									<path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z" />
									<path d="M19 10v2a7 7 0 0 1-14 0v-2" />
									<line x1="12" y1="19" x2="12" y2="22" />
								</svg>
							)}
						</span>
						<span className="mic-notch-action-percent">{isMuted ? "0%" : `${percentage}%`}</span>
					</button>
				</motion.div>
			</div>
		</motion.div>
	);
}

// ─── Warmth / Night Light Notch (Right Edge, Monochrome) ─────────────────────

function WarmthNotch({
	warmth,
	onWarmthChange,
	onWarmthToggle,
	canSwitchToBrightness,
	onSwitchToBrightness,
	side = "right"
}: {
	warmth: number;
	onWarmthChange: (val: number) => void;
	onWarmthToggle: () => void;
	canSwitchToBrightness?: boolean;
	onSwitchToBrightness?: () => void;
	side?: "left" | "right";
}) {
	const { t } = useI18n();
	const barRef = useRef<HTMLDivElement>(null);
	const [showPercentage, setShowPercentage] = useState(false);
	const percentageTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const lastWarmthRef = useRef<number | null>(null);
	const pct = Math.round(warmth);

	useEffect(() => {
		const prev = lastWarmthRef.current;
		lastWarmthRef.current = pct;
		if (prev === null || prev === pct) return;
		setShowPercentage(true);
		if (percentageTimeoutRef.current) clearTimeout(percentageTimeoutRef.current);
		percentageTimeoutRef.current = setTimeout(() => setShowPercentage(false), 1200);
		return () => {
			if (percentageTimeoutRef.current) clearTimeout(percentageTimeoutRef.current);
		};
	}, [pct]);

	const handleBarInteraction = (e: React.MouseEvent | React.TouchEvent) => {
		if (!barRef.current) return;
		const rect = barRef.current.getBoundingClientRect();
		const clientY = "touches" in e ? e.touches[0].clientY : e.clientY;
		const relativeY = rect.bottom - clientY;
		onWarmthChange(Math.max(0, Math.min(100, (relativeY / rect.height) * 100)));
	};

	const startDrag = useMouseSliderDrag((clientY) => {
		if (!barRef.current) return;
		const rect = barRef.current.getBoundingClientRect();
		const relativeY = rect.bottom - clientY;
		onWarmthChange(Math.max(0, Math.min(100, (relativeY / rect.height) * 100)));
	});

	return (
		<motion.div
			className={`warmth-notch-wrapper overlay-side-${side}`}
			style={{ transformOrigin: `${side} center` }}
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
			<div className="warmth-notch">
				<EdgeSurface edge={side} />
				<motion.div
					className="warmth-notch-content-group"
					initial={{ opacity: 0, x: 10 }}
					animate={{ opacity: 1, x: 0 }}
					exit={{ opacity: 0, x: 5, transition: { duration: 0.15 } }}
					transition={{ delay: 0.05, duration: 0.2, ease: "easeOut" }}
				>
					{canSwitchToBrightness && onSwitchToBrightness && (
						<button
							className="hud-mode-flip-btn"
							onClick={(e) => {
								e.stopPropagation();
								onSwitchToBrightness();
							}}
							title={t.overlayUi.switchToBrightness}
						>
							<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
								<circle cx="12" cy="12" r="4" />
								<path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41" />
							</svg>
						</button>
					)}
					<div
						ref={barRef}
						className="warmth-notch-bar"
						onMouseDown={(e) => startDrag(e.clientY)}
						onTouchStart={handleBarInteraction}
						style={{ cursor: "pointer" }}
					>
						<motion.div
							className="warmth-notch-fill"
							initial={false}
							animate={{ height: `${pct}%` }}
							transition={{ type: "spring", stiffness: 300, damping: 35 }}
						/>
					</div>
					<button
						className={`warmth-notch-action ${pct === 0 ? "off" : ""} ${
							showPercentage ? "showing-percent" : ""
						}`}
						onClick={(e) => {
							e.stopPropagation();
							onWarmthToggle();
						}}
						title={t.overlayUi.nightLightToggle}
					>
						<span className="warmth-notch-action-icon">
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
								<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z" />
							</svg>
						</span>
						<span className="warmth-notch-action-percent">{pct}%</span>
					</button>
				</motion.div>
			</div>
		</motion.div>
	);
}

// ─── Keyboard Lock & Layout Notch (Right Edge, Monochrome) ──────────────────

interface KeyboardHudState {
	kind: "caps" | "num" | "layout";
	active: boolean;
	label: string;
	lang: string;
}

function KeyboardNotch({ state, side = "right" }: { state: KeyboardHudState; side?: "left" | "right" }) {
	return (
		<motion.div
			className={`keyboard-notch-wrapper overlay-side-${side}`}
			style={{ transformOrigin: `${side} center` }}
			initial={{ scaleX: 0, scaleY: 0.6, opacity: 0, filter: "blur(10px)", y: "-50%" }}
			animate={{ scaleX: 1, scaleY: 1, opacity: 1, filter: "blur(0px)", y: "-50%" }}
			exit={{
				scaleX: 0,
				scaleY: 0.8,
				opacity: 0,
				filter: "blur(10px)",
				y: "-50%",
				transition: { duration: 0.18, ease: [0.32, 0.72, 0, 1] }
			}}
			transition={{ type: "spring", stiffness: 480, damping: 28, mass: 0.65 }}
		>
			<div className="keyboard-notch">
				<EdgeSurface edge={side} />
				<motion.div
					className="keyboard-notch-content-group"
					initial={{ opacity: 0, x: 8 }}
					animate={{ opacity: 1, x: 0 }}
					exit={{ opacity: 0, x: 4, transition: { duration: 0.14 } }}
					transition={{ delay: 0.04, duration: 0.18, ease: "easeOut" }}
				>
					<div className="keyboard-notch-icon">
						{state.kind === "layout" ? (
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
								<circle cx="12" cy="12" r="10" />
								<path d="M2 12h20" />
								<path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10Z" />
							</svg>
						) : state.kind === "caps" ? (
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
								<path d="M12 4 4 12h5v4h6v-4h5Z" />
								<line x1="6" y1="20" x2="18" y2="20" />
							</svg>
						) : (
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
								<line x1="4" y1="9" x2="20" y2="9" />
								<line x1="4" y1="15" x2="20" y2="15" />
								<line x1="10" y1="3" x2="8" y2="21" />
								<line x1="16" y1="3" x2="14" y2="21" />
							</svg>
						)}
					</div>
					<span className="keyboard-notch-label">{state.label}</span>
					{state.kind !== "layout" && (
						<span className="keyboard-notch-state">{state.active ? "ON" : "OFF"}</span>
					)}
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

	type Mode =
		| "idle"
		| "volume"
		| "brightness"
		| "keyboard"
		| "mic"
		| "warmth"
		| "splash"
		| "updating"
		| "radial"
		| "converter";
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
	const mouseRadialEnabled = useSetting("zenith-mouse-radial-enabled");
	const mouseTriggerMode = useSetting("zenith-mouse-trigger-mode");
	const mousePlacement = useSetting("zenith-mouse-placement");
	const mouseSelectionMode = useSetting("zenith-mouse-selection-mode");
	const mouseAreaWedges = useSetting("zenith-mouse-area-wedges");
	const mouseInstantActivate = useSetting("zenith-mouse-instant-activate");
	const mouseInstantDwellMs = useSetting("zenith-mouse-instant-dwell-ms");
	const mouseInstantSensitivity = useSetting("zenith-mouse-instant-sensitivity");
	const mouseNumberLaunch = useSetting("zenith-mouse-number-launch");
	const mouseNumberLabels = useSetting("zenith-mouse-number-labels");
	const mouseWorkspacePeek = useSetting("zenith-mouse-workspace-peek");
	const mouseWorkspacePeekStyle = useSetting("zenith-mouse-workspace-peek-style");
	const mouseWorkspacePeekDelayMs = useSetting("zenith-mouse-workspace-peek-delay-ms");
	const mouseSoundEnabled = useSetting("zenith-mouse-sound-enabled");
	const mouseSoundVolume = useSetting("zenith-mouse-sound-volume");
	const mouseWorkspacesJson = useSetting("zenith-mouse-workspaces");
	const mouseActiveWorkspaceId = useSetting("zenith-mouse-active-workspace");
	const mouseMenuRadius = useSetting("zenith-mouse-menu-radius");
	const mouseIconSize = useSetting("zenith-mouse-icon-size");
	const mouseAppSpacing = useSetting("zenith-mouse-app-spacing");
	const mouseBackdropOpacity = useSetting("zenith-mouse-backdrop-opacity");
	const mouseHoverColor = useSetting("zenith-mouse-hover-color");
	const mouseActivationThreshold = useSetting("zenith-mouse-activation-threshold");
	const mouseShowLabels = useSetting("zenith-mouse-show-labels");
	const mouseAlwaysShowLabels = useSetting("zenith-mouse-always-show-labels");
	const mouseShowWorkspacePill = useSetting("zenith-mouse-show-workspace-pill");
	const mouseOpenSound = useSetting("zenith-mouse-open-sound");
	const mouseHoverSound = useSetting("zenith-mouse-hover-sound");

	const mouseWheelConfig = useMemo<RadialWheelConfig>(
		() => ({
			menuRadius: mouseMenuRadius,
			iconSize: mouseIconSize,
			appSpacing: mouseAppSpacing,
			backdropOpacity: mouseBackdropOpacity,
			hoverColor: mouseHoverColor,
			activationThreshold: mouseActivationThreshold,
			showLabels: mouseShowLabels,
			alwaysShowAppLabels: mouseAlwaysShowLabels,
			showWorkspacePill: mouseShowWorkspacePill,
			openSoundId: mouseOpenSound as RadialWheelConfig["openSoundId"],
			hoverSoundId: mouseHoverSound as RadialWheelConfig["hoverSoundId"]
		}),
		[
			mouseMenuRadius,
			mouseIconSize,
			mouseAppSpacing,
			mouseBackdropOpacity,
			mouseHoverColor,
			mouseActivationThreshold,
			mouseShowLabels,
			mouseAlwaysShowLabels,
			mouseShowWorkspacePill,
			mouseOpenSound,
			mouseHoverSound
		]
	);

	// Volume state
	const [volume, setVolume] = useState(0.5);
	const [isMuted, setIsMuted] = useState(false);
	const [mixerExpanded, setMixerExpanded] = useState(false);
	const volumeOverlayEnabled = useSetting("zenith-volume-overlay-enabled");
	const volumeEdgeEnabled = useSetting("zenith-volume-edge-enabled");

	// Brightness state
	const [brightness, setBrightness] = useState(50);
	const brightnessOverlayEnabled = useSetting("zenith-brightness-overlay-enabled");
	const brightnessEdgeEnabled = useSetting("zenith-brightness-edge-enabled");

	// New Monochrome Side HUDs state
	const keyboardOverlayEnabled = useSetting("zenith-keyboard-overlay-enabled");
	const micOverlayEnabled = useSetting("zenith-mic-overlay-enabled");
	const warmthOverlayEnabled = useSetting("zenith-warmth-overlay-enabled");
	const dockEnabled = useSetting("zenith-dock-enabled");
	const dockPosition = useSetting("zenith-dock-position");
	const volumeSide = useSetting("zenith-volume-overlay-side");
	const brightnessSide = useSetting("zenith-brightness-overlay-side");
	const micSide = useSetting("zenith-mic-overlay-side");
	const warmthSide = useSetting("zenith-warmth-overlay-side");
	const keyboardSide = useSetting("zenith-keyboard-overlay-side");
	const dockBlocksLeft = dockEnabled && dockPosition === "left";
	const dockBlocksRight = dockEnabled && dockPosition === "right";
	const effectiveVolumeOverlay =
		volumeOverlayEnabled && !(volumeSide === "left" ? dockBlocksLeft : dockBlocksRight);
	const effectiveMicOverlay =
		micOverlayEnabled && !(micSide === "left" ? dockBlocksLeft : dockBlocksRight);
	const effectiveBrightnessOverlay =
		brightnessOverlayEnabled && !(brightnessSide === "left" ? dockBlocksLeft : dockBlocksRight);
	const effectiveWarmthOverlay =
		warmthOverlayEnabled && !(warmthSide === "left" ? dockBlocksLeft : dockBlocksRight);
	const effectiveKeyboardOverlay =
		keyboardOverlayEnabled && !(keyboardSide === "left" ? dockBlocksLeft : dockBlocksRight);

	type SideHudMode = "volume" | "mic" | "brightness" | "warmth";
	const leftOverlays = useMemo<SideHudMode[]>(() => {
		const list: SideHudMode[] = [];
		if (effectiveVolumeOverlay && volumeSide === "left") list.push("volume");
		if (effectiveMicOverlay && micSide === "left") list.push("mic");
		if (effectiveBrightnessOverlay && brightnessSide === "left") list.push("brightness");
		if (effectiveWarmthOverlay && warmthSide === "left") list.push("warmth");
		return list;
	}, [
		effectiveVolumeOverlay,
		volumeSide,
		effectiveMicOverlay,
		micSide,
		effectiveBrightnessOverlay,
		brightnessSide,
		effectiveWarmthOverlay,
		warmthSide
	]);
	const rightOverlays = useMemo<SideHudMode[]>(() => {
		const list: SideHudMode[] = [];
		if (effectiveBrightnessOverlay && brightnessSide === "right") list.push("brightness");
		if (effectiveWarmthOverlay && warmthSide === "right") list.push("warmth");
		if (effectiveVolumeOverlay && volumeSide === "right") list.push("volume");
		if (effectiveMicOverlay && micSide === "right") list.push("mic");
		return list;
	}, [
		effectiveBrightnessOverlay,
		brightnessSide,
		effectiveWarmthOverlay,
		warmthSide,
		effectiveVolumeOverlay,
		volumeSide,
		effectiveMicOverlay,
		micSide
	]);
	const [keyboardHud, setKeyboardHud] = useState<KeyboardHudState>({
		kind: "layout",
		active: true,
		label: "EN",
		lang: "EN"
	});
	const [micVolume, setMicVolume] = useState(1.0);
	const [micMuted, setMicMuted] = useState(false);
	const [warmth, setWarmth] = useState(0);
	const lastNonZeroWarmthRef = useRef(45);

	// Shared state
	const scale = useSetting("zenith-scale");
	const timeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const hideWindowTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const splashActiveRef = useRef(false);
	const mixerExpandedRef = useRef(false);

	// Converter overlay state (donut + install card lock HUDs until dismissed/started)
	const converterEnabled = useSetting("zenith-converter-enabled");
	const converterBrowserDrag = useSetting("zenith-converter-browser-drag");
	const converterOutputMode = useSetting("zenith-converter-output-mode");
	const converterOutputFolder = useSetting("zenith-converter-output-folder");
	const [converterPhase, setConverterPhase] = useState<ConverterPhase>("idle");
	const converterLockRef = useRef(false);
	const converterForceRegionRef = useRef(false);

	const resetHideTimeout = useCallback((durationMs = 2000) => {
		// Keep the notch pinned while the mixer panel is open; it closes on
		// mouse leave via the edge-hover timeout instead.
		if (mixerExpandedRef.current) return;
		if (timeoutRef.current) clearTimeout(timeoutRef.current);
		timeoutRef.current = setTimeout(() => {
			if (!splashActiveRef.current) {
				setMode((prev) =>
					prev === "volume" ||
					prev === "brightness" ||
					prev === "keyboard" ||
					prev === "mic" ||
					prev === "warmth"
						? "idle"
						: prev
				);
			}
		}, durationMs);
	}, []);

	// Hydrate and sync all overlay settings via the unified settingsStore
	useEffect(() => {
		const unsub = subscribeTauriSettingsSync();
		hydrateSettingsFromBackend();
		return unsub;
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
		invoke<{ volume: number; is_muted: boolean }>("get_mic_state")
			.then((state) => {
				setMicVolume(state.volume);
				setMicMuted(state.is_muted);
			})
			.catch(() => {});
		invoke<number>("get_screen_warmth")
			.then((w) => {
				setWarmth(w);
				if (w > 0) lastNonZeroWarmthRef.current = w;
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

	// ── Event Listeners ──
	useEffect(() => {
		const preventContext = (e: MouseEvent) => e.preventDefault();
		document.addEventListener("contextmenu", preventContext);

		const volPromise = listen<{ volume: number; is_muted: boolean }>("volume-change", (event) => {
			if (splashActiveRef.current || converterLockRef.current || !effectiveVolumeOverlay) return;
			invoke("hide_native_osd");
			const { volume: newVolume, is_muted } = event.payload;
			setVolume(newVolume);
			setIsMuted(is_muted);
			setMode("volume");
			resetHideTimeout();
		});

		const volEdgePromise = listen<boolean>("volume-edge-hover", (event) => {
			if (splashActiveRef.current || converterLockRef.current) return;
			const edgePool = leftOverlays.filter((m) =>
				m === "volume" ? volumeEdgeEnabled : m === "brightness" ? brightnessEdgeEnabled : true
			);
			if (edgePool.length === 0) return;
			if (event.payload) {
				setMode((prev) => (edgePool.includes(prev as SideHudMode) ? prev : edgePool[0]));
				if (timeoutRef.current) clearTimeout(timeoutRef.current);
			} else {
				if (timeoutRef.current) clearTimeout(timeoutRef.current);
				timeoutRef.current = setTimeout(
					() => setMode((prev) => (leftOverlays.includes(prev as SideHudMode) ? "idle" : prev)),
					mixerExpandedRef.current ? 700 : 1500
				);
			}
		});

		const brightPromise = listen<{ brightness: number }>("brightness-change", (event) => {
			if (splashActiveRef.current || converterLockRef.current || !effectiveBrightnessOverlay) return;
			invoke("hide_native_osd");
			const { brightness: newBrightness } = event.payload;
			setBrightness(newBrightness);
			setMode("brightness");
			resetHideTimeout();
		});

		const brightEdgePromise = listen<boolean>("brightness-edge-hover", (event) => {
			if (splashActiveRef.current || converterLockRef.current) return;
			const edgePool = rightOverlays.filter((m) =>
				m === "volume" ? volumeEdgeEnabled : m === "brightness" ? brightnessEdgeEnabled : true
			);
			if (edgePool.length === 0) return;
			if (event.payload) {
				setMode((prev) => (edgePool.includes(prev as SideHudMode) ? prev : edgePool[0]));
				if (timeoutRef.current) clearTimeout(timeoutRef.current);
			} else {
				if (timeoutRef.current) clearTimeout(timeoutRef.current);
				timeoutRef.current = setTimeout(
					() => setMode((prev) => (rightOverlays.includes(prev as SideHudMode) ? "idle" : prev)),
					1500
				);
			}
		});

		const keyboardHudPromise = listen<KeyboardHudState>("keyboard-hud-change", (event) => {
			if (splashActiveRef.current || converterLockRef.current || !effectiveKeyboardOverlay) return;
			setKeyboardHud(event.payload);
			setMode("keyboard");
			resetHideTimeout(1400);
		});

		const micHudPromise = listen<{ volume: number; is_muted: boolean }>("mic-hud-change", (event) => {
			if (splashActiveRef.current || converterLockRef.current || !effectiveMicOverlay) return;
			setMicVolume(event.payload.volume);
			setMicMuted(event.payload.is_muted);
			setMode("mic");
			resetHideTimeout();
		});

		const warmthHudPromise = listen<{ warmth: number }>("warmth-hud-change", (event) => {
			if (splashActiveRef.current || converterLockRef.current || !effectiveWarmthOverlay) return;
			setWarmth(event.payload.warmth);
			if (event.payload.warmth > 0) lastNonZeroWarmthRef.current = event.payload.warmth;
			setMode("warmth");
			resetHideTimeout();
		});

		const autoUpdatePromise = listen<{ status: string; progress?: number }>(
			"auto-update-status",
			(event) => {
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
			}
		);

		const radialOpenPromise = listen<{ x: number; y: number; width?: number; height?: number }>(
			"radial-open",
			(event) => {
				if (splashActiveRef.current || !mouseRadialEnabled) return;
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
			}
		);

		const radialClosePromise = listen("radial-close", () => {
			setMode((prev) => (prev === "radial" ? "idle" : prev));
			if (hideWindowTimeoutRef.current) {
				clearTimeout(hideWindowTimeoutRef.current);
				hideWindowTimeoutRef.current = null;
			}
		});

		return () => {
			volPromise.then((fn) => fn());
			volEdgePromise.then((fn) => fn());
			brightPromise.then((fn) => fn());
			brightEdgePromise.then((fn) => fn());
			keyboardHudPromise.then((fn) => fn());
			micHudPromise.then((fn) => fn());
			warmthHudPromise.then((fn) => fn());
			autoUpdatePromise.then((fn) => fn());
			radialOpenPromise.then((fn) => fn());
			radialClosePromise.then((fn) => fn());
			document.removeEventListener("contextmenu", preventContext);
		};
	}, [
		effectiveVolumeOverlay,
		volumeEdgeEnabled,
		effectiveBrightnessOverlay,
		brightnessEdgeEnabled,
		effectiveKeyboardOverlay,
		effectiveMicOverlay,
		effectiveWarmthOverlay,
		leftOverlays,
		rightOverlays,
		mouseRadialEnabled,
		resetHideTimeout
	]);

	// Side effects: reset overlay mode to idle when overlay is disabled
	useEffect(() => {
		if (splashActiveRef.current) return;
		if (!effectiveVolumeOverlay && mode === "volume") setMode("idle");
	}, [effectiveVolumeOverlay, mode]);

	useEffect(() => {
		if (splashActiveRef.current) return;
		if (!effectiveBrightnessOverlay && mode === "brightness") setMode("idle");
	}, [effectiveBrightnessOverlay, mode]);

	useEffect(() => {
		if (splashActiveRef.current) return;
		if (!keyboardOverlayEnabled && mode === "keyboard") setMode("idle");
	}, [keyboardOverlayEnabled, mode]);

	useEffect(() => {
		if (splashActiveRef.current) return;
		if (!effectiveMicOverlay && mode === "mic") setMode("idle");
	}, [effectiveMicOverlay, mode]);

	useEffect(() => {
		if (splashActiveRef.current) return;
		if (!effectiveWarmthOverlay && mode === "warmth") setMode("idle");
	}, [effectiveWarmthOverlay, mode]);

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

	// ── Mic Controls ──
	const sendMicVolume = useTrailingThrottle((newVol: number) => {
		invoke("set_mic_volume", { volume: newVol }).catch(() => {});
	}, 50);
	const handleMicVolumeChange = useCallback(
		(newVol: number) => {
			setMicVolume(newVol);
			if (newVol > 0) setMicMuted(false);
			setMode("mic");
			resetHideTimeout();
			sendMicVolume(newVol);
		},
		[resetHideTimeout, sendMicVolume]
	);
	const handleMicMuteToggle = useCallback(() => {
		setMode("mic");
		resetHideTimeout();
		invoke<{ volume: number; is_muted: boolean }>("toggle_mic_mute_hud")
			.then((res) => {
				setMicVolume(res.volume);
				setMicMuted(res.is_muted);
			})
			.catch(() => {});
	}, [resetHideTimeout]);

	// ── Warmth / Night Light Controls ──
	const sendWarmth = useTrailingThrottle((newWarmth: number) => {
		invoke("set_screen_warmth", { warmth: Math.round(newWarmth) }).catch(() => {});
	}, 50);
	const handleWarmthChange = useCallback(
		(newWarmth: number) => {
			const rounded = Math.round(newWarmth);
			setWarmth(rounded);
			if (rounded > 0) lastNonZeroWarmthRef.current = rounded;
			setMode("warmth");
			resetHideTimeout();
			sendWarmth(rounded);
		},
		[resetHideTimeout, sendWarmth]
	);
	const handleWarmthToggle = useCallback(() => {
		const next = warmth > 0 ? 0 : lastNonZeroWarmthRef.current || 45;
		handleWarmthChange(next);
	}, [warmth, handleWarmthChange]);

	const currentSide: "left" | "right" =
		mode === "volume"
			? volumeSide
			: mode === "brightness"
				? brightnessSide
				: mode === "mic"
					? micSide
					: mode === "warmth"
						? warmthSide
						: mode === "keyboard"
							? keyboardSide
							: "right";
	const isLeft = currentSide === "left";
	const sameSideOverlays = isLeft ? leftOverlays : rightOverlays;

	const cycleCurrentSide = useCallback(() => {
		if (sameSideOverlays.length <= 1) return;
		const idx = sameSideOverlays.indexOf(mode as SideHudMode);
		const next = sameSideOverlays[(idx + 1 + sameSideOverlays.length) % sameSideOverlays.length];
		if (mixerExpandedRef.current) collapseMixer();
		setMode(next);
		resetHideTimeout();
	}, [sameSideOverlays, mode, collapseMixer, resetHideTimeout]);

	useEffect(() => {
		const isSideHud = mode === "volume" || mode === "brightness" || mode === "mic" || mode === "warmth";
		invoke("set_overlay_active_side", { side: isSideHud ? currentSide : "none" }).catch(() => {});
	}, [mode, currentSide]);

	useEffect(() => {
		let unlisten: (() => void) | undefined;
		listen("overlay-cycle", () => {
			cycleCurrentSide();
		})
			.then((fn) => {
				unlisten = fn;
			})
			.catch(() => {});
		return () => {
			unlisten?.();
		};
	}, [cycleCurrentSide]);

	const sendOverlayRegion = useMemo(
		() =>
			createRegionSender((rects) => {
				invoke("set_window_region", { rects }).catch(() => {});
			}),
		[]
	);

	// Clip the full-screen overlay to what it draws (see window_region.rs).
	// The splashes cover the screen. Otherwise each HUD has a home zone at its
	// edge, the full card size, so a card scaling in from the edge is never
	// clipped; with the mixer open the left zone spans the widest mixer. The
	// HUDs and the mixer panel are measured on top, padded for their shadows.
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
		return [
			zone(0, leftWidth + pad),
			zone(width - cardWidth - pad, cardWidth + pad),
			...measureElements([
				[".volume-notch-wrapper", 24],
				[".volume-mixer-panel", 24],
				[".brightness-notch-wrapper", 24],
				[".mic-notch-wrapper", 24],
				[".warmth-notch-wrapper", 24],
				[".keyboard-notch-wrapper", 24],
				[".converter-progress-ring", 24],
				[".converter-install-card", 24],
				[".converter-crop-modal", 24]
			])
		];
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
			sendOverlayRegion(computeOverlayRegionRects(), force);
		},
		[computeOverlayRegionRects, sendOverlayRegion]
	);

	useEffect(() => {
		const force = converterForceRegionRef.current;
		converterForceRegionRef.current = false;
		sendOverlayRegion(computeOverlayRegionRects(), force);
	});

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
								side={volumeSide}
								canSwitchToMic={sameSideOverlays.length > 1}
								onSwitchToMic={cycleCurrentSide}
								key="volume-island"
							/>
						)}
						{mode === "mic" && (
							<MicNotch
								volume={micVolume}
								isMuted={micMuted}
								onMicVolumeChange={handleMicVolumeChange}
								onMicMuteToggle={handleMicMuteToggle}
								side={micSide}
								canSwitchToVolume={sameSideOverlays.length > 1}
								onSwitchToVolume={cycleCurrentSide}
								key="mic-island"
							/>
						)}
						{mode === "brightness" && (
							<BrightnessNotch
								brightness={brightness}
								onBrightnessChange={handleBrightnessChange}
								side={brightnessSide}
								canSwitchToWarmth={sameSideOverlays.length > 1}
								onSwitchToWarmth={cycleCurrentSide}
								key="brightness-island"
							/>
						)}
						{mode === "warmth" && (
							<WarmthNotch
								warmth={warmth}
								onWarmthChange={handleWarmthChange}
								onWarmthToggle={handleWarmthToggle}
								side={warmthSide}
								canSwitchToBrightness={sameSideOverlays.length > 1}
								onSwitchToBrightness={cycleCurrentSide}
								key="warmth-island"
							/>
						)}
						{mode === "keyboard" && (
							<KeyboardNotch state={keyboardHud} side={keyboardSide} key="keyboard-island" />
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
